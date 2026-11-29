// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Testa o login contra um servidor falso local que implementa o lado servidor
//! do SCRAM-SHA-1 e do PLAIN de verdade (confere a prova e devolve a assinatura).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use xmpp_probe::crypto::{base64_decode, base64_encode, hmac_sha1, pbkdf2_hmac_sha1, sha1};
use xmpp_probe::{login, IncomingMessage, LoginConfig, Mechanism, ProbeConfig, ProbeError};

const USER: &str = "teste1";
const PASSWORD: &str = "senha-de-teste";
const SALT: &[u8] = b"sal-do-servidor";
const ITERATIONS: u32 = 4096;

const HEADER: &str = "<?xml version='1.0'?><stream:stream xmlns='jabber:client' version='1.0' \
    id='fake' from='lumia.test' xmlns:stream='http://etherx.jabber.org/streams'>";

struct Conn {
    sock: TcpStream,
    acc: String,
    pos: usize,
}

impl Conn {
    /// Lê até `marker` aparecer depois da última posição consumida; devolve o trecho.
    fn wait_for(&mut self, marker: &str) -> String {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(i) = self.acc[self.pos..].find(marker) {
                let end = self.pos + i + marker.len();
                let part = self.acc[self.pos..end].to_string();
                self.pos = end;
                return part;
            }
            let n = self.sock.read(&mut buf).expect("leitura no servidor falso");
            assert!(n > 0, "cliente fechou esperando {marker:?}; recebido: {}", self.acc);
            self.acc.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    }

    fn send(&mut self, s: &str) {
        self.sock.write_all(s.as_bytes()).unwrap();
    }
}

fn between<'a>(s: &'a str, open_end: &str, close: &str) -> &'a str {
    let i = s.find(open_end).unwrap() + open_end.len();
    let j = s[i..].find(close).unwrap() + i;
    &s[i..j]
}

#[derive(Clone, Copy, Default)]
struct Behavior {
    tls_required: bool,
    expect_message: bool,
    /// Depois do ping: espera a presença do cliente e manda presença, mensagem,
    /// um ping do servidor e um pedido desconhecido.
    listen: bool,
}

fn fake_server(b: Behavior) -> (u16, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut c = Conn { sock, acc: String::new(), pos: 0 };

        c.wait_for("<stream:stream");
        let starttls = if b.tls_required {
            "<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'><required/></starttls>"
        } else {
            "<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>"
        };
        c.send(&format!(
            "{HEADER}<stream:features>{starttls}<mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>\
             <mechanism>SCRAM-SHA-1</mechanism><mechanism>PLAIN</mechanism></mechanisms></stream:features>"
        ));
        if b.tls_required {
            // O cliente deve desistir sozinho; devolve o que recebeu.
            let mut rest = [0u8; 256];
            let _ = c.sock.read(&mut rest);
            return c.acc;
        }

        let auth = c.wait_for("</auth>");
        // O trecho começa no resto do cabeçalho do stream (que também termina em "'>").
        let auth = auth[auth.find("<auth").expect("<auth> do cliente")..].to_string();
        let payload = between(&auth, "'>", "</auth>").to_string();
        let ok = if auth.contains("mechanism='PLAIN'") {
            let raw = base64_decode(&payload).unwrap();
            raw == format!("\0{USER}\0{PASSWORD}").into_bytes()
        } else {
            // --- SCRAM-SHA-1, lado do servidor (RFC 5802) ---
            let client_first = String::from_utf8(base64_decode(&payload).unwrap()).unwrap();
            let bare = client_first.strip_prefix("n,,").expect("gs2 header n,,").to_string();
            assert!(bare.starts_with(&format!("n={USER},r=")));
            let cnonce = bare.split(",r=").nth(1).unwrap().to_string();
            let nonce = format!("{cnonce}servidor123");
            let server_first = format!("r={nonce},s={},i={ITERATIONS}", base64_encode(SALT));
            c.send(&format!(
                "<challenge xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>{}</challenge>",
                base64_encode(server_first.as_bytes())
            ));

            let resp = c.wait_for("</response>");
            let client_final =
                String::from_utf8(base64_decode(between(&resp, "'>", "</response>")).unwrap()).unwrap();
            let (without_proof, proof) = client_final.rsplit_once(",p=").unwrap();
            assert_eq!(without_proof, format!("c=biws,r={nonce}"));

            let salted = pbkdf2_hmac_sha1(PASSWORD.as_bytes(), SALT, ITERATIONS);
            let stored_key = sha1(&hmac_sha1(&salted, b"Client Key"));
            let auth_message = format!("{bare},{server_first},{without_proof}");
            let signature = hmac_sha1(&stored_key, auth_message.as_bytes());
            let mut client_key = base64_decode(proof).unwrap();
            for (k, s) in client_key.iter_mut().zip(signature) {
                *k ^= s;
            }
            if sha1(&client_key) == stored_key {
                let server_sig = hmac_sha1(&hmac_sha1(&salted, b"Server Key"), auth_message.as_bytes());
                c.send(&format!(
                    "<success xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>{}</success>",
                    base64_encode(format!("v={}", base64_encode(&server_sig)).as_bytes())
                ));
                // Já respondeu; não manda o <success> genérico abaixo.
                return after_auth(c, b);
            }
            false
        };

        if !ok {
            c.send(
                "<failure xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><not-authorized/>\
                 <text xml:lang='en'>Invalid username or password</text></failure></stream:stream>",
            );
            return c.acc;
        }
        c.send("<success xmlns='urn:ietf:params:xml:ns:xmpp-sasl'/>");
        after_auth(c, b)
    });
    (port, handle)
}

