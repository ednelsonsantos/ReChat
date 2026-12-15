// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fila de envio sem conexão, como no Conversations.
//!
//! Escrito sem conexão (texto, mensagem de voz, anexo), vai para um arquivo da
//! conta (`fila-envio.txt`, na pasta dela) e aparece na conversa com um relógio.
//! Os anexos são copiados para `fila/`, porque a pasta temporária pode ser
//! limpa. Quando a conexão volta, a tela entrega a fila à sessão, na ordem.
//!
//! Cada item sai do arquivo quando o Prose registra o envio (mesma conversa e
//! mesmo texto; no anexo, o aviso "<nome> enviado"), ou quando a conexão ficou
//! de pé tempo bastante para ter enviado ([`SETTLE`]). Se o app fechar antes,
//! o item continua no arquivo e vai na próxima conexão. O resto (mensagem que
//! saiu e não chegou) é com o conector: `connector::Outbox`.
//!
//! Correção e reação também esperam aqui, sem balão próprio: o balão da
//! mensagem mostra a mudança com o relógio ([`Queue::overlay`]). Elas saem do
//! arquivo quando o Prose devolve a mensagem já com a mudança
//! ([`Queue::confirm_update`]); a reação guarda o estado querido (ligada ou
//! desligada), e não a troca, para não desfazer se for mandada duas vezes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;

use crate::session::Line;

/// Entregue à sessão há mais que isso, com a conexão de pé: já saiu.
pub const SETTLE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text(String),
    /// Arquivo já copiado para a pasta da fila.
    File(PathBuf),
    /// Figurinha da biblioteca (fica onde está: a biblioteca não é apagada).
    Sticker(PathBuf),
    /// Correção da mensagem `target` (id do Prose).
    Edit { target: String, text: String },
    /// Reação `emoji` na mensagem `target`: `on` é o estado querido.
    React { target: String, emoji: String, on: bool },
}

impl Kind {
    /// Mensagem nova (com balão próprio na conversa).
    pub fn is_message(&self) -> bool {
        matches!(self, Kind::Text(_) | Kind::File(_) | Kind::Sticker(_))
    }

