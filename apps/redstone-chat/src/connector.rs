// Copyright (c) 2026 Ednelson dos santos
// Baseado em prose-core-client/prose-xmpp/src/connector/xmpp_rs.rs
// (Copyright: 2023, Marc Bauer <mb@nesium.com>).
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Conector XMPP do Prose com servidor escolhido pelo usuário.
//!
//! O conector do Prose sempre acha o servidor pelo DNS (SRV). Este é o mesmo,
//! com uma diferença: se a tela de login informar host e porta ("Opções
//! avançadas de servidor"), conecta direto neles (`ServerConfig::Manual` do
//! tokio-xmpp). O certificado continua sendo verificado pelo domínio da conta.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use futures::stream::StreamExt;
use futures::SinkExt;
use jid::FullJid;
use minidom::Element;
use prose_xmpp::client::ConnectorProvider;
use prose_xmpp::connector::{
    Connection as ConnectionTrait, ConnectionError, ConnectionEvent, ConnectionEventHandler,
    Connector as ConnectorTrait,
};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::mpsc;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use tokio::{task, time};
use tokio_xmpp::starttls::ServerConfig;
use tokio_xmpp::{AsyncClient, AsyncConfig, Error, Event, Packet};

type XmppClient = AsyncClient<ServerConfig>;

/// Servidor manual: (host, porta). `None`: achar pelo DNS (SRV), como o Prose.
pub type Server = Option<(String, u16)>;

struct Connector {
    server: Server,
    leaving: Leaving,
    keys: Arc<crate::omemo_keys::Keys>,
}

/// Ligada pela sessão antes de ela mesma pedir o fim da conexão (trocar de
/// conta, sair, fechar o app, nome novo). Sem ela, um `disconnect` só pode
/// ser o Prose desistindo depois do ping sem resposta.
pub type Leaving = Arc<AtomicBool>;

pub fn provider(server: Server, leaving: Leaving, keys: Arc<crate::omemo_keys::Keys>) -> ConnectorProvider {
    Box::new(move || Box::new(Connector { server: server.clone(), leaving: leaving.clone(), keys: keys.clone() }))
}

fn init_client(jid: &FullJid, password: SecretString, server: &Server) -> XmppClient {
    let server = match server {
        Some((host, port)) => ServerConfig::Manual { host: host.clone(), port: *port },
        None => ServerConfig::UseSrv,
    };
    AsyncClient::new_with_config(AsyncConfig {
        jid: jid.clone().into(),
        password: password.expose_secret().to_string(),
        server,
    })
}

#[async_trait]
impl ConnectorTrait for Connector {
    async fn connect(
        &self,
        jid: &FullJid,
        password: SecretString,
        event_handler: ConnectionEventHandler,
    ) -> Result<Box<dyn ConnectionTrait>, ConnectionError> {
        crate::log(&match &self.server {
            Some((host, port)) => format!("login {}: servidor manual {host}:{port}", jid.to_bare()),
            None => format!("login {}: servidor pelo DNS (SRV)", jid.to_bare()),
        });
        let mut client = init_client(jid, password, &self.server);
        client.set_reconnect(false);

        while let Some(event) = client.next().await {
            match event {
                Event::Disconnected(Error::Auth(e)) => {
                    // Só "not-authorized" é senha errada; o resto (conta
                    // desativada, servidor segurando por tentativas demais,
                    // erro no SCRAM daqui) aparece com o motivo.
                    crate::log(&format!("login recusado: {e:?}"));
                    return Err(auth_error(e));
                }
                Event::Disconnected(e) => return Err(ConnectionError::Generic { msg: e.to_string() }),
                Event::Online { .. } => break,
                Event::Stanza(stanza) => {
                    return Err(ConnectionError::Generic {
                        msg: format!("Received unexpected stanza {:?}", stanza),
                    });
                }
            }
        }
        Ok(Box::new(Connection::new(client, event_handler, self.leaving.clone(), self.keys.clone())))
    }
}

