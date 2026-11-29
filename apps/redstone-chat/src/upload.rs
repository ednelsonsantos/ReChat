// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Arquivos: envio (XEP-0363, HTTP PUT), download (HTTP GET) e arquivos
//! cifrados do OMEMO (XEP-0454, endereços aesgcm://).
//!
//! O HTTP é feito aqui mesmo, com o TLS que já funciona no Lumia (rustls com
//! o provedor rustcrypto e as raízes públicas), para não trazer um cliente
//! HTTP inteiro só para isso.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

const TIMEOUT: Duration = Duration::from_secs(60);
/// Maior arquivo que baixamos (fotos e documentos de conversa).
const MAX_DOWNLOAD: usize = 25 * 1024 * 1024;

/// Envia `data` para `url` (https ou http) com os cabeçalhos do slot.
pub fn put(url: &str, headers: &[(String, String)], content_type: &str, data: &[u8]) -> Result<(), String> {
    let mut extra = format!("Content-Type: {content_type}\r\nContent-Length: {}\r\n", data.len());
    for (name, value) in headers {
        // Só os cabeçalhos que a XEP-0363 permite, e sem quebra de linha.
        if ["authorization", "cookie", "expires"].contains(&name.to_lowercase().as_str()) && !value.contains(['\r', '\n']) {
            extra.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    let (status, _) = request("PUT", url, &extra, data, false)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("o servidor recusou o arquivo (HTTP {status})"))
    }
}

/// Baixa `url` (https ou http), seguindo até 3 redirecionamentos.
pub fn get(url: &str) -> Result<Vec<u8>, String> {
    get_limited(url, MAX_DOWNLOAD, false).map(|(_, body)| body)
}

/// Começo de uma página (prévia de link): até `max` bytes, só HTML.
/// Devolve o texto (cortado se a página for maior).
pub fn get_page(url: &str, max: usize) -> Result<String, String> {
    let (kind, body) = get_limited(url, max, true)?;
    if !kind.to_lowercase().contains("html") {
        return Err("não é uma página".into());
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}

/// GET seguindo redirecionamentos; `partial`: lê até `max` e para (corpo cortado vale).
fn get_limited(url: &str, max: usize, partial: bool) -> Result<(String, Vec<u8>), String> {
    let mut url = url.to_string();
    for _ in 0..4 {
        let (status, response) = request_limited("GET", &url, "", &[], max, partial)?;
        let (head, body) = split_response(&response)?;
        if (300..400).contains(&status) {
            match header(&head, "location") {
                Some(next) if next.starts_with("http") => {
                    url = next;
                    continue;
                }
                _ => return Err(format!("redirecionamento sem destino (HTTP {status})")),
            }
        }
        if !(200..300).contains(&status) {
            return Err(format!("o servidor não entregou o arquivo (HTTP {status})"));
        }
        let kind = header(&head, "content-type").unwrap_or_default();
        let chunked = header(&head, "transfer-encoding").is_some_and(|v| v.to_lowercase().contains("chunked"));
        let body = if !chunked {
            body.to_vec()
        } else if partial {
            // Cortado no meio de um pedaço: fica com o que deu.
            unchunk(body).unwrap_or_else(|_| body.to_vec())
        } else {
            unchunk(body)?
        };
        return Ok((kind, body));
    }
    Err("redirecionamentos demais".into())
}

/// Faz um pedido HTTP/1.1 e devolve o código e, se `keep`, a resposta inteira.
fn request(method: &str, url: &str, extra_headers: &str, body: &[u8], keep: bool) -> Result<(u16, Vec<u8>), String> {
    if keep {
        request_limited(method, url, extra_headers, body, MAX_DOWNLOAD, false)
    } else {
        request_inner(method, url, extra_headers, body, None)
    }
}

/// `max`: lê no máximo isso; `partial`: passar disso só corta (senão é erro).
fn request_limited(method: &str, url: &str, extra_headers: &str, body: &[u8], max: usize, partial: bool) -> Result<(u16, Vec<u8>), String> {
    request_inner(method, url, extra_headers, body, Some((max, partial)))
}

fn request_inner(method: &str, url: &str, extra_headers: &str, body: &[u8], keep: Option<(usize, bool)>) -> Result<(u16, Vec<u8>), String> {
    let (https, rest) = match url.split_once("://") {
        Some(("https", rest)) => (true, rest),
        Some(("http", rest)) => (false, rest),
        _ => return Err(format!("endereço estranho: {url}")),
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, p.parse().unwrap_or(443)),
        _ => (authority, if https { 443 } else { 80 }),
    };
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("não achei {host}: {e}"))?
        .next()
        .ok_or_else(|| format!("não achei {host}"))?;
    let tcp = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| format!("conectar em {host}:{port}: {e}"))?;
    tcp.set_read_timeout(Some(TIMEOUT)).ok();
    tcp.set_write_timeout(Some(TIMEOUT)).ok();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n{extra_headers}\r\n");

    let response = if https {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS: {e}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from(host.to_string()).map_err(|e| format!("nome do servidor: {e}"))?;
        let conn = ClientConnection::new(Arc::new(config), name).map_err(|e| format!("TLS: {e}"))?;
        let mut stream = StreamOwned::new(conn, tcp);
        exchange(&mut stream, &head, body, keep)?
    } else {
        let mut stream = tcp;
        exchange(&mut stream, &head, body, keep)?
    };
    let line = String::from_utf8_lossy(&response[..response.len().min(64)]).to_string();
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("resposta estranha: {}", line.lines().next().unwrap_or_default()))?;
    Ok((status, response))
}

