// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Seletor de GIF: GIPHY (padrão) e KLIPY, como no isaCloud iOS e Android.
//!
//! As chaves entram na compilação (build.rs, de `apis-key.txt`, fora do git).
//! Provedor sem chave não aparece. As duas chaves têm limite de 100 chamadas
//! por hora: o "em alta" fica salvo no aparelho (1 h no GIPHY, 6 h no KLIPY),
//! a busca só roda ao confirmar e cada lista vai a no máximo 3 páginas. O log
//! nunca leva a chave, o endereço da API nem o termo buscado.

use serde_json::Value;

const GIPHY_KEY: &str = env!("GIPHY_API_KEY");
const KLIPY_KEY: &str = env!("KLIPY_API_KEY");

/// Maior GIF enviado como GIF comum (o resto vai na primeira versão que caiba).
const SEND_MAX: u64 = 2 * 1024 * 1024;
/// Páginas por lista, no máximo (o limite de chamadas é da chave inteira).
pub const MAX_PAGES: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    Giphy,
    Klipy,
}

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Provider::Giphy => "giphy",
            Provider::Klipy => "klipy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Giphy => "GIPHY",
            Provider::Klipy => "KLIPY",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Provider::Giphy => GIPHY_KEY,
            Provider::Klipy => KLIPY_KEY,
        }
    }


    /// Quanto tempo o "em alta" salvo vale.
    fn trending_ttl(self) -> i64 {
        match self {
            Provider::Giphy => 3600,
            Provider::Klipy => 6 * 3600,
        }
    }
}

/// Provedores com chave neste build, GIPHY primeiro.
pub fn available() -> Vec<Provider> {
    [Provider::Giphy, Provider::Klipy].into_iter().filter(|p| !p.key().trim().is_empty()).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Com prefixo do provedor ("giphy-…"), para não colidir no cache.
    pub id: String,
    /// GIF pequeno animado, para a grade.
    pub preview: String,
    /// GIF enviado como GIF comum (primeira versão de até 2 MB).
    pub send: String,
    /// Menor versão animada, para figurinha (nunca a parada, `_still`).
    pub sticker: String,
}

/// Uma página: itens e se há mais.
pub struct Page {
    pub items: Vec<Item>,
    pub more: bool,
}

/// "Em alta" (`query` vazio) ou busca, página `page` (começa em 0).
pub fn fetch(provider: Provider, query: &str, page: usize) -> Result<Page, String> {
    let query = query.trim();
    let url = match provider {
        Provider::Giphy => {
            // "Em alta" vem em blocos de 50 (o máximo), busca em 24.
            let limit = if query.is_empty() { 50 } else { 24 };
            let kind = if query.is_empty() { "trending".to_string() } else { format!("search?q={}&", encode(query)) };
            let kind = if query.is_empty() { format!("{kind}?") } else { kind };
            format!(
                "https://api.giphy.com/v1/gifs/{kind}api_key={}&limit={limit}&offset={}&rating=pg-13",
                provider.key(),
                page * limit
            )
        }
        Provider::Klipy => {
            let per_page = if query.is_empty() { 50 } else { 24 };
            let kind = if query.is_empty() { "trending?".to_string() } else { format!("search?q={}&", encode(query)) };
            format!(
                "https://api.klipy.com/api/v1/{}/gifs/{kind}page={}&per_page={per_page}&rating=g",
                provider.key(),
                page + 1
            )
        }
    };
    // O erro do HTTP pode trazer o endereço (com a chave): não repassa.
    let data = crate::upload::get(&url).map_err(|e| {
        if e.contains(provider.key()) {
            format!("{} não respondeu", provider.label())
        } else {
            e
        }
    })?;
    let value: Value = serde_json::from_slice(&data).map_err(|_| format!("{} mandou uma resposta estranha", provider.label()))?;
    Ok(match provider {
        Provider::Giphy => parse_giphy(&value),
        Provider::Klipy => parse_klipy(&value),
    })
}

