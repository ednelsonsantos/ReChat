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
        _ => return None,
    };
    (!id.is_empty() && !peer.is_empty()).then_some(Item { id, peer, stamp, encrypt_new, kind })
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
        std::fs::read_to_string(self.file()).unwrap_or_default().lines().filter_map(parse_item).collect()
    }

    fn save(&self, items: &[Item]) {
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
            Kind::File(p) => p.exists(),
            Kind::Text(_) => true,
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

/// Texto do balão provisório.
pub fn preview(item: &Item) -> String {
    match &item.kind {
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

    #[test]
    fn linha_estragada_e_ignorada() {
        assert!(parse_item("").is_none());
        assert!(parse_item("x\t1\t1\tZ\tYQ==\tYQ==").is_none());
        let ok = format_item(&Item { id: "fila-1".into(), peer: "a@b".into(), stamp: 5, encrypt_new: true, kind: Kind::Text("oi".into()) });
        assert!(parse_item(&ok).is_some());
    }
}
