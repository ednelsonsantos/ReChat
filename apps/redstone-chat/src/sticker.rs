// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Figurinhas (XEP-0449, como o isaCloud no iOS e no Android): uma mensagem
//! de arquivo (PNG ou GIF) com o marcador vazio `<sticker xmlns='urn:xmpp:stickers:0'/>`.
//!
//! O Prose não guarda o marcador. O conector olha cada `<message>` que chega
//! (também as cópias e o histórico) e anota aqui o endereço do arquivo e o id
//! da mensagem; a tela pergunta por eles. Com OMEMO o corpo chega cifrado, e
//! só o id serve (a sessão o liga à mensagem pelo banco do Prose).

use std::collections::HashSet;
use std::sync::Mutex;

use minidom::Element;

pub const NS: &str = "urn:xmpp:stickers:0";

/// "url:<endereço>" e "id:<id da mensagem>". Fica em `figurinhas.txt`.
static KNOWN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::data_dir().join("figurinhas.txt")
}

fn with<R>(f: impl FnOnce(&mut HashSet<String>) -> R) -> R {
    let mut guard = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let set = guard.get_or_insert_with(|| {
        std::fs::read_to_string(path())
            .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
            .unwrap_or_default()
    });
    f(set)
}

/// Anota chaves novas e grava o arquivo (só quando algo mudou).
fn add(keys: Vec<String>) {
    if keys.is_empty() {
        return;
    }
    with(|set| {
        let mut changed = false;
        for k in keys {
            changed |= set.insert(k);
        }
        if changed {
            let mut lines: Vec<&String> = set.iter().collect();
            lines.sort();
            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
            let tmp = path().with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, path());
            }
        }
    });
}

/// O endereço (corpo da mensagem) é de uma figurinha?
pub fn is_sticker_url(body: &str) -> bool {
    let url = body.trim();
    !url.is_empty() && !url.contains(char::is_whitespace) && with(|s| s.contains(&format!("url:{url}")))
}

/// A mensagem com este id (do servidor ou de quem mandou) é uma figurinha?
pub fn is_sticker_id(id: &str) -> bool {
    !id.is_empty() && with(|s| s.contains(&format!("id:{id}")))
}

/// Uma mensagem com OMEMO foi reconhecida pelo id: anota também o endereço
/// decifrado, para as listas e avisos (que só têm o texto) mostrarem "Figurinha".
pub fn remember_url(body: &str) {
    let url = body.trim();
    if !url.is_empty() && !url.contains(char::is_whitespace) {
        add(vec![format!("url:{url}")]);
    }
}

/// Procura figurinhas no stanza (e nas mensagens embrulhadas dentro dele:
/// cópias XEP-0280 e histórico XEP-0313). Diz se achou alguma.
pub fn scan(elem: &Element) -> bool {
    if !elem.is("message", "jabber:client") {
        return false;
    }
    let mut keys = Vec::new();
    collect(elem, &mut keys, 0);
    let found = !keys.is_empty();
    add(keys);
    found
}