fn parse_giphy(value: &Value) -> Page {
    let list = value["data"].as_array().cloned().unwrap_or_default();
    let items: Vec<Item> = list
        .iter()
        .filter_map(|g| {
            let images = &g["images"];
            let url = |name: &str| images[name]["url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string);
            let size = |name: &str| images[name]["size"].as_str().and_then(|s| s.parse::<u64>().ok());
            let preview = url("fixed_width_small").or_else(|| url("fixed_width"))?;
            let sizes: Vec<(String, Option<u64>)> = ["original", "downsized_large", "downsized_medium", "downsized", "fixed_width"]
                .iter()
                .filter_map(|n| url(n).map(|u| (u, size(n))))
                .collect();
            let send = pick_send(&sizes)?;
            let sticker = url("fixed_width_small").or_else(|| url("fixed_width")).unwrap_or_else(|| send.clone());
            Some(Item { id: format!("giphy-{}", g["id"].as_str()?), preview, send, sticker })
        })
        .collect();
    let pagination = &value["pagination"];
    let more = match (pagination["total_count"].as_u64(), pagination["offset"].as_u64(), pagination["count"].as_u64()) {
        (Some(total), Some(offset), Some(count)) => offset + count < total,
        _ => !items.is_empty(),
    };
    Page { items, more }
}

fn parse_klipy(value: &Value) -> Page {
    let data = &value["data"];
    let list = data["data"].as_array().cloned().unwrap_or_default();
    let items: Vec<Item> = list
        .iter()
        // Anúncios viriam com outro "type": ficam de fora.
        .filter(|g| g["type"].as_str().unwrap_or("gif") == "gif")
        .filter_map(|g| {
            let file = &g["file"];
            let url = |name: &str| file[name]["gif"]["url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string);
            let size = |name: &str| file[name]["gif"]["size"].as_u64();
            let preview = url("xs").or_else(|| url("sm"))?;
            let sizes: Vec<(String, Option<u64>)> = ["hd", "md", "sm", "xs"].iter().filter_map(|n| url(n).map(|u| (u, size(n)))).collect();
            let send = pick_send(&sizes)?;
            let sticker = url("xs").or_else(|| url("sm")).unwrap_or_else(|| send.clone());
            let id = g["id"].as_u64().map(|n| n.to_string()).or_else(|| g["id"].as_str().map(str::to_string))?;
            Some(Item { id: format!("klipy-{id}"), preview, send, sticker })
        })
        .collect();
    let more = data["has_next"].as_bool().unwrap_or(false);
    Page { items, more }
}

/// A primeira versão de até 2 MB (pelo tamanho que a API informa); se nenhuma
/// couber, a menor; sem tamanho em nenhuma, a primeira.
fn pick_send(sizes: &[(String, Option<u64>)]) -> Option<String> {
    if let Some((u, _)) = sizes.iter().find(|(_, s)| s.is_some_and(|s| s <= SEND_MAX)) {
        return Some(u.clone());
    }
    if let Some((u, _)) = sizes.iter().filter(|(_, s)| s.is_some()).min_by_key(|(_, s)| *s) {
        return Some(u.clone());
    }
    sizes.first().map(|(u, _)| u.clone())
}

/// Termo de busca no endereço.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// "Em alta" salvo no aparelho
// ---------------------------------------------------------------------------

fn trending_path(provider: Provider) -> std::path::PathBuf {
    crate::data_dir().join("gif-trending").join(format!("{}-v3.json", provider.id()))
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// O "em alta" salvo, se ainda vale.
pub fn saved_trending(provider: Provider) -> Option<Page> {
    let text = std::fs::read_to_string(trending_path(provider)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    if value["version"].as_u64() != Some(3) || now() - value["saved"].as_i64()? > provider.trending_ttl() {
        return None;
    }
    let items: Vec<Item> = value["items"]
        .as_array()?
        .iter()
        .filter_map(|i| {
            Some(Item {
                id: i["id"].as_str()?.into(),
                preview: i["preview"].as_str()?.into(),
                send: i["send"].as_str()?.into(),
                sticker: i["sticker"].as_str()?.into(),
            })
        })
        .collect();
    (!items.is_empty()).then(|| Page { items, more: value["more"].as_bool().unwrap_or(false) })
}

pub fn save_trending(provider: Provider, page: &Page) {
    let items: Vec<Value> = page
        .items
        .iter()
        .map(|i| serde_json::json!({ "id": i.id, "preview": i.preview, "send": i.send, "sticker": i.sticker }))
        .collect();
    let value = serde_json::json!({ "version": 3, "saved": now(), "more": page.more, "items": items });
    let path = trending_path(provider);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, value.to_string());
}

/// Embaralha a ordem (cada abertura mostra o "em alta" de outro jeito).
pub fn shuffle(items: &mut [Item]) {
    use rand::seq::SliceRandom;
    items.shuffle(&mut rand::thread_rng());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn giphy_escolhe_versoes() {
        let v: Value = serde_json::from_str(r#"{"data":[{"id":"abc","images":{
            "original":{"url":"https://m.giphy.com/o.gif","size":"9000000"},
            "downsized":{"url":"https://m.giphy.com/d.gif","size":"1500000"},
            "fixed_width_small":{"url":"https://m.giphy.com/s.gif","size":"90000"},
            "fixed_width_small_still":{"url":"https://m.giphy.com/still.gif"}}}],
            "pagination":{"total_count":10,"count":1,"offset":0}}"#).unwrap();
        let p = parse_giphy(&v);
        assert_eq!(p.items[0].id, "giphy-abc");
        assert_eq!(p.items[0].send, "https://m.giphy.com/d.gif");
        assert_eq!(p.items[0].sticker, "https://m.giphy.com/s.gif");
        assert!(p.more);
    }

    #[test]
    fn klipy_ignora_anuncio_e_escolhe_versoes() {
        let v: Value = serde_json::from_str(r#"{"result":true,"data":{"has_next":false,"data":[
            {"id":1234567890123456,"type":"gif","file":{
              "hd":{"gif":{"url":"https://k.klipy.com/hd.gif","size":20000000}},
              "md":{"gif":{"url":"https://k.klipy.com/md.gif","size":1800000}},
              "xs":{"gif":{"url":"https://k.klipy.com/xs.gif","size":110000}}}},
            {"id":2,"type":"ad","file":{}}]}}"#).unwrap();
        let p = parse_klipy(&v);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].id, "klipy-1234567890123456");
        assert_eq!(p.items[0].send, "https://k.klipy.com/md.gif");
        assert_eq!(p.items[0].sticker, "https://k.klipy.com/xs.gif");
        assert!(!p.more);
    }

    #[test]
    fn termo_vai_codificado() {
        assert_eq!(encode("gato fofo"), "gato+fofo");
        assert_eq!(encode("ação&x"), "a%C3%A7%C3%A3o%26x");
    }
}