fn auth_error(e: tokio_xmpp::AuthError) -> ConnectionError {
    use tokio_xmpp::AuthError;
    use tokio_xmpp::parsers::sasl::DefinedCondition as C;
    let msg = match e {
        AuthError::Fail(C::NotAuthorized) => return ConnectionError::InvalidCredentials,
        AuthError::Fail(C::AccountDisabled) => "a conta está desativada no servidor".to_string(),
        AuthError::Fail(C::CredentialsExpired) => "a senha expirou no servidor".to_string(),
        AuthError::Fail(C::TemporaryAuthFailure) => {
            "o servidor recusou por agora (tentativas demais?): espere alguns minutos".to_string()
        }
        AuthError::Fail(other) => format!("o servidor recusou o login ({other:?})"),
        AuthError::NoMechanism => "o servidor não oferece um jeito de login que o app conheça".to_string(),
        AuthError::Sasl(err) => format!("erro no login (SASL) deste lado: {err:?}"),
        other => format!("login recusado ({other:?})"),
    };
    ConnectionError::Generic { msg }
}

struct Connection {
    sender: Arc<UnboundedSender<Packet>>,
    /// Só na conexão "dona" (a que o Prose guarda); as cópias passadas aos
    /// avisos não têm.
    owner: Option<Owner>,
}

/// O que só a conexão dona tem: as tarefas e quem avisar quando ela acaba.
struct Owner {
    event_handler: Arc<ConnectionEventHandler>,
    /// O fim já foi avisado ao Prose (pelo leitor ou por `disconnect`).
    closed: Arc<AtomicBool>,
    /// A sessão pediu o fim (não é queda).
    leaving: Leaving,
    read: JoinHandle<()>,
    write: JoinHandle<()>,
    ping: JoinHandle<()>,
    timeout: JoinHandle<()>,
}

impl Connection {
    fn new(client: XmppClient, event_handler: ConnectionEventHandler, leaving: Leaving, keys: Arc<crate::omemo_keys::Keys>) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let sender = Arc::new(tx);
        let (mut writer, mut reader) = client.split();
        let event_handler = Arc::new(event_handler);
        let closed = Arc::new(AtomicBool::new(false));

        let read_handle = {
            let sender = sender.clone();
            let event_handler = event_handler.clone();
            let closed = closed.clone();
            task::spawn(async move {
                while let Some(event) = reader.next().await {
                    let conn = Connection::with_sender(sender.clone());
                    match event {
                        Event::Disconnected(err) => {
                            if closed.swap(true, Ordering::SeqCst) {
                                break;
                            }
                            (event_handler)(
                                Box::new(conn),
                                ConnectionEvent::Disconnected {
                                    error: Some(ConnectionError::Generic { msg: err.to_string() }),
                                },
                            )
                            .await;
                            break;
                        }
                        Event::Online { .. } => (),
                        Event::Stanza(mut stanza) => {
                            if fix_omemo_prekey(&mut stanza) > 0
                                && !PREKEY_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed)
                            {
                                crate::log("OMEMO: prekey=\"0\"/\"1\" (Monal e clientes de iOS) trocado por false/true para o Prose ler");
                            }
                            // Mensagem OMEMO que já abriu: não é aberta de novo.
                            keys.note(&mut stanza);
                            // Retirada no formato atual (Gajim, Conversations): o
                            // Prose só lê o antigo.
                            if retract_incoming(&mut stanza) > 0 && !RETRACT_LOGGED.swap(true, Ordering::Relaxed) {
                                crate::log("retirada no formato novo (message-retract:1) convertida para o Prose ler");
                            }
                            // O Prose não guarda o marcador de figurinha (XEP-0449).
                            if crate::sticker::scan(&stanza) && !STICKER_LOGGED.swap(true, Ordering::Relaxed) {
                                crate::log("figurinha recebida (XEP-0449): marcador anotado");
                            }
                            (event_handler)(Box::new(conn), ConnectionEvent::Stanza(stanza)).await;
                        }
                    }
                }
            })
        };

        let write_handle = task::spawn(async move {
            while let Some(packet) = rx.recv().await {
                if writer.send(packet).await.is_err() {
                    break;
                }
            }
        });

        // Os dois relógios que o Prose usa (ping a cada 60 s, prazos a cada 2 s).
        let timer = |every: Duration, event: fn() -> ConnectionEvent| {
            let sender = sender.clone();
            let event_handler = event_handler.clone();
            task::spawn(async move {
                let mut interval = time::interval(every);
                loop {
                    let conn = Connection::with_sender(sender.clone());
                    interval.tick().await;
                    let fut = (event_handler)(Box::new(conn), event());
                    task::spawn(async move { fut.await });
                }
            })
        };
        let ping_handle = timer(Duration::from_secs(60), || ConnectionEvent::PingTimer);
        let timeout_handle = timer(Duration::from_secs(2), || ConnectionEvent::TimeoutTimer);

        Connection {
            sender,
            owner: Some(Owner {
                event_handler,
                closed,
                leaving,
                read: read_handle,
                write: write_handle,
                ping: ping_handle,
                timeout: timeout_handle,
            }),
        }
    }

    fn with_sender(sender: Arc<UnboundedSender<Packet>>) -> Self {
        Connection { sender, owner: None }
    }
}