/// Reinício do stream, bind, ping, mensagem opcional e fechamento.
fn after_auth(mut c: Conn, b: Behavior) -> String {
    c.wait_for("<stream:stream");
    c.send(&format!(
        "{HEADER}<stream:features><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'/>\
         <sm xmlns='urn:xmpp:sm:3'/></stream:features>"
    ));
    let bind = c.wait_for("</iq>");
    assert!(bind.contains("id='bind1'"));
    let resource = between(&bind, "<resource>", "</resource>").to_string();
    c.send(&format!(
        "<iq id='bind1' type='result'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'>\
         <jid>{USER}@lumia.test/{resource}</jid></bind></iq>"
    ));
    let ping = c.wait_for("</iq>");
    assert!(ping.contains("id='ping1'") && ping.contains("urn:xmpp:ping"));
    c.send("<iq id='ping1' type='result' from='lumia.test'/>");
    if b.expect_message {
        c.wait_for("</message>");
    }
    if b.listen {
        c.wait_for("<presence/>");
        // Tudo de uma vez, com a mensagem partida em dois envios.
        // Primeiro o eco da própria presença (o cliente deve ignorar), depois a do contato.
        c.send(
            "<presence from='teste1@lumia.test/xmpp-probe'/>\
             <presence from='teste2@lumia.test/web'><show>away</show></presence>\
             <message from='teste2@lumia.test/web' type='chat'><body>olá &amp; tchau</bo",
        );
        thread::sleep(Duration::from_millis(50));
        c.send(
            "dy></message> <iq type='get' id='s-ping' from='lumia.test'><ping xmlns='urn:xmpp:ping'/></iq>\
             <iq type='get' id='disco1' from='teste2@lumia.test/web'>\
             <query xmlns='http://jabber.org/protocol/disco#info'/></iq>",
        );
        let ping_reply = c.wait_for("id='s-ping'");
        assert!(ping_reply.contains("type='result'"), "ping sem resposta: {ping_reply}");
        let disco_reply = c.wait_for("</iq>");
        assert!(disco_reply.contains("id='disco1'") && disco_reply.contains("service-unavailable"));
        assert!(disco_reply.contains("to='teste2@lumia.test/web'"));
        c.wait_for("<presence type='unavailable'/>");
    }
    c.wait_for("</stream:stream>");
    c.send("</stream:stream>");
    c.acc
}