/// Manda o pedido e lê a resposta: só a primeira linha, ou tudo se `keep`
/// (até o limite: passar dele é erro, ou só corta se for parcial).
fn exchange(stream: &mut (impl Read + Write), head: &str, body: &[u8], keep: Option<(usize, bool)>) -> Result<Vec<u8>, String> {
    stream.write_all(head.as_bytes()).map_err(|e| format!("enviar: {e}"))?;
    for chunk in body.chunks(16 * 1024) {
        stream.write_all(chunk).map_err(|e| format!("enviar: {e}"))?;
    }
    stream.flush().map_err(|e| format!("enviar: {e}"))?;
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        if keep.is_none() && out.windows(2).any(|w| w == b"\r\n") {
            break;
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if let Some((max, partial)) = keep {
                    if out.len() > max {
                        if partial {
                            break;
                        }
                        return Err("arquivo grande demais".into());
                    }
                }
            }
            Err(e) if out.is_empty() => return Err(format!("resposta: {e}")),
            // Fim sem close_notify do TLS (comum): fica com o que chegou.
            Err(_) => break,
        }
    }
    Ok(out)
}

fn split_response(response: &[u8]) -> Result<(String, &[u8]), String> {
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").ok_or("resposta sem cabeçalho")?;
    Ok((String::from_utf8_lossy(&response[..end]).to_string(), &response[end + 4..]))
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

/// Corpo em "chunked transfer encoding" de volta ao arquivo.
fn unchunk(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n").ok_or("pedaço sem tamanho")?;
        let size_text = String::from_utf8_lossy(&body[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "tamanho de pedaço estranho")?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if body.len() < size {
            return Err("arquivo veio cortado".into());
        }
        out.extend_from_slice(&body[..size]);
        body = body.get(size + 2..).unwrap_or(&[]);
    }
}

// ---------------------------------------------------------------------------
// Arquivos cifrados do OMEMO (XEP-0454): aesgcm://servidor/caminho#iv+chave
// ---------------------------------------------------------------------------

/// Cifra para mandar numa conversa com OMEMO: devolve o arquivo cifrado
/// (AES-256-GCM, etiqueta no fim) e o fragmento "iv+chave" em hexadecimal
/// (IV de 12 bytes, como o Conversations manda hoje).
pub fn encrypt(data: &[u8]) -> Result<(Vec<u8>, String), String> {
    use aes_gcm::aead::{Aead, KeyInit};
    use rand::RngCore;
    let mut key = [0u8; 32];
    let mut iv = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut key);
    rand::rngs::OsRng.fill_bytes(&mut iv);
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|e| format!("{e}"))?;
    let out = cipher.encrypt(aes_gcm::Nonce::from_slice(&iv), data).map_err(|_| "não consegui cifrar".to_string())?;
    Ok((out, format!("{}{}", hex(&iv), hex(&key))))
}

/// Decifra um arquivo baixado de um endereço aesgcm:// (IV de 12 ou 16 bytes).
pub fn decrypt(fragment: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let bytes = unhex(fragment).ok_or("chave do arquivo inválida")?;
    let (iv, key) = match bytes.len() {
        44 => bytes.split_at(12),
        48 => bytes.split_at(16),
        n => return Err(format!("chave do arquivo com tamanho estranho ({n} bytes)")),
    };
    let result = if iv.len() == 12 {
        let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).map_err(|e| format!("{e}"))?;
        cipher.decrypt(aes_gcm::Nonce::from_slice(iv), data)
    } else {
        type Aes256Gcm16 = aes_gcm::AesGcm<aes_gcm::aes::Aes256, aes_gcm::aead::consts::U16>;
        let cipher = Aes256Gcm16::new_from_slice(key).map_err(|e| format!("{e}"))?;
        cipher.decrypt(aes_gcm::aead::generic_array::GenericArray::from_slice(iv), data)
    };
    result.map_err(|_| "o arquivo não decifrou (chave errada ou arquivo corrompido)".to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aesgcm_round_trip() {
        let data = b"foto de teste".to_vec();
        let (cipher, fragment) = encrypt(&data).unwrap();
        assert_eq!(fragment.len(), 88);
        assert_ne!(cipher, data);
        assert_eq!(decrypt(&fragment, &cipher).unwrap(), data);
        let mut broken = cipher.clone();
        broken[0] ^= 1;
        assert!(decrypt(&fragment, &broken).is_err());
    }

    #[test]
    fn chunked_body() {
        assert_eq!(unchunk(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap(), b"Wikipedia");
    }
}

/// Tipo do arquivo pela extensão.
pub fn media_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default().to_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "3gp" => "video/3gpp",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Foto grande (câmera do Lumia: vários MB) vira JPEG de até 1600 px, como
/// os outros apps fazem antes de mandar. Outros arquivos vão como estão.
pub fn shrink_photo(name: &str, data: Vec<u8>) -> (String, Vec<u8>) {
    let kind = media_type(name);
    if !(kind == "image/jpeg" || kind == "image/png") || data.len() < 400 * 1024 {
        return (name.to_string(), data);
    }
    let Ok(img) = image::load_from_memory(&data) else { return (name.to_string(), data) };
    let img = image::DynamicImage::ImageRgb8(img.thumbnail(1600, 1600).to_rgb8());
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    if img.write_with_encoder(encoder).is_err() || out.len() >= data.len() {
        return (name.to_string(), data);
    }
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    (format!("{stem}.jpg"), out)
}