impl Drop for Connection {
    /// A conexão dona saiu das mãos do Prose: as tarefas dela param (antes
    /// ficavam vivas e cada reconexão somava mais um relógio de ping).
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() {
            owner.read.abort();
            owner.ping.abort();
            owner.timeout.abort();
            // O escritor ainda manda o fim do fluxo; numa conexão morta ele
            // poderia esperar para sempre.
            let write = owner.write;
            match tokio::runtime::Handle::try_current() {
                Ok(rt) => {
                    rt.spawn(async move {
                        time::sleep(Duration::from_secs(5)).await;
                        write.abort();
                    });
                }
                Err(_) => write.abort(),
            }
        }
    }
}

static PREKEY_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STICKER_LOGGED: AtomicBool = AtomicBool::new(false);
static RETRACT_LOGGED: AtomicBool = AtomicBool::new(false);

const RETRACT_OLD: &str = "urn:xmpp:message-retract:0";
const RETRACT_NEW: &str = "urn:xmpp:message-retract:1";
const FASTEN: &str = "urn:xmpp:fasten:0";

/// Retirar mensagem (XEP-0424): o Prose ainda manda o formato antigo
/// (`<apply-to><retract :0/></apply-to>`), que o Gajim não reconhece e mostra
/// como texto ("This person attempted to retract..."). Aqui o formato atual
/// (`<retract :1 id=.../>`) vai junto no mesmo stanza.
fn retract_outgoing(stanza: &mut Element) -> bool {
    if stanza.name() != "message" || stanza.has_child("retract", RETRACT_NEW) {
        return false;
    }
    let Some(id) = stanza
        .get_child("apply-to", FASTEN)
        .filter(|a| a.has_child("retract", RETRACT_OLD))
        .and_then(|a| a.attr("id"))
        .map(str::to_string)
    else {
        return false;
    };
    stanza.append_child(Element::builder("retract", RETRACT_NEW).attr("id", id).build());
    if let Some(fallback) = stanza.get_child_mut("fallback", "urn:xmpp:fallback:0") {
        fallback.set_attr("for", RETRACT_NEW);
    }
    if !stanza.has_child("store", "urn:xmpp:hints") {
        stanza.append_child(Element::builder("store", "urn:xmpp:hints").build());
    }
    true
}

/// O caminho inverso: uma retirada no formato atual, vinda do Gajim ou do
/// Conversations, ganha o formato antigo para o Prose apagar a mensagem
/// (também dentro de cópias e do histórico).
fn retract_incoming(elem: &mut Element) -> usize {
    let mut fixed = 0;
    if elem.name() == "message" && !elem.has_child("apply-to", FASTEN) {
        if let Some(id) = elem.get_child("retract", RETRACT_NEW).and_then(|r| r.attr("id")).map(str::to_string) {
            elem.append_child(
                Element::builder("apply-to", FASTEN)
                    .attr("id", id)
                    .append(Element::builder("retract", RETRACT_OLD).build())
                    .build(),
            );
            fixed += 1;
        }
    }
    for child in elem.children_mut() {
        fixed += retract_incoming(child);
    }
    fixed
}

