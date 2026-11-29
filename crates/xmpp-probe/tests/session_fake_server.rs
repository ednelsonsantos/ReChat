// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sessão contínua contra um servidor falso (sem TLS, PLAIN): login, presença,
//! mensagem recebida, mensagem enviada por comando e saída limpa.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use xmpp_probe::session::{Event, Session};
use xmpp_probe::{IncomingMessage, LoginConfig, Mechanism, ProbeConfig};

const HEADER: &str = "<?xml version='1.0'?><stream:stream xmlns='jabber:client' version='1.0' \
    id='s' from='lumia.test' xmlns:stream='http://etherx.jabber.org/streams'>";

struct Conn {
    sock: TcpStream,
    acc: String,
    pos: usize,
}

impl Conn {
    fn wait_for(&mut self, marker: &str) -> String {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(i) = self.acc[self.pos..].find(marker) {
                let end = self.pos + i + marker.len();
                let part = self.acc[self.pos..end].to_string();
                self.pos = end;
                return part;
            }
            let n = self.sock.read(&mut buf).expect("leitura");
            assert!(n > 0, "cliente fechou esperando {marker:?}: {}", self.acc);
            self.acc.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    }
    fn send(&mut self, s: &str) {
        self.sock.write_all(s.as_bytes()).unwrap();
    }
}

fn server(password: &'static str) -> (u16, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut c = Conn { sock, acc: String::new(), pos: 0 };
        c.wait_for("<stream:stream");
        c.send(&format!(
            "{HEADER}<stream:features><mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>\
             <mechanism>PLAIN</mechanism></mechanisms></stream:features>"
        ));
        let auth = c.wait_for("</auth>");
        let expected = xmpp_probe::crypto::base64_encode(format!("\0teste1\0{password}").as_bytes());
        if !auth.contains(&expected) {
            c.send("<failure xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><not-authorized/></failure>");
            return c.acc;
        }
        c.send("<success xmlns='urn:ietf:params:xml:ns:xmpp-sasl'/>");
        c.wait_for("<stream:stream");
        c.send(&format!("{HEADER}<stream:features><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'/></stream:features>"));
        c.wait_for("</iq>");
        c.send("<iq id='bind1' type='result'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'><jid>teste1@lumia.test/lumia</jid></bind></iq>");
        c.wait_for("</iq>");
        c.send("<iq id='ping1' type='result'/>");

        c.wait_for("<presence/>");
        c.send(
            "<presence from='teste1@lumia.test/lumia'/>\
             <presence from='teste2@lumia.test/web'/>\
             <presence from='teste2@lumia.test' type='subscribe'/>\
             <message from='teste2@lumia.test/web' type='chat'><body>oi, Lumia</body></message>",
        );
        // O cliente aprova o pedido e pede a presença de volta (RFC 6121, 3.1).
        c.wait_for("<presence to='teste2@lumia.test' type='subscribed'/>");
        c.wait_for("<presence to='teste2@lumia.test' type='subscribe'/>");
        let reply = c.wait_for("</message>");
        assert!(reply.contains("to='teste2@lumia.test'") && reply.contains("<body>oi, PC</body>"), "{reply}");
        c.wait_for("<presence type='unavailable'/>");
        c.wait_for("</stream:stream>");
        c.send("</stream:stream>");
        c.acc
    });
    (port, h)
}

fn config(port: u16, password: &str) -> LoginConfig {
    let mut s = ProbeConfig::new("127.0.0.1", "lumia.test");
    s.port = port;
    s.timeout = Duration::from_secs(10);
    let mut cfg = LoginConfig::new(s, "teste1", password);
    cfg.use_tls = false;
    cfg.mechanism = Some(Mechanism::Plain);
    cfg.resource = "lumia".into();
    cfg
}

fn next(s: &Session) -> Event {
    s.wait_event(Duration::from_secs(10)).expect("evento não chegou")
}

#[test]
fn session_receives_sends_and_quits() {
    let (port, srv) = server("segredo");
    let mut s = Session::start(config(port, "segredo"));

    assert_eq!(next(&s), Event::Online { jid: "teste1@lumia.test/lumia".into(), tls: None });
    // O eco da própria presença não aparece; a do contato sim.
    assert_eq!(
        next(&s),
        Event::Presence { from: "teste2@lumia.test/web".into(), state: "online".into() }
    );
    assert_eq!(next(&s), Event::SubscriptionRequest { from: "teste2@lumia.test".into() });
    assert!(s.approve_presence("teste2@lumia.test"));
    assert_eq!(
        next(&s),
        Event::Message(IncomingMessage { from: "teste2@lumia.test/web".into(), body: "oi, Lumia".into() })
    );

    assert!(s.send_message("teste2@lumia.test", "oi, PC"));
    assert_eq!(next(&s), Event::Sent { to: "teste2@lumia.test".into(), body: "oi, PC".into() });

    s.quit();
    srv.join().unwrap();
}

#[test]
fn wrong_password_reports_auth_failed() {
    let (port, srv) = server("segredo");
    let s = Session::start(config(port, "errada"));
    match next(&s) {
        Event::Offline { auth_failed, .. } => assert!(auth_failed),
        other => panic!("esperava Offline, veio {other:?}"),
    }
    srv.join().unwrap();
}