    fn target(&self) -> Option<&str> {
        match self {
            Kind::Edit { target, .. } | Kind::React { target, .. } => Some(target),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Também é o id do balão provisório na conversa.
    pub id: String,
    pub peer: String,
    /// Segundos desde 1970 (UTC).
    pub stamp: i64,
    pub encrypt_new: bool,
    pub kind: Kind,
}

thread_local! {
    /// Entregues à sessão nesta conexão: id e quando.
    static IN_FLIGHT: std::cell::RefCell<HashMap<String, Instant>> = std::cell::RefCell::new(HashMap::new());
    /// Cópia do arquivo lido por último: cada balão desenhado consulta a fila.
    static CACHE: std::cell::RefCell<Option<(PathBuf, Vec<Item>)>> = const { std::cell::RefCell::new(None) };
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

fn unb64(text: &str) -> Option<String> {
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(text).ok()?).ok()
}

fn format_item(i: &Item) -> String {
    let (kind, payload) = match &i.kind {
        Kind::Text(t) => ("T", t.clone()),
        Kind::File(p) => ("F", p.to_string_lossy().into_owned()),
        Kind::Sticker(p) => ("S", p.to_string_lossy().into_owned()),
        Kind::Edit { target, text } => ("E", format!("{target}\n{text}")),
        Kind::React { target, emoji, on } => ("R", format!("{target}\n{}\n{emoji}", u8::from(*on))),
    };
    format!("{}\t{}\t{}\t{kind}\t{}\t{}\n", i.id, i.stamp, u8::from(i.encrypt_new), b64(&i.peer), b64(&payload))
}

fn parse_item(line: &str) -> Option<Item> {
    let mut p = line.split('\t');
    let id = p.next()?.to_string();
    let stamp = p.next()?.parse().ok()?;
    let encrypt_new = p.next()? == "1";
    let kind = p.next()?;
    let peer = unb64(p.next()?)?;
    let payload = unb64(p.next()?.trim_end())?;
    let kind = match kind {
        "T" => Kind::Text(payload),
        "F" => Kind::File(PathBuf::from(payload)),
        "S" => Kind::Sticker(PathBuf::from(payload)),
        "E" => {
            let (target, text) = payload.split_once('\n')?;
            Kind::Edit { target: target.into(), text: text.into() }
        }
        "R" => {
            let mut p = payload.splitn(3, '\n');
            let target = p.next()?.to_string();
            let on = p.next()? == "1";
            let emoji = p.next()?.to_string();
            Kind::React { target, emoji, on }
        }
        _ => return None,
    };
    (!id.is_empty() && !peer.is_empty()).then_some(Item { id, peer, stamp, encrypt_new, kind })
}

/// Há correção ou reação na fila lida por último? Conferência barata, para
/// cada balão desenhado não ir procurar a pasta da conta.
pub fn has_changes() -> bool {
    CACHE.with(|c| c.borrow().as_ref().is_some_and(|(_, items)| items.iter().any(|it| !it.kind.is_message())))
}

/// A fila de uma pasta de conta.
pub struct Queue {
    dir: PathBuf,
}

impl Queue {
    pub fn new(dir: PathBuf) -> Self {
        Queue { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("fila-envio.txt")
    }

    pub fn load(&self) -> Vec<Item> {
        let file = self.file();
        if let Some(items) = CACHE.with(|c| c.borrow().as_ref().filter(|(f, _)| *f == file).map(|(_, i)| i.clone())) {
            return items;
        }
        let items: Vec<Item> = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(parse_item).collect();
        CACHE.with(|c| *c.borrow_mut() = Some((file, items.clone())));
        items
    }

    fn save(&self, items: &[Item]) {
        CACHE.with(|c| *c.borrow_mut() = Some((self.file(), items.to_vec())));
        let result = if items.is_empty() {
            match std::fs::remove_file(self.file()) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        } else {
            let text: String = items.iter().map(format_item).collect();
            let new = self.file().with_extension("novo");
            std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, self.file()))
        };
        if let Err(e) = result {
            crate::log(&format!("fila de envio: não gravei o arquivo: {e}"));
        }
    }

    fn push(&self, peer: &str, encrypt_new: bool, kind: Kind) -> Item {
        let now = chrono::Utc::now();
        let id = format!("fila-{}", now.timestamp_nanos_opt().unwrap_or_default());
        let item = Item { id, peer: peer.to_string(), stamp: now.timestamp(), encrypt_new, kind };
        let mut items = self.load();
        items.push(item.clone());
        self.save(&items);
        item
    }

    /// Correção sem conexão. Uma por mensagem: a nova troca a anterior.
    pub fn push_edit(&self, peer: &str, target: &str, text: &str) -> Item {
        let mut items = self.load();
        items.retain(|it| !matches!(&it.kind, Kind::Edit { target: t, .. } if t == target));
        self.save(&items);
        self.push(peer, false, Kind::Edit { target: target.into(), text: text.into() })
    }

    /// Corrige uma mensagem que ainda está na fila (o texto dela muda).
    pub fn edit_queued(&self, id: &str, text: &str) -> bool {
        let mut items = self.load();
        let Some(it) = items.iter_mut().find(|it| it.id == id && matches!(it.kind, Kind::Text(_))) else { return false };
        it.kind = Kind::Text(text.into());
        self.save(&items);
        true
    }

    /// Reação sem conexão. Tocar de novo no mesmo emoji antes de sair desfaz:
    /// o item sai da fila e a função devolve `None`.
    pub fn push_react(&self, peer: &str, target: &str, emoji: &str, on: bool) -> Option<Item> {
        let mut items = self.load();
        let same = |it: &Item| matches!(&it.kind, Kind::React { target: t, emoji: e, .. } if t == target && e == emoji);
        if items.iter().any(same) {
            items.retain(|it| !same(it));
            self.save(&items);
            return None;
        }
        Some(self.push(peer, false, Kind::React { target: target.into(), emoji: emoji.into(), on }))
    }

    /// Há reação na fila para esta mensagem e este emoji?
    pub fn react_queued(&self, target: &str, emoji: &str) -> bool {
        self.load().iter().any(|it| matches!(&it.kind, Kind::React { target: t, emoji: e, .. } if t == target && e == emoji))
    }

    /// A mensagem como deve aparecer, com as correções e reações da fila
    /// (e o relógio). `None` se não há nada na fila para ela.
    pub fn overlay(&self, line: &Line) -> Option<Line> {
        if line.id.is_empty() {
            return None;
        }
        let items = self.load();
        let mut out: Option<Line> = None;
        for it in items.iter().filter(|it| it.kind.target() == Some(line.id.as_str())) {
            let l = out.get_or_insert_with(|| Line { pending: true, ..line.clone() });
            match &it.kind {
                Kind::Edit { text, .. } => {
                    l.body = text.clone();
                    l.edited = true;
                }
                Kind::React { emoji, on, .. } => set_reaction(&mut l.reactions, emoji, *on),
                _ => {}
            }
        }
        out
    }

    /// O Prose devolveu a mensagem (`Updated` ou ao enviar): saem da fila as
    /// correções e reações que ela já tem. Devolve quantas saíram.
    pub fn confirm_update(&self, line: &Line) -> usize {
        let mut items = self.load();
        let before = items.len();
        items.retain(|it| match &it.kind {
            Kind::Edit { target, text } if *target == line.id => line.body.trim() != text.trim(),
            Kind::React { target, emoji, on } if *target == line.id => has_mine(&line.reactions, emoji) != *on,
            _ => true,
        });
        let gone = before - items.len();
        if gone > 0 {
            self.save(&items);
        }
        gone
    }

    pub fn push_sticker(&self, peer: &str, path: &Path, encrypt_new: bool) -> Item {
        self.push(peer, encrypt_new, Kind::Sticker(path.to_path_buf()))
    }

    /// Aviso "figurinha enviada" da sessão: sai a primeira figurinha entregue.
    pub fn confirm_sticker(&self) -> bool {
        let found = self
            .load()
            .into_iter()
            .find(|it| matches!(it.kind, Kind::Sticker(_)) && IN_FLIGHT.with(|f| f.borrow().contains_key(&it.id)));
        found.is_some_and(|it| self.remove(&it.id).is_some())
    }

    pub fn push_text(&self, peer: &str, body: &str, encrypt_new: bool) -> Item {
        self.push(peer, encrypt_new, Kind::Text(body.to_string()))
    }

    /// Move o arquivo para a pasta da fila (a de origem pode ser temporária).
    pub fn push_file(&self, peer: &str, src: &Path, encrypt_new: bool) -> std::io::Result<Item> {
        let folder = self.dir.join("fila");
        std::fs::create_dir_all(&folder)?;
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "arquivo".into());
        let mut dest = folder.join(&name);
        let mut n = 1;
        while dest.exists() {
            dest = folder.join(format!("{n}-{name}"));
            n += 1;
        }
        if std::fs::rename(src, &dest).is_err() {
            std::fs::copy(src, &dest)?;
            let _ = std::fs::remove_file(src);
        }
        Ok(self.push(peer, encrypt_new, Kind::File(dest)))
    }