/// O Monal (e os clientes de iOS e macOS feitos a partir dele) marca as chaves
/// OMEMO com prekey="0" ou "1", que o XML aceita como booleano. O xmpp-parsers
/// do Prose só aceita "true"/"false" e, quando falha, descarta o <encrypted>
/// inteiro: a mensagem some sem ser decifrada. Aqui, antes de o Prose ler,
/// "0"/"1" viram "false"/"true" (também dentro de cópias e do histórico).
fn fix_omemo_prekey(elem: &mut Element) -> usize {
    let mut fixed = 0;
    if elem.is("key", "eu.siacs.conversations.axolotl") {
        let value = match elem.attr("prekey") {
            Some("1") => Some("true"),
            Some("0") => Some("false"),
            _ => None,
        };
        if let Some(value) = value {
            elem.set_attr("prekey", value);
            fixed += 1;
        }
    }
    for child in elem.children_mut() {
        fixed += fix_omemo_prekey(child);
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prekey_numerico_vira_booleano() {
        let xml = "<message xmlns='jabber:client'><encrypted xmlns='eu.siacs.conversations.axolotl'><header sid='1'><key prekey='0' rid='2'>AA==</key><key prekey='1' rid='3'>AA==</key><key rid='4'>AA==</key><iv>AA==</iv></header></encrypted></message>";
        let mut elem: Element = xml.parse().unwrap();
        assert_eq!(fix_omemo_prekey(&mut elem), 2);
        let keys: Vec<_> = elem.children().next().unwrap().children().next().unwrap().children().filter(|c| c.name() == "key").map(|k| k.attr("prekey")).collect();
        assert_eq!(keys, vec![Some("false"), Some("true"), None]);
    }

    #[test]
    fn retirada_sai_nos_dois_formatos() {
        let xml = "<message xmlns='jabber:client' id='r1' to='a@b' type='chat'><body>This person attempted to retract a previous message, but it's unsupported by your client.</body><apply-to xmlns='urn:xmpp:fasten:0' id='msg-id'><retract xmlns='urn:xmpp:message-retract:0'/></apply-to><fallback xmlns='urn:xmpp:fallback:0'/></message>";
        let mut elem: Element = xml.parse().unwrap();
        assert!(retract_outgoing(&mut elem));
        assert_eq!(elem.get_child("retract", RETRACT_NEW).and_then(|r| r.attr("id")), Some("msg-id"));
        assert_eq!(elem.get_child("fallback", "urn:xmpp:fallback:0").and_then(|f| f.attr("for")), Some(RETRACT_NEW));
        assert!(!retract_outgoing(&mut elem));
    }

    #[test]
    fn retirada_nova_vira_antiga_para_o_prose() {
        let xml = "<message xmlns='jabber:client' from='a@b/c' type='chat'><result xmlns='urn:xmpp:mam:2'><forwarded xmlns='urn:xmpp:forward:0'><message xmlns='jabber:client' type='chat'><retract xmlns='urn:xmpp:message-retract:1' id='x9'/></message></forwarded></result></message>";
        let mut elem: Element = xml.parse().unwrap();
        assert_eq!(retract_incoming(&mut elem), 1);
        let inner = elem.children().next().unwrap().children().next().unwrap().children().next().unwrap();
        let apply = inner.get_child("apply-to", FASTEN).unwrap();
        assert_eq!(apply.attr("id"), Some("x9"));
        assert!(apply.has_child("retract", RETRACT_OLD));
    }
}

impl ConnectionTrait for Connection {
    fn send_stanza(&self, mut stanza: Element) -> Result<()> {
        // Figurinha: o Prose não põe o marcador XEP-0449; entra aqui.
        crate::sticker::tag_outgoing(&mut stanza);
        if retract_outgoing(&mut stanza) {
            crate::log("retirada enviada nos dois formatos (message-retract:0 e :1)");
        }
        self.sender.send(Packet::Stanza(stanza))?;
        Ok(())
    }

    fn disconnect(&self) {
        let _ = self.sender.send(Packet::StreamEnd);
        // O Prose fecha sozinho quando o ping fica sem resposta (rede caiu sem
        // o Windows avisar), mas não manda o aviso de desconexão: o app ficava
        // "online" sem conexão e nunca entrava de novo. Avisamos aqui.
        let Some(owner) = &self.owner else { return };
        if owner.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        // Fim pedido pelo próprio app: não é queda, ninguém precisa entrar de novo.
        if owner.leaving.load(Ordering::SeqCst) {
            crate::log("conexão principal encerrada pelo app");
            return;
        }
        crate::log("conexão principal fechada pelo Prose (ping sem resposta); avisando para entrar de novo");
        let fut = (owner.event_handler)(
            Box::new(Connection::with_sender(self.sender.clone())),
            ConnectionEvent::Disconnected {
                error: Some(ConnectionError::Generic { msg: "o servidor parou de responder (ping sem resposta)".into() }),
            },
        );
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(fut);
        }
    }
}
