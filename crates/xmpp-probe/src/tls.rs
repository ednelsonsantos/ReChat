// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! STARTTLS com rustls + rustls-rustcrypto (Rust puro, compila para o Lumia).
//!
//! Confiança no certificado do servidor:
//! - com `--ca arquivo.pem`: só confia nos certificados desse arquivo (ex.: a CA
//!   de teste em server/certs/lumia-test-ca.crt);
//! - sem `--ca`: usa as raízes públicas do `webpki-roots` (servidores da internet).
//!
//! O nome verificado no certificado é o domínio XMPP (ex.: lumia.test), não o IP:
//! é assim que o XMPP define (RFC 6120, 13.7.2), e é o que os outros clientes fazem.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

/// O que foi negociado no handshake.
#[derive(Debug, Clone)]
pub struct TlsInfo {
    /// Ex.: "TLSv1_3".
    pub version: String,
    /// Ex.: "TLS13_CHACHA20_POLY1305_SHA256".
    pub cipher_suite: String,
    /// De onde veio a confiança no certificado.
    pub trust: String,
    pub handshake_time: Duration,
}

/// Conexão já cifrada.
pub type TlsStream = StreamOwned<ClientConnection, TcpStream>;

/// Monta a configuração do cliente TLS.
///
/// Ordem de preferência da confiança: `ca_pem` (CA embutida no programa, ex.: no
/// app do Lumia), depois `ca_file`, depois as raízes públicas.
pub fn client_config(
    ca_file: Option<&Path>,
    ca_pem: Option<&[u8]>,
) -> Result<(Arc<ClientConfig>, String), String> {
    let mut roots = RootCertStore::empty();
    let trust = if let Some(pem) = ca_pem {
        let certs = CertificateDer::pem_slice_iter(pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("CA embutida não é um PEM válido: {e}"))?;
        add_all(&mut roots, certs, "CA embutida")?;
        "CA embutida".to_string()
    } else if let Some(path) = ca_file {
        let certs = CertificateDer::pem_file_iter(path)
            .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{} não é um PEM válido: {e}", path.display()))?;
        add_all(&mut roots, certs, &path.display().to_string())?;
        format!("CA de {}", path.display())
    } else {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        "raízes públicas (webpki-roots)".to_string()
    };

    let config = ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("configuração TLS: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok((Arc::new(config), trust))
}

fn add_all(roots: &mut RootCertStore, certs: Vec<CertificateDer<'_>>, origin: &str) -> Result<(), String> {
    if certs.is_empty() {
        return Err(format!("nenhum certificado em {origin}"));
    }
    for cert in certs {
        roots
            .add(cert)
            .map_err(|e| format!("certificado inválido em {origin}: {e}"))?;
    }
    Ok(())
}

/// Faz o handshake sobre um TCP que já recebeu `<proceed/>`.
pub fn handshake(
    mut tcp: TcpStream,
    domain: &str,
    config: Arc<ClientConfig>,
    trust: String,
) -> Result<(TlsStream, TlsInfo), String> {
    let name = ServerName::try_from(domain.to_string())
        .map_err(|_| format!("'{domain}' não é um nome válido para verificar o certificado"))?;
    let mut conn =
        ClientConnection::new(config, name).map_err(|e| format!("iniciando o TLS: {e}"))?;

    let start = Instant::now();
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp).map_err(describe_io)?;
    }
    let info = TlsInfo {
        version: conn
            .protocol_version()
            .map(|v| format!("{v:?}"))
            .unwrap_or_else(|| "?".into()),
        cipher_suite: conn
            .negotiated_cipher_suite()
            .map(|s| format!("{:?}", s.suite()))
            .unwrap_or_else(|| "?".into()),
        trust,
        handshake_time: start.elapsed(),
    };
    Ok((StreamOwned::new(conn, tcp), info))
}

/// Erros do rustls chegam como io::Error; deixa a mensagem mais útil.
fn describe_io(e: io::Error) -> String {
    let msg = e.to_string();
    let hint = if msg.contains("UnknownIssuer") {
        " (o certificado não foi emitido por uma CA confiável; use --ca com a CA do servidor)"
    } else if msg.contains("NotValidForName") || msg.contains("not valid for name") {
        " (o certificado não vale para este domínio XMPP)"
    } else if msg.contains("Expired") {
        " (certificado vencido ou relógio do aparelho errado)"
    } else if msg.contains("CaUsedAsEndEntity") {
        " (o servidor usa um certificado de CA como certificado de servidor)"
    } else {
        ""
    };
    format!("handshake TLS falhou: {msg}{hint}")
}

/// Envia o close_notify antes de fechar (educado; erro é ignorado).
pub fn close(stream: &mut TlsStream) {
    stream.conn.send_close_notify();
    let _ = stream.conn.complete_io(&mut stream.sock);
}

/// Lê de um TLS tratando o fim "sujo" (servidor fecha sem close_notify) como fim normal.
pub fn read(stream: &mut TlsStream, buf: &mut [u8]) -> io::Result<usize> {
    match stream.read(buf) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
        other => other,
    }
}

pub fn write(stream: &mut TlsStream, buf: &[u8]) -> io::Result<usize> {
    stream.write(buf)
}

pub fn flush(stream: &mut TlsStream) -> io::Result<()> {
    stream.flush()
}
