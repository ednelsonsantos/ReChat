// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Testa a sondagem contra um servidor falso local, sem precisar do Prosody.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use xmpp_probe::{probe, ProbeConfig, StartTlsResult};

fn fake_server(responses: Vec<&'static str>) -> (u16, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut received = String::new();
        let mut buf = [0u8; 2048];
        for resp in responses {
            // Espera algo do cliente antes de cada resposta.
            let n = sock.read(&mut buf).unwrap_or(0);
            received.push_str(&String::from_utf8_lossy(&buf[..n]));
            // Envia em dois pedacos para testar leitura parcial.
            let (a, b) = resp.split_at(resp.len() / 2);
            sock.write_all(a.as_bytes()).unwrap();
            sock.flush().unwrap();
            thread::sleep(Duration::from_millis(20));
            sock.write_all(b.as_bytes()).unwrap();
        }
        // Le o que sobrar (fechamento do stream).
        let n = sock.read(&mut buf).unwrap_or(0);
        received.push_str(&String::from_utf8_lossy(&buf[..n]));
        received
    });
    (port, handle)
}

const FEATURES: &str = "<?xml version='1.0'?><stream:stream xmlns='jabber:client' \
    version='1.0' id='fake-1' from='lumia.test' xmlns:stream='http://etherx.jabber.org/streams'>\
    <stream:features><starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>\
    <mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><mechanism>SCRAM-SHA-1</mechanism>\
    </mechanisms></stream:features>";

#[test]
fn reads_features_and_closes() {
    let (port, server) = fake_server(vec![FEATURES]);
    let mut cfg = ProbeConfig::new("127.0.0.1", "lumia.test");
    cfg.port = port;
    cfg.timeout = Duration::from_secs(5);

    let report = probe(&cfg).expect("sondagem deveria funcionar");
    assert_eq!(report.stream_id.as_deref(), Some("fake-1"));
    assert!(report.starttls_offered);
    assert!(!report.starttls_required);
    assert_eq!(report.sasl_mechanisms, vec!["SCRAM-SHA-1"]);
    assert!(report.starttls_result.is_none());

    let received = server.join().unwrap();
    assert!(received.contains("to='lumia.test'"));
    assert!(received.contains("</stream:stream>"));
}

#[test]
fn starttls_proceed() {
    let (port, server) = fake_server(vec![
        FEATURES,
        "<proceed xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>",
    ]);
    let mut cfg = ProbeConfig::new("127.0.0.1", "lumia.test");
    cfg.port = port;
    cfg.request_starttls = true;
    cfg.timeout = Duration::from_secs(5);

    let report = probe(&cfg).expect("sondagem deveria funcionar");
    assert_eq!(report.starttls_result, Some(StartTlsResult::Proceed));

    let received = server.join().unwrap();
    assert!(received.contains("<starttls"));
}