    pub fn remove(&self, id: &str) -> Option<Item> {
        let mut items = self.load();
        let i = items.iter().position(|it| it.id == id)?;
        let gone = items.remove(i);
        self.save(&items);
        IN_FLIGHT.with(|f| f.borrow_mut().remove(id));
        Some(gone)
    }

    /// O que falta entregar à sessão nesta conexão, na ordem. Anexo cujo
    /// arquivo sumiu (a sessão apaga depois de enviar) sai da fila.
    pub fn to_send(&self) -> Vec<Item> {
        let mut items = self.load();
        let before = items.len();
        items.retain(|it| match &it.kind {
            Kind::File(p) | Kind::Sticker(p) => p.exists(),
            _ => true,
        });
        if items.len() != before {
            self.save(&items);
        }
        IN_FLIGHT.with(|f| {
            let f = f.borrow();
            items.into_iter().filter(|it| !f.contains_key(&it.id)).collect()
        })
    }

    /// Entregue à sessão (espera a confirmação para sair do arquivo).
    pub fn mark_sent(&self, id: &str) {
        IN_FLIGHT.with(|f| f.borrow_mut().insert(id.to_string(), Instant::now()));
    }

    /// O Prose registrou uma nossa: sai o primeiro item igual já entregue.
    pub fn confirm_text(&self, peer: &str, body: &str) -> bool {
        let found = self.load().into_iter().find(|it| {
            it.peer == peer
                && matches!(&it.kind, Kind::Text(t) if t.trim() == body.trim())
                && IN_FLIGHT.with(|f| f.borrow().contains_key(&it.id))
        });
        found.is_some_and(|it| self.remove(&it.id).is_some())
    }

    /// Aviso "<nome> enviado" da sessão: sai o anexo com esse nome.
    pub fn confirm_file(&self, notice: &str) -> bool {
        let Some(name) = notice.strip_suffix(" enviado") else { return false };
        let found = self.load().into_iter().find(|it| {
            matches!(&it.kind, Kind::File(p) if p.file_name().is_some_and(|n| same_upload(&n.to_string_lossy(), name)))
                && IN_FLIGHT.with(|f| f.borrow().contains_key(&it.id))
        });
        found.is_some_and(|it| self.remove(&it.id).is_some())
    }

