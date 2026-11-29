// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! STARTTLS de ponta a ponta contra um servidor falso local que fala TLS de verdade
//! (rustls do lado do servidor, com os certificados de tests/fixtures/).
#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use xmpp_probe::crypto::base64_decode;
use xmpp_probe::{login, LoginConfig, Mechanism, ProbeConfig, ProbeError};

const HEADER: &str = "<?xml version='1.0'?><stream:stream xmlns='jabber:client' version='1.0' \
    id='tls-fake' from='lumia.test' xmlns:stream='http://etherx.jabber.org/streams'>";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn server_config() -> Arc<ServerConfig> {
    let certs: Vec<CertificateDer> = CertificateDer::pem_file_iter(fixture("test-server.crt"))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let key = PrivateKeyDer::from_pem_file(fixture("test-server.key")).unwrap();
    Arc::new(
        ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap(),
    )
}

/// Acumula o que chega e espera um marcador depois da última posição consumida.
struct Reader {
    acc: String,
    pos: usize,
}

impl Reader {
    fn wait_for(&mut self, s: &mut impl Read, marker: &str) -> Option<String> {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(i) = self.acc[self.pos..].find(marker) {
                let end = self.pos + i + marker.len();
                let part = self.acc[self.pos..end].to_string();
                self.pos = end;
                return Some(part);
            }
            match s.read(&mut buf) {
                Ok(0) | Err(_) => return None, // cliente desistiu (ex.: certificado recusado)
                Ok(n) => self.acc.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
    }
}

/// Servidor que exige TLS (como um servidor real) e só aceita PLAIN dentro dele.
/// Devolve o que recebeu em texto puro e o que recebeu dentro do TLS.
fn tls_server(password: &'static str) -> (u16, thread::JoinHandle<(String, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut plain = Reader { acc: String::new(), pos: 0 };

        plain.wait_for(&mut tcp, "<stream:stream").unwrap();
        tcp.write_all(
            format!(
                "{HEADER}<stream:features><starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'>\
                 <required/></starttls></stream:features>"
            )
            .as_bytes(),
        )
        .unwrap();
        plain.wait_for(&mut tcp, "<starttls").unwrap();
        tcp.write_all(b"<proceed xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>").unwrap();

        let conn = ServerConnection::new(server_config()).unwrap();
        let mut tls = StreamOwned::new(conn, tcp);
        let mut inner = Reader { acc: String::new(), pos: 0 };

        // Handshake acontece na primeira leitura; se o cliente recusar o certificado, para aqui.
        if inner.wait_for(&mut tls, "<stream:stream").is_none() {
            return (plain.acc, inner.acc);
        }
        let send = |tls: &mut StreamOwned<ServerConnection, _>, s: &str| {
            tls.write_all(s.as_bytes()).unwrap();
            tls.flush().unwrap();
        };
        send(
            &mut tls,
            &format!(
                "{HEADER}<stream:features><mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>\
                 <mechanism>PLAIN</mechanism></mechanisms></stream:features>"
            ),
        );
        let auth = inner.wait_for(&mut tls, "</auth>").unwrap();
        let auth = &auth[auth.find("<auth").unwrap()..];
        let payload = &auth[auth.find('>').unwrap() + 1..auth.find("</auth>").unwrap()];
        if base64_decode(payload).unwrap() != format!("\0teste1\0{password}").into_bytes() {
            send(&mut tls, "<failure xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><not-authorized/></failure>");
            return (plain.acc, inner.acc);
        }
        send(&mut tls, "<success xmlns='urn:ietf:params:xml:ns:xmpp-sasl'/>");

        inner.wait_for(&mut tls, "<stream:stream").unwrap();
        send(
            &mut tls,
            &format!("{HEADER}<stream:features><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'/></stream:features>"),
        );
        inner.wait_for(&mut tls, "</iq>").unwrap();
        send(
            &mut tls,
            "<iq id='bind1' type='result'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'>\
             <jid>teste1@lumia.test/xmpp-probe</jid></bind></iq>",
        );
        inner.wait_for(&mut tls, "</iq>").unwrap();
        send(&mut tls, "<iq id='ping1' type='result'/>");
        inner.wait_for(&mut tls, "</stream:stream>").unwrap();
        send(&mut tls, "</stream:stream>");
        (plain.acc, inner.acc)
    });
    (port, handle)
}

fn config(port: u16, domain: &str, ca: Option<PathBuf>) -> LoginConfig {
    let mut server = ProbeConfig::new("127.0.0.1", domain);
    server.port = port;
    server.timeout = Duration::from_secs(10);
    let mut cfg = LoginConfig::new(server, "teste1", "segredo");
    cfg.mechanism = Some(Mechanism::Plain);
    cfg.ca_file = ca;
    cfg
}

#[test]
fn starttls_then_login_inside_tls() {
    let (port, server) = tls_server("segredo");
    let report = login(&config(port, "lumia.test", Some(fixture("test-ca.crt"))))
        .expect("login com TLS deveria funcionar");

    let tls = report.tls.as_ref().expect("sessão deveria estar cifrada");
    assert!(tls.version.starts_with("TLSv1_"), "versão: {}", tls.version);
    assert!(tls.trust.contains("test-ca.crt"));
    assert_eq!(report.jid, "teste1@lumia.test/xmpp-probe");
    assert!(report.ping_rtt.is_some());

    let (plain, inside) = server.join().unwrap();
    // Nada de credencial antes do TLS; o PLAIN só aparece dentro do canal cifrado.
    assert!(!plain.contains("<auth"), "credencial vazou antes do TLS: {plain}");
    assert!(inside.contains("mechanism='PLAIN'"));
}

#[test]
fn unknown_ca_is_rejected() {
    let (port, server) = tls_server("segredo");
    // Sem --ca: raízes públicas, que não conhecem a CA de teste.
    let err = login(&config(port, "lumia.test", None)).expect_err("deveria recusar o certificado");
    match &err {
        ProbeError::Tls(msg) => assert!(msg.contains("UnknownIssuer"), "mensagem: {msg}"),
        other => panic!("erro inesperado: {other:?}"),
    }
    let (_, inside) = server.join().unwrap();
    assert!(!inside.contains("<auth"), "não pode autenticar com certificado recusado");
}

#[test]
fn wrong_domain_is_rejected() {
    let (port, server) = tls_server("segredo");
    // Certificado vale para lumia.test; pedir outro domínio tem que falhar.
    let err = login(&config(port, "outro.test", Some(fixture("test-ca.crt"))))
        .expect_err("deveria recusar o nome");
    match &err {
        ProbeError::Tls(msg) => {
            assert!(msg.contains("not valid for name"), "mensagem: {msg}");
            assert!(msg.contains("não vale para este domínio"), "sem a dica: {msg}");
        }
        other => panic!("erro inesperado: {other:?}"),
    }
    drop(server.join());
}
