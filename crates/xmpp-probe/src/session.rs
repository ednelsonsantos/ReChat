// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sessão XMPP que fica aberta, numa thread própria.
//!
//! Quem usa (a tela do app) conversa com ela por dois canais:
//! - **eventos** que saem: online, mensagem, presença, mensagem enviada, offline;
//! - **comandos** que entram: enviar mensagem, sair.
//!
//! A thread faz o login completo (o mesmo do `login()`), manda presença e fica
//! num laço: executa comandos, lê do socket com timeout curto, trata as stanzas
//! (responde pings e pedidos que não entende) e repassa o que interessa.
//! Sem tráfego por um minuto manda um espaço em branco (keepalive permitido
//! pelo RFC 6120, 4.6.1) para o roteador/NAT não derrubar a conexão parada.

use std::io::{ErrorKind, Read};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::login::{close_stream, establish, message_stanza, process_stanza, send, Established, Incoming};
use crate::stanza::{Item, Splitter};
use crate::{escape_attr, IncomingMessage, LoginConfig, ProbeError};

/// O que a sessão avisa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Login feito; `tls` descreve a cifra, se houver.
    Online { jid: String, tls: Option<String> },
    Message(IncomingMessage),
    Presence { from: String, state: String },
    /// `from` pediu para ver a nossa presença; responda com `approve_presence`
    /// (o servidor guarda o pedido e o reentrega a cada login até a resposta).
    SubscriptionRequest { from: String },
    /// Uma mensagem nossa foi entregue ao servidor.
    Sent { to: String, body: String },
    /// A sessão acabou. `auth_failed`: o servidor recusou usuário/senha.
    Offline { reason: String, auth_failed: bool },
}

enum Command {
    Send { to: String, body: String },
    /// Aprova o pedido de presença de `jid` e pede a dele de volta.
    ApprovePresence { jid: String },
    /// Só pede para ver a presença de `jid`.
    RequestPresence { jid: String },
    Quit,
}

/// Quanto tempo cada leitura espera antes de olhar os comandos de novo.
const POLL: Duration = Duration::from_millis(250);
/// Silêncio máximo antes do keepalive.
const KEEPALIVE: Duration = Duration::from_secs(60);

/// Uma sessão rodando. Ao ser descartada, sai de forma educada.
pub struct Session {
    events: Receiver<Event>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// Começa a conectar em outra thread. O primeiro evento é `Online` ou `Offline`.
    pub fn start(cfg: LoginConfig) -> Self {
        let (event_tx, events) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("xmpp-session".into())
            .spawn(move || run(cfg, event_tx, command_rx))
            .ok();
        Self { events, commands, thread }
    }