    /// A conexão caiu: o que foi entregue há mais de [`SETTLE`] já saiu; o
    /// resto vai de novo na próxima conexão.
    pub fn connection_lost(&self) -> usize {
        let settled: Vec<String> = IN_FLIGHT.with(|f| {
            let mut f = f.borrow_mut();
            let old: Vec<String> = f.iter().filter(|(_, t)| t.elapsed() >= SETTLE).map(|(id, _)| id.clone()).collect();
            f.clear();
            old
        });
        settled.iter().filter(|id| self.remove(id).is_some()).count()
    }
}

/// O nome do aviso é o do envio: a sessão tira o prefixo `anexo-` e a foto
/// reduzida pode virar `.jpg` (log de 14/12 23:32: `voz-….m4a enviado` para
/// `anexo-voz-….m4a` na fila). Compara sem o prefixo e sem a extensão.
fn same_upload(queued: &str, sent: &str) -> bool {
    let stem = |n: &str| n.rsplit_once('.').map(|(s, _)| s).unwrap_or(n).to_string();
    let queued = queued.strip_prefix(crate::ATTACH_PREFIX).unwrap_or(queued);
    stem(queued) == stem(sent)
}

fn has_mine(reactions: &[(String, usize, bool)], emoji: &str) -> bool {
    reactions.iter().any(|(e, _, mine)| e == emoji && *mine)
}

/// A sua reação `emoji` ligada ou desligada, como o Prose mostraria.
pub fn set_reaction(reactions: &mut Vec<(String, usize, bool)>, emoji: &str, on: bool) {
    match reactions.iter().position(|(e, _, _)| e == emoji) {
        Some(i) if on && !reactions[i].2 => {
            reactions[i].1 += 1;
            reactions[i].2 = true;
        }
        Some(i) if !on && reactions[i].2 => {
            reactions[i].1 = reactions[i].1.saturating_sub(1);
            reactions[i].2 = false;
            if reactions[i].1 == 0 {
                reactions.remove(i);
            }
        }
        None if on => reactions.push((emoji.to_string(), 1, true)),
        _ => {}
    }
}

/// Texto do balão provisório.
pub fn preview(item: &Item) -> String {
    match &item.kind {
        Kind::Edit { text, .. } => text.clone(),
        Kind::React { emoji, .. } => emoji.clone(),
        Kind::Sticker(_) => "\u{1F3AD} Figurinha".to_string(),
        Kind::Text(t) => t.clone(),
        Kind::File(p) => {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.contains("voz-") {
                "\u{1F3A4} Mensagem de voz".to_string()
            } else {
                format!("\u{1F4CE} {name}")
            }
        }
    }
}