fn config(port: u16, password: &str) -> LoginConfig {
    let mut server = ProbeConfig::new("127.0.0.1", "lumia.test");
    server.port = port;
    server.timeout = Duration::from_secs(10);
    let mut cfg = LoginConfig::new(server, USER, password);
    // Este servidor falso não fala TLS; o TLS tem teste próprio (tls_fake_server.rs).
    cfg.use_tls = false;
    cfg
}

#[test]
fn scram_login_bind_ping_and_message() {
    let (port, server) = fake_server(Behavior { tls_required: false, expect_message: true, listen: false });
    let mut cfg = config(port, PASSWORD);
    cfg.resource = "lumia".into();
    cfg.send_message = Some(("teste2@lumia.test".into(), "oi & <tchau>".into()));

    let report = login(&cfg).expect("login deveria funcionar");
    assert_eq!(report.mechanism, Mechanism::ScramSha1);
    assert!(report.server_verified);
    assert_eq!(report.jid, "teste1@lumia.test/lumia");
    assert!(report.stream_management);
    assert!(report.ping_rtt.is_some());
    assert_eq!(report.message_sent_to.as_deref(), Some("teste2@lumia.test"));

    let received = server.join().unwrap();
    assert!(received.contains("<body>oi &amp; &lt;tchau&gt;</body>"));
    assert!(received.contains("to='teste2@lumia.test'"));
    // No SCRAM a senha nunca passa pela rede, nem em base64.
    assert!(!received.contains(PASSWORD));
    assert!(!received.contains(&base64_encode(PASSWORD.as_bytes())));
}

#[test]
fn scram_wrong_password_is_not_authorized() {
    let (port, server) = fake_server(Behavior { tls_required: false, expect_message: false, listen: false });
    let err = login(&config(port, "senha-errada")).expect_err("login deveria falhar");
    match err {
        ProbeError::AuthFailed { condition, text, .. } => {
            assert_eq!(condition, "not-authorized");
            assert_eq!(text.as_deref(), Some("Invalid username or password"));
        }
        other => panic!("erro inesperado: {other:?}"),
    }
    server.join().unwrap();
}

#[test]
fn plain_login() {
    let (port, server) = fake_server(Behavior { tls_required: false, expect_message: false, listen: false });
    let mut cfg = config(port, PASSWORD);
    cfg.mechanism = Some(Mechanism::Plain);
    let report = login(&cfg).expect("login PLAIN deveria funcionar");
    assert_eq!(report.mechanism, Mechanism::Plain);
    assert!(!report.server_verified);
    assert_eq!(report.jid, "teste1@lumia.test/xmpp-probe");
    server.join().unwrap();
}

#[test]
fn tls_required_is_reported() {
    let (port, server) = fake_server(Behavior { tls_required: true, expect_message: false, listen: false });
    let err = login(&config(port, PASSWORD)).expect_err("deveria recusar sem TLS");
    assert!(matches!(err, ProbeError::TlsRequired), "erro inesperado: {err:?}");
    drop(err);
    let received = server.join().unwrap();
    assert!(!received.contains("<auth"), "não pode mandar credenciais sem o TLS exigido");
}

#[test]
fn listen_receives_and_answers() {
    let (port, server) = fake_server(Behavior { listen: true, ..Default::default() });
    let mut cfg = config(port, PASSWORD);
    cfg.listen = Some(Duration::from_secs(2));

    let report = login(&cfg).expect("login com escuta deveria funcionar");
    let l = report.listened.expect("deveria ter o relatório da escuta");
    assert_eq!(
        l.messages,
        vec![IncomingMessage { from: "teste2@lumia.test/web".into(), body: "olá & tchau".into() }]
    );
    assert_eq!(l.presences, vec![("teste2@lumia.test/web".to_string(), "ausente".to_string())]);
    assert_eq!(l.pings_answered, 1);
    assert_eq!(l.iq_errors_sent, 1);
    assert!(!l.closed_by_server);
    assert!(l.duration >= Duration::from_secs(2));

    // As verificações do lado do servidor (respostas e presença final) estão no after_auth.
    server.join().unwrap();
}