fn collect(elem: &Element, keys: &mut Vec<String>, depth: usize) {
    if depth > 6 {
        return;
    }
    if elem.name() == "message" && elem.children().any(|c| c.is("sticker", NS)) {
        if let Some(id) = elem.attr("id") {
            keys.push(format!("id:{id}"));
        }
        for c in elem.children() {
            match c.name() {
                "stanza-id" | "origin-id" => {
                    if let Some(id) = c.attr("id") {
                        keys.push(format!("id:{id}"));
                    }
                }
                "body" => {
                    let text = c.text();
                    let url = text.trim();
                    if url.starts_with("https://") || url.starts_with("http://") {
                        keys.push(format!("url:{url}"));
                    }
                }
                "x" if c.ns() == "jabber:x:oob" => {
                    if let Some(u) = c.children().find(|u| u.name() == "url") {
                        let text = u.text();
                        if !text.trim().is_empty() {
                            keys.push(format!("url:{}", text.trim()));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for c in elem.children() {
        collect(c, keys, depth + 1);
    }
}

// ---------------------------------------------------------------------------
// Envio: o `<sticker/>` entra no stanza que o Prose monta
// ---------------------------------------------------------------------------

/// Figurinhas a caminho: (para quem, corpo esperado em texto claro, quando).
/// Com OMEMO o corpo vai cifrado e vale a primeira `<message>` com `<encrypted>`.
static OUTGOING: Mutex<Vec<(String, Option<String>, std::time::Instant)>> = Mutex::new(Vec::new());

const OUTGOING_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// A próxima mensagem para `to` é figurinha. `body`: o endereço que vai na
/// mensagem (https:// em texto claro, aesgcm:// com OMEMO).
pub fn expect_outgoing(to: &str, body: &str, encrypted: bool) {
    if let Ok(mut v) = OUTGOING.lock() {
        v.retain(|(_, _, t)| t.elapsed() < OUTGOING_TTL);
        let expected = (!encrypted).then(|| body.trim().to_string());
        v.push((to.to_lowercase(), expected, std::time::Instant::now()));
    }
    // A nossa própria mensagem volta pelo Prose: a tela a reconhece pelo endereço.
    remember_url(body);
}

/// Chamado pelo conector em cada stanza que sai: põe o marcador no stanza
/// externo (fora da criptografia), como o iOS e o Android fazem.
pub fn tag_outgoing(elem: &mut Element) {
    if !elem.is("message", "jabber:client") || elem.children().any(|c| c.is("sticker", NS)) {
        return;
    }
    let Ok(mut pending) = OUTGOING.lock() else { return };
    if pending.is_empty() {
        return;
    }
    let to = elem.attr("to").unwrap_or_default().split('/').next().unwrap_or_default().to_lowercase();
    let body = elem.children().find(|c| c.name() == "body").map(|b| b.text().trim().to_string());
    let encrypted = elem.children().any(|c| c.name() == "encrypted");
    let hit = pending.iter().position(|(peer, expected, t)| {
        *peer == to
            && t.elapsed() < OUTGOING_TTL
            && match expected {
                Some(url) => body.as_deref() == Some(url.as_str()),
                None => encrypted,
            }
    });
    if let Some(i) = hit {
        pending.remove(i);
        drop(pending);
        elem.append_child(Element::builder("sticker", NS).build());
        if let Some(id) = elem.attr("id") {
            add(vec![format!("id:{id}")]);
        }
        crate::log("figurinha enviada com o marcador XEP-0449");
    }
}

// ---------------------------------------------------------------------------
// Biblioteca: pasta Figurinhas, `<id>.png` ou `<id>.gif` e `index.json`, no
// mesmo formato do isaCloud (iOS e Android)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub created: i64,
    pub last_used: i64,
    pub favorite: bool,
    pub sha256: String,
    /// "png" ou "gif".
    pub format: String,
}

impl Entry {
    pub fn path(&self) -> std::path::PathBuf {
        library_dir().join(format!("{}.{}", self.id, self.format))
    }
}

pub fn library_dir() -> std::path::PathBuf {
    crate::data_dir().join("Figurinhas")
}

/// Formato pelos bytes, nunca pelo nome (com OMEMO o nome vira um UUID).
pub fn format_of(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"GIF8") {
        Some("gif")
    } else if data.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("png")
    } else {
        None
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Lê o índice; entrada cujo arquivo sumiu sai. Índice corrompido: vazio.
pub fn library() -> Vec<Entry> {
    let text = std::fs::read_to_string(library_dir().join("index.json")).unwrap_or_default();
    parse_index(&text).into_iter().filter(|e| e.path().exists()).collect()
}

fn parse_index(text: &str) -> Vec<Entry> {
    let value: serde_json::Value = serde_json::from_str(text).unwrap_or(serde_json::Value::Null);
    let items = value.get("stickers").and_then(|v| v.as_array()).or_else(|| value.as_array()).cloned().unwrap_or_default();
    let mut list: Vec<Entry> = items
        .iter()
        .filter_map(|v| {
            // Sem "format": PNG (índice antigo).
            let format = v.get("format").and_then(|f| f.as_str()).unwrap_or("png");
            Some(Entry {
                id: v.get("id")?.as_str()?.to_string(),
                created: v.get("created").and_then(|n| n.as_i64()).unwrap_or(0),
                last_used: v.get("lastUsed").and_then(|n| n.as_i64()).unwrap_or(0),
                favorite: v.get("favorite").and_then(|b| b.as_bool()).unwrap_or(false),
                sha256: v.get("sha256").and_then(|s| s.as_str()).unwrap_or_default().to_string(),
                format: if format == "gif" { "gif".into() } else { "png".into() },
            })
        })
        .collect();
    // Favoritas primeiro, depois a usada por último.
    list.sort_by(|a, b| b.favorite.cmp(&a.favorite).then(b.last_used.max(b.created).cmp(&a.last_used.max(a.created))));
    list
}

fn save_index(list: &[Entry]) -> Result<(), String> {
    let items: Vec<serde_json::Value> = list
        .iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id, "created": e.created, "lastUsed": e.last_used,
                "favorite": e.favorite, "sha256": e.sha256, "format": e.format,
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "stickers": items })).map_err(|e| e.to_string())?;
    let dir = library_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("index.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(dir.join("index.json"));
    std::fs::rename(&tmp, dir.join("index.json")).map_err(|e| e.to_string())
}

/// Guarda uma figurinha (PNG ou GIF); a mesma de novo devolve a que já
/// existe (pelo sha256 dos bytes). Devolve (entrada, era nova).
pub fn add_to_library(data: &[u8]) -> Result<(Entry, bool), String> {
    use sha2::Digest;
    let format = format_of(data).ok_or("não é PNG nem GIF")?;
    if data.len() > 16 * 1024 * 1024 {
        return Err("arquivo grande demais para figurinha".into());
    }
    let sha256: String = sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    let mut list = library();
    if let Some(e) = list.iter_mut().find(|e| e.sha256 == sha256) {
        e.last_used = now();
        let e = e.clone();
        save_index(&list)?;
        return Ok((e, false));
    }
    let entry = Entry {
        id: format!("{:016x}{:08x}", rand::random::<u64>(), rand::random::<u32>()),
        created: now(),
        last_used: now(),
        favorite: false,
        sha256,
        format: format.into(),
    };
    std::fs::create_dir_all(library_dir()).map_err(|e| e.to_string())?;
    std::fs::write(entry.path(), data).map_err(|e| e.to_string())?;
    list.push(entry.clone());
    save_index(&list)?;
    Ok((entry, true))
}

/// Usada agora (vai para o começo da lista).
pub fn mark_used(id: &str) {
    let mut list = library();
    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
        e.last_used = now();
        let _ = save_index(&list);
    }
}

/// Liga ou desliga a favorita; devolve o estado novo.
pub fn toggle_favorite(id: &str) -> Option<bool> {
    let mut list = library();
    let e = list.iter_mut().find(|e| e.id == id)?;
    e.favorite = !e.favorite;
    let on = e.favorite;
    save_index(&list).ok()?;
    Some(on)
}

pub fn delete(id: &str) -> bool {
    let mut list = library();
    let Some(i) = list.iter().position(|e| e.id == id) else { return false };
    let e = list.remove(i);
    let _ = std::fs::remove_file(e.path());
    save_index(&list).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_figurinha_em_texto_claro_e_dentro_de_copia() {
        let plain: Element = "<message xmlns='jabber:client' id='m1' type='chat'><body>https://up.x/a.png</body><x xmlns='jabber:x:oob'><url>https://up.x/a.png</url></x><sticker xmlns='urn:xmpp:stickers:0'/></message>".parse().unwrap();
        let mut keys = Vec::new();
        collect(&plain, &mut keys, 0);
        assert!(keys.contains(&"id:m1".to_string()));
        assert!(keys.contains(&"url:https://up.x/a.png".to_string()));

        let carbon: Element = "<message xmlns='jabber:client'><received xmlns='urn:xmpp:carbons:2'><forwarded xmlns='urn:xmpp:forward:0'><message xmlns='jabber:client' id='m2'><encrypted xmlns='eu.siacs.conversations.axolotl'/><sticker xmlns='urn:xmpp:stickers:0'/></message></forwarded></received></message>".parse().unwrap();
        let mut keys = Vec::new();
        collect(&carbon, &mut keys, 0);
        assert_eq!(keys, vec!["id:m2".to_string()]);

        let normal: Element = "<message xmlns='jabber:client' id='m3'><body>https://up.x/b.png</body></message>".parse().unwrap();
        let mut keys = Vec::new();
        collect(&normal, &mut keys, 0);
        assert!(keys.is_empty());
    }

    #[test]
    fn formato_pelos_bytes_e_indice_antigo() {
        assert_eq!(format_of(b"GIF89a...."), Some("gif"));
        assert_eq!(format_of(&[0x89, 0x50, 0x4E, 0x47, 0x0D]), Some("png"));
        assert_eq!(format_of(b"\xFF\xD8\xFF"), None);
        // Sem "format" é PNG; favoritas primeiro; índice quebrado vira vazio.
        let list = parse_index(r#"{"stickers":[{"id":"a","created":1,"lastUsed":5},{"id":"b","created":2,"lastUsed":3,"favorite":true,"format":"gif"}]}"#);
        assert_eq!(list.iter().map(|e| (e.id.as_str(), e.format.as_str())).collect::<Vec<_>>(), vec![("b", "gif"), ("a", "png")]);
        assert!(parse_index("{quebrado").is_empty());
    }

    #[test]
    fn marcador_vai_fora_da_criptografia_so_na_mensagem_esperada() {
        expect_outgoing("Ana@x.org", "aesgcm://up/abc.png#k", true);
        let mut other: Element = "<message xmlns='jabber:client' to='bia@x.org' id='o1'><encrypted xmlns='eu.siacs.conversations.axolotl'/></message>".parse().unwrap();
        tag_outgoing(&mut other);
        assert!(!other.children().any(|c| c.is("sticker", NS)));
        let mut msg: Element = "<message xmlns='jabber:client' to='ana@x.org/celular' id='o2'><encrypted xmlns='eu.siacs.conversations.axolotl'/></message>".parse().unwrap();
        tag_outgoing(&mut msg);
        assert!(msg.children().any(|c| c.is("sticker", NS)));
        // Já usado: a próxima não leva.
        let mut next: Element = "<message xmlns='jabber:client' to='ana@x.org' id='o3'><encrypted xmlns='eu.siacs.conversations.axolotl'/></message>".parse().unwrap();
        tag_outgoing(&mut next);
        assert!(!next.children().any(|c| c.is("sticker", NS)));
    }
}