    /// Próximo evento, sem esperar.
    pub fn try_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Próximo evento, esperando até `timeout`.
    pub fn wait_event(&self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    /// Pede o envio de uma mensagem. Falso se a sessão já acabou.
    pub fn send_message(&self, to: &str, body: &str) -> bool {
        self.commands
            .send(Command::Send { to: to.to_string(), body: body.to_string() })
            .is_ok()
    }

    /// Deixa `jid` ver a nossa presença (RFC 6121, 3.1.3) e pede a dele de volta
    /// (3.1.1), para os dois se verem online. Falso se a sessão já acabou.
    pub fn approve_presence(&self, jid: &str) -> bool {
        self.commands.send(Command::ApprovePresence { jid: jid.to_string() }).is_ok()
    }

    /// Pede para ver a presença de `jid` (RFC 6121, 3.1.1). O contato decide se
    /// aceita; o servidor guarda o pedido até a resposta. Falso se a sessão acabou.
    pub fn request_presence(&self, jid: &str) -> bool {
        self.commands.send(Command::RequestPresence { jid: jid.to_string() }).is_ok()
    }

    /// Sai: presença "offline", fecha o stream e espera a thread terminar.
    pub fn quit(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.quit();
    }
}

fn run(cfg: LoginConfig, events: Sender<Event>, commands: Receiver<Command>) {
    let Established { mut stream, buf, stanzas_from, report } = match establish(&cfg) {
        Ok(e) => e,
        Err(e) => {
            let auth_failed = matches!(e, ProbeError::AuthFailed { .. });
            let _ = events.send(Event::Offline { reason: e.to_string(), auth_failed });
            return;
        }
    };
    let jid = report.jid.clone();
    let tls = report.tls.as_ref().map(|t| format!("{} ({})", t.version, t.cipher_suite));
    if events.send(Event::Online { jid: jid.clone(), tls }).is_err() {
        return; // ninguém mais escuta
    }

    let mut buf = buf;
    let result = (|| -> Result<String, ProbeError> {
        let mut splitter = Splitter::new();
        splitter.push(&buf[stanzas_from..]);
        send(&mut stream, "<presence/>")?;
        stream.set_read_timeout(Some(POLL)).map_err(ProbeError::Io)?;

        let mut chunk = [0u8; 4096];
        let mut pending_utf8: Vec<u8> = Vec::new();
        let mut last_sent = Instant::now();
        let mut next_id = 1u64;

        loop {
            // 1. Comandos de quem usa a sessão.
            loop {
                match commands.try_recv() {
                    Ok(Command::Send { to, body }) => {
                        send(&mut stream, &message_stanza(&format!("m{next_id}"), &to, &body))?;
                        next_id += 1;
                        last_sent = Instant::now();
                        if events.send(Event::Sent { to, body }).is_err() {
                            return Ok("o app fechou".into());
                        }
                    }
                    Ok(Command::ApprovePresence { jid }) => {
                        let to = escape_attr(&jid);
                        send(
                            &mut stream,
                            &format!("<presence to='{to}' type='subscribed'/><presence to='{to}' type='subscribe'/>"),
                        )?;
                        last_sent = Instant::now();
                    }
                    Ok(Command::RequestPresence { jid }) => {
                        send(&mut stream, &format!("<presence to='{}' type='subscribe'/>", escape_attr(&jid)))?;
                        last_sent = Instant::now();
                    }
                    Ok(Command::Quit) | Err(TryRecvError::Disconnected) => {
                        let _ = send(&mut stream, "<presence type='unavailable'/>");
                        close_stream(&mut stream, &mut buf);
                        return Ok("saiu".into());
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }

            // 2. Stanzas completas que já chegaram.
            while let Some(item) = splitter.next_item() {
                let event = match item {
                    Item::StreamEnd => return Ok("o servidor fechou a conexao".into()),
                    Item::Element(el) => match process_stanza(&mut stream, &el, &jid)? {
                        Some(Incoming::Message(m)) => Some(Event::Message(m)),
                        Some(Incoming::Presence { from, state }) => Some(Event::Presence { from, state }),
                        Some(Incoming::SubscriptionRequest { from }) => Some(Event::SubscriptionRequest { from }),
                        Some(Incoming::PingAnswered | Incoming::IqRefused) => {
                            last_sent = Instant::now();
                            None
                        }
                        None => None,
                    },
                };
                if let Some(ev) = event {
                    if events.send(ev).is_err() {
                        return Ok("o app fechou".into());
                    }
                }
            }

            // 3. Mais dados do servidor (espera no máximo POLL).
            match stream.read(&mut chunk) {
                Ok(0) => return Ok("o servidor fechou a conexao".into()),
                Ok(n) => {
                    pending_utf8.extend_from_slice(&chunk[..n]);
                    let valid = match std::str::from_utf8(&pending_utf8) {
                        Ok(s) => s.len(),
                        Err(e) => e.valid_up_to(),
                    };
                    let text = String::from_utf8_lossy(&pending_utf8[..valid]).into_owned();
                    pending_utf8.drain(..valid);
                    splitter.push(&text);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(ProbeError::Io(e)),
            }

            // 4. Keepalive.
            if last_sent.elapsed() >= KEEPALIVE {
                send(&mut stream, " ")?;
                last_sent = Instant::now();
            }
        }
    })();

    let reason = match result {
        Ok(r) => r,
        Err(e) => e.to_string(),
    };
    let _ = events.send(Event::Offline { reason, auth_failed: false });
}