/// Balão provisório, com o relógio no lugar do ✓.
pub fn line(item: &Item, encrypted: bool) -> Line {
    Line {
        mine: true,
        body: preview(item),
        stamp: item.stamp,
        author: None,
        encrypted,
        id: item.id.clone(),
        reactions: Vec::new(),
        reply: None,
        sticker: false,
        delivered: false,
        read: false,
        edited: false,
        pending: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("redstone-fila-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn fila_sobrevive_e_sai_na_ordem() {
        let d = dir("a");
        let q = Queue::new(d.clone());
        let a = q.push_text("ana@exemplo.org", "oi\ncom\ttab", true);
        let src = d.join("anexo-voz-1.m4a");
        std::fs::write(&src, b"audio").unwrap();
        let b = q.push_file("sala@conf.exemplo.org", &src, false).unwrap();
        assert!(!src.exists(), "o arquivo foi para a pasta da fila");

        // App fechado e aberto: a fila vem do arquivo, na ordem.
        let q = Queue::new(d.clone());
        let items = q.to_send();
        assert_eq!(items, vec![a.clone(), b.clone()]);
        assert_eq!(preview(&b), "\u{1F3A4} Mensagem de voz");

        // Entregues: não vão de novo nesta conexão.
        q.mark_sent(&a.id);
        q.mark_sent(&b.id);
        assert!(q.to_send().is_empty());

        // O Prose registrou o texto e avisou o anexo: a fila esvazia.
        assert!(!q.confirm_text("bia@exemplo.org", "oi\ncom\ttab"));
        assert!(q.confirm_text("ana@exemplo.org", " oi\ncom\ttab "));
        // O aviso vem com o nome do envio, sem o prefixo `anexo-`.
        assert!(!q.confirm_file("voz-2.m4a enviado"));
        assert!(q.confirm_file("voz-1.m4a enviado"));
        assert!(q.load().is_empty());
        assert!(!d.join("fila-envio.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn queda_logo_depois_de_entregar_manda_de_novo() {
        let d = dir("b");
        let q = Queue::new(d.clone());
        let a = q.push_text("ana@exemplo.org", "oi", false);
        q.mark_sent(&a.id);
        // Caiu antes de 30 s: continua na fila e volta a ser enviada.
        assert_eq!(q.connection_lost(), 0);
        assert_eq!(q.to_send(), vec![a.clone()]);
        // Anexo cujo arquivo sumiu sai da fila.
        let src = d.join("foto.jpg");
        std::fs::write(&src, b"x").unwrap();
        let f = q.push_file("ana@exemplo.org", &src, false).unwrap();
        let Kind::File(p) = &f.kind else { panic!() };
        std::fs::remove_file(p).unwrap();
        assert_eq!(q.to_send(), vec![a]);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn msg(id: &str, body: &str, reactions: Vec<(String, usize, bool)>) -> Line {
        Line { id: id.into(), body: body.into(), reactions, ..line(&Item { id: String::new(), peer: "p".into(), stamp: 0, encrypt_new: false, kind: Kind::Text(String::new()) }, false) }
    }

    #[test]
    fn correcao_e_reacao_esperam_e_aparecem_no_balao() {
        let d = dir("e");
        let q = Queue::new(d.clone());
        let original = msg("m1", "oi", vec![("👍".into(), 1, false)]);
        assert!(q.overlay(&original).is_none());

        q.push_edit("ana@exemplo.org", "m1", "olá");
        q.push_edit("ana@exemplo.org", "m1", "olá!"); // a nova troca a anterior
        assert!(q.push_react("ana@exemplo.org", "m1", "👍", true).is_some());
        assert!(q.push_react("ana@exemplo.org", "m1", "❤", true).is_some());
        assert!(q.push_react("ana@exemplo.org", "m1", "❤", false).is_none(), "tocar de novo desfaz");
        assert!(has_changes());

        // App fechado e aberto: vem do arquivo.
        CACHE.with(|c| *c.borrow_mut() = None);
        let q = Queue::new(d.clone());
        assert_eq!(q.load().len(), 2);
        let shown = q.overlay(&original).unwrap();
        assert_eq!(shown.body, "olá!");
        assert!(shown.edited && shown.pending);
        assert_eq!(shown.reactions, vec![("👍".to_string(), 2, true)]);

        // O Prose devolve a mensagem só com a correção: a reação continua.
        assert_eq!(q.confirm_update(&msg("m1", "olá!", vec![("👍".into(), 1, false)])), 1);
        assert_eq!(q.confirm_update(&msg("m1", "olá!", vec![("👍".into(), 2, true)])), 1);
        assert!(q.load().is_empty());
        assert!(!d.join("fila-envio.txt").exists());

        // Mensagem ainda na fila: corrigir muda o texto dela.
        let t = q.push_text("ana@exemplo.org", "oi", true);
        assert!(q.edit_queued(&t.id, "oi!"));
        assert_eq!(q.load()[0].kind, Kind::Text("oi!".into()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn figurinha_espera_e_sai_com_o_aviso() {
        let d = dir("s");
        let q = Queue::new(d.clone());
        let lib = d.join("abc.png");
        std::fs::write(&lib, b"png").unwrap();
        let it = q.push_sticker("ana@exemplo.org", &lib, true);
        assert!(lib.exists(), "a figurinha fica na biblioteca");
        CACHE.with(|c| *c.borrow_mut() = None);
        assert_eq!(q.to_send(), vec![it.clone()]);
        assert!(!q.confirm_sticker(), "só sai depois de entregue");
        q.mark_sent(&it.id);
        assert!(q.confirm_sticker());
        assert!(q.load().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn reacao_desligada_some_do_balao() {
        let mut r = vec![("👍".to_string(), 1, true), ("😂".to_string(), 2, true)];
        set_reaction(&mut r, "👍", false);
        set_reaction(&mut r, "😂", false);
        assert_eq!(r, vec![("😂".to_string(), 1, false)]);
    }

    #[test]
    fn linha_estragada_e_ignorada() {
        assert!(parse_item("").is_none());
        assert!(parse_item("x\t1\t1\tZ\tYQ==\tYQ==").is_none());
        let ok = format_item(&Item { id: "fila-1".into(), peer: "a@b".into(), stamp: 5, encrypt_new: true, kind: Kind::Text("oi".into()) });
        assert!(parse_item(&ok).is_some());
    }
}
