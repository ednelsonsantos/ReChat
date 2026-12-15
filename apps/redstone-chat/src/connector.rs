// Copyright (c) 2026 Ednelson dos santos
// Baseado em prose-core-client/prose-xmpp/src/connector/xmpp_rs.rs
// (Copyright: 2023, Marc Bauer <mb@nesium.com>) e, no login (SASL e bind), em
// tokio-xmpp/src/client/{auth,bind}.rs (xmpp-rs, MPL-2.0).
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Conector XMPP do Prose, com servidor escolhido pelo usuário e retomada de
//! sessão (XEP-0198).
//!
//! O conector do Prose sempre acha o servidor pelo DNS (SRV). Este é o mesmo,
//! com duas diferenças:
//!
//! - se a tela de login informar host e porta ("Opções avançadas de
//!   servidor"), conecta direto neles (`ServerConfig::Manual` do tokio-xmpp).
//!   O certificado continua sendo verificado pelo domínio da conta;
//! - a sessão é retomável, como no Conversations, no Gajim e no Monal. O
//!   `AsyncClient` do tokio-xmpp não faz isso ("TODO: implement session
//!   management"), então o login (SASL e bind) é feito aqui, sobre as partes
//!   públicas dele (TLS e fluxo XMPP). Quando a conexão cai, ou quando o app sai
//!   da tela (a conexão fica "estacionada"), o servidor guarda a sessão: as
//!   salas, o status e o que chegar. Na volta o app pede a sessão anterior, o
//!   servidor reenvia o que faltou e o Prose nem percebe: não entra de novo nas
//!   salas nem recarrega as conversas. Se o servidor recusar, o Prose recebe a
//!   queda e o app entra do zero, como antes.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use futures::stream::StreamExt;
use futures::SinkExt;
use jid::FullJid;
use minidom::Element;
use prose_xmpp::client::ConnectorProvider;
use prose_xmpp::connector::{
    Connection as ConnectionTrait, ConnectionError, ConnectionEvent, ConnectionEventHandler,
    Connector as ConnectorTrait,
};
use sasl::client::mechanisms::{Plain, Scram};
use sasl::client::Mechanism;
use sasl::common::scram::{Sha1, Sha256};
use sasl::common::Credentials;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::mpsc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::{task, time};
use tokio_xmpp::connect::ServerConnector;
use tokio_xmpp::jid::Jid;
use tokio_xmpp::parsers::bind::{BindQuery, BindResponse};
use tokio_xmpp::parsers::iq::{Iq, IqType};
use tokio_xmpp::parsers::ns;
use tokio_xmpp::parsers::sasl::{Auth, Challenge, Failure, Mechanism as XMPPMechanism, Response, Success};
use tokio_xmpp::starttls::ServerConfig;
use tokio_xmpp::xmpp_stream::XMPPStream;
use tokio_xmpp::{AuthError, Error, Packet, ProtocolError};

type Tls = <ServerConfig as ServerConnector>::Stream;
type Stream = XMPPStream<Tls>;

/// Servidor manual: (host, porta). `None`: achar pelo DNS (SRV), como o Prose.
pub type Server = Option<(String, u16)>;

const SM: &str = "urn:xmpp:sm:3";
/// Quanto pedimos ao servidor para guardar a sessão com o app fora da tela (ele
/// pode dar menos). Se o processo morrer estacionado, a sessão fica "online" no
/// servidor até esse prazo; a vigia já aparece online de todo jeito.
const SM_MAX: u64 = 6 * 3600;
/// Pedido de confirmação (`<r/>`) sem nada chegando nesse tempo: a conexão
/// morreu sem o Windows avisar. Menos que os 15 s em que o Prose desiste do
/// ping e derruba tudo.
const SILENT_DEAD: Duration = Duration::from_secs(8);
/// Depois de retomar, os relógios do Prose esperam esse tempo antes de dar por
/// perdidos os pedidos feitos antes da queda (eles vão de novo e são respondidos).
const GRACE: Duration = Duration::from_secs(10);
/// Esperas entre as tentativas de retomar sem rede (~2 min no total); depois
/// disso o Prose recebe a queda e o app entra do zero, como antes.
const RETRY: [u64; 8] = [0, 2, 5, 10, 20, 30, 30, 30];

/// Começo do motivo de queda quando o servidor recusou a retomada: o app entra
/// do zero na hora, sem contar como falha.
pub const RESUME_REFUSED: &str = "retomada de sessão recusada";

struct Connector {
    server: Server,
    leaving: Leaving,
    keys: Arc<crate::omemo_keys::Keys>,
    link: Link,
    outbox: Arc<Outbox>,
}

/// Ligada pela sessão antes de ela mesma pedir o fim da conexão (trocar de
/// conta, sair, fechar o app, nome novo). Sem ela, um `disconnect` só pode
/// ser o Prose desistindo depois do ping sem resposta.
pub type Leaving = Arc<AtomicBool>;

/// O que a tela sabe da conexão principal e como ela estaciona.
pub type Link = Arc<LinkState>;

pub struct LinkState {
    /// App fora da tela: a conexão fica fechada sem encerrar a sessão no servidor.
    parked: watch::Sender<bool>,
    /// O servidor aceitou guardar a sessão (dá para estacionar).
    resumable: AtomicBool,
    /// Há um socket de pé agora (não está estacionada nem retomando).
    live: AtomicBool,
}

impl LinkState {
    pub fn new() -> Link {
        Arc::new(LinkState { parked: watch::channel(false).0, resumable: AtomicBool::new(false), live: AtomicBool::new(false) })
    }

    pub fn resumable(&self) -> bool {
        self.resumable.load(Ordering::SeqCst)
    }

    pub fn live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }

    pub fn park(&self) {
        self.parked.send_replace(true);
    }

    pub fn unpark(&self) {
        self.parked.send_replace(false);
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.parked.subscribe()
    }
}

pub fn provider(
    server: Server,
    leaving: Leaving,
    keys: Arc<crate::omemo_keys::Keys>,
    link: Link,
    outbox: Arc<Outbox>,
) -> ConnectorProvider {
    Box::new(move || {
        Box::new(Connector {
            server: server.clone(),
            leaving: leaving.clone(),
            keys: keys.clone(),
            link: link.clone(),
            outbox: outbox.clone(),
        })
    })
}

fn server_config(server: &Server) -> ServerConfig {
    match server {
        Some((host, port)) => ServerConfig::Manual { host: host.clone(), port: *port },
        None => ServerConfig::UseSrv,
    }
}

/// TLS, SASL e o fluxo autenticado (antes do bind ou da retomada).
async fn open(server: &ServerConfig, jid: &Jid, password: &SecretString) -> Result<Stream, Error> {
    let stream = server.connect(jid, ns::JABBER_CLIENT).await?;
    let binding = <ServerConfig as ServerConnector>::channel_binding(stream.stream.get_ref())?;
    let creds = Credentials::default()
        .with_username(jid.node().map(|n| n.as_str()).unwrap_or_default())
        .with_password(password.expose_secret())
        .with_channel_binding(binding);
    let tls = auth(stream, creds).await?;
    XMPPStream::start(tls, jid.clone(), ns::JABBER_CLIENT.to_owned()).await
}

/// SASL, como o tokio-xmpp (SCRAM-SHA-256, SCRAM-SHA-1, PLAIN).
async fn auth(mut stream: Stream, creds: Credentials) -> Result<Tls, Error> {
    type Make = Box<dyn Fn(&Credentials) -> Option<Box<dyn Mechanism + Send + Sync>> + Send>;
    let local: Vec<Make> = vec![
        Box::new(|c| Scram::<Sha256>::from_credentials(c.clone()).ok().map(|m| Box::new(m) as _)),
        Box::new(|c| Scram::<Sha1>::from_credentials(c.clone()).ok().map(|m| Box::new(m) as _)),
        Box::new(|c| Plain::from_credentials(c.clone()).ok().map(|m| Box::new(m) as _)),
    ];
    let remote: Vec<String> = stream.stream_features.sasl_mechanisms()?.collect();
    for make in local {
        let Some(mut mechanism) = make(&creds) else { continue };
        if !remote.iter().any(|m| m == mechanism.name()) {
            continue;
        }
        let name = XMPPMechanism::from_str(mechanism.name()).map_err(ProtocolError::Parsers)?;
        stream.send_stanza(Auth { mechanism: name, data: mechanism.initial() }).await?;
        loop {
            match stream.next().await {
                Some(Ok(Packet::Stanza(stanza))) => {
                    if let Ok(challenge) = Challenge::try_from(stanza.clone()) {
                        let data = mechanism.response(&challenge.data).map_err(AuthError::Sasl)?;
                        stream.send_stanza(Response { data }).await?;
                    } else if Success::try_from(stanza.clone()).is_ok() {
                        return Ok(stream.into_inner());
                    } else if let Ok(failure) = Failure::try_from(stanza) {
                        return Err(Error::Auth(AuthError::Fail(failure.defined_condition)));
                    }
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e),
                None => return Err(Error::Disconnected),
            }
        }
    }
    Err(AuthError::NoMechanism.into())
}

/// Bind do recurso, como o tokio-xmpp.
async fn bind(stream: &mut Stream) -> Result<(), Error> {
    if !stream.stream_features.can_bind() {
        return Ok(());
    }
    const ID: &str = "resource-bind";
    let resource = stream.jid.resource().map(|r| r.to_string());
    stream.send_stanza(Iq::from_set(ID, BindQuery::new(resource))).await?;
    loop {
        match stream.next().await {
            Some(Ok(Packet::Stanza(stanza))) => match Iq::try_from(stanza) {
                Ok(iq) if iq.id == ID => match iq.payload {
                    IqType::Result(payload) => {
                        if let Some(bound) = payload.and_then(|p| BindResponse::try_from(p).ok()) {
                            stream.jid = bound.into();
                        }
                        return Ok(());
                    }
                    _ => return Err(ProtocolError::InvalidBindResponse.into()),
                },
                _ => {}
            },
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e),
            None => return Err(Error::Disconnected),
        }
    }
}

fn offers_sm(stream: &Stream) -> bool {
    stream.stream_features.0.get_child("sm", SM).is_some()
}

/// Contagem da XEP-0198 (os dois lados contam as stanzas que recebem).
struct Sm {
    /// Identificação para pedir a sessão de volta (`None`: só confirmações).
    id: Option<String>,
    /// Quanto o servidor guarda a sessão (s).
    max: u64,
    /// Stanzas recebidas (o `h` que mandamos).
    inbound: u32,
    /// Stanzas enviadas.
    outbound: u32,
    /// Enviadas e ainda não confirmadas, com o número de cada uma.
    unacked: VecDeque<(u32, Element, DateTime<Utc>)>,
    /// `<r/>` mandado e ainda sem `<a/>`.
    asked: Option<Instant>,
}

impl Sm {
    /// Tira da fila o que o servidor confirmou e devolve essas stanzas.
    fn acked(&mut self, h: u32) -> Vec<Element> {
        let mut done = Vec::new();
        while let Some((n, _, _)) = self.unacked.front() {
            // Contagem circular (volta a 0 depois de 2^32).
            if h.wrapping_sub(*n) < 1 << 31 {
                done.extend(self.unacked.pop_front().map(|(_, el, _)| el));
            } else {
                break;
            }
        }
        done
    }
}

fn is_stanza(el: &Element) -> bool {
    matches!(el.name(), "message" | "presence" | "iq")
}

fn ack(h: u32) -> Element {
    Element::builder("a", SM).attr("h", h.to_string()).build()
}

/// Liga a retomada. Stanzas que chegarem antes da resposta vão para `early`.
async fn enable(stream: &mut Stream, early: &mut Vec<Element>) -> Option<Sm> {
    if !offers_sm(stream) {
        crate::log("conexão principal: o servidor não oferece retomada de sessão (XEP-0198)");
        return None;
    }
    let request = Element::builder("enable", SM).attr("resume", "true").attr("max", SM_MAX.to_string()).build();
    if stream.send(Packet::Stanza(request)).await.is_err() {
        return None;
    }
    let answer = time::timeout(Duration::from_secs(10), async {
        loop {
            match stream.next().await {
                Some(Ok(Packet::Stanza(el))) if el.is("enabled", SM) || el.is("failed", SM) => return Some(el),
                Some(Ok(Packet::Stanza(el))) => early.push(el),
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    })
    .await
    .ok()
    .flatten();
    let Some(el) = answer else {
        crate::log("conexão principal: retomada de sessão sem resposta do servidor; segue sem ela");
        return None;
    };
    if el.is("failed", SM) {
        crate::log(&format!("conexão principal: o servidor recusou a retomada de sessão ({})", String::from(&el)));
        return None;
    }
    let id = el.attr("id").filter(|_| matches!(el.attr("resume"), Some("true" | "1"))).map(str::to_string);
    let max = el.attr("max").and_then(|m| m.parse().ok()).unwrap_or(300);
    match &id {
        Some(_) => crate::log(&format!("conexão principal: sessão retomável ligada (XEP-0198), o servidor guarda por {max} s")),
        None => crate::log("conexão principal: confirmações ligadas (XEP-0198), sem retomada"),
    }
    Some(Sm { id, max, inbound: 0, outbound: 0, unacked: VecDeque::new(), asked: None })
}

enum ResumeError {
    /// O servidor não tem mais a sessão (ou recusou o login).
    Refused(String),
    /// Sem rede ou sem resposta: dá para tentar de novo.
    Net(String),
}

/// Pede a sessão anterior. Devolve o fluxo e quantas das nossas o servidor tinha.
async fn try_resume(ctx: &Ctx, sm: &Sm) -> Result<(Stream, u32), ResumeError> {
    let Some(id) = &sm.id else { return Err(ResumeError::Refused("sessão sem identificação".into())) };
    let mut stream = open(&ctx.server, &ctx.jid, &ctx.password).await.map_err(|e| match e {
        Error::Auth(e) => ResumeError::Refused(format!("login: {e:?}")),
        e => ResumeError::Net(e.to_string()),
    })?;
    if !offers_sm(&stream) {
        return Err(ResumeError::Refused("o servidor não oferece mais".into()));
    }
    let request = Element::builder("resume", SM).attr("h", sm.inbound.to_string()).attr("previd", id.as_str()).build();
    stream.send(Packet::Stanza(request)).await.map_err(|e| ResumeError::Net(e.to_string()))?;
    loop {
        match stream.next().await {
            Some(Ok(Packet::Stanza(el))) if el.is("resumed", SM) => {
                let h = el.attr("h").and_then(|h| h.parse().ok()).unwrap_or(sm.outbound);
                return Ok((stream, h));
            }
            Some(Ok(Packet::Stanza(el))) if el.is("failed", SM) => return Err(ResumeError::Refused(String::from(&el))),
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(ResumeError::Net(e.to_string())),
            None => return Err(ResumeError::Net("conexão fechada".into())),
        }
    }
}

enum Retry {
    /// O app saiu da tela no meio: fica estacionada.
    Parked,
    /// Desistiu: o Prose recebe a queda.
    Failed(String),
}

/// Retoma a sessão, tentando de novo enquanto faltar rede.
async fn reconnect(ctx: &Ctx, sm: &mut Sm, park: &mut watch::Receiver<bool>, since: Instant) -> Result<Stream, Retry> {
    for (i, wait) in RETRY.iter().enumerate() {
        if *wait > 0 {
            tokio::select! {
                _ = time::sleep(Duration::from_secs(*wait)) => {}
                _ = park.changed() => {}
            }
        }
        if *park.borrow() {
            return Err(Retry::Parked);
        }
        if since.elapsed().as_secs() + 30 >= sm.max {
            crate::log(&format!("conexão principal: a sessão guardada no servidor já venceu ({} s); entrando do zero", sm.max));
            return Err(Retry::Failed(format!("{RESUME_REFUSED}: venceu")));
        }
        let started = Instant::now();
        match time::timeout(Duration::from_secs(30), try_resume(ctx, sm)).await {
            Ok(Ok((mut stream, h))) => {
                let before = sm.unacked.len();
                ctx.outbox.confirm(&sm.acked(h));
                let mut resent = 0;
                for (_, el, _) in &sm.unacked {
                    if stream.send(Packet::Stanza(el.clone())).await.is_err() {
                        break;
                    }
                    resent += 1;
                }
                crate::log(&format!(
                    "conexão principal: sessão retomada (XEP-0198) em {} ms, {} s depois de sair; sem entrar de novo nas salas; reenviei {resent} de {before} nossa(s)",
                    started.elapsed().as_millis(),
                    since.elapsed().as_secs(),
                ));
                return Ok(stream);
            }
            Ok(Err(ResumeError::Refused(why))) => {
                crate::log(&format!("conexão principal: retomada de sessão recusada ({why}); entrando do zero"));
                return Err(Retry::Failed(format!("{RESUME_REFUSED}: {why}")));
            }
            Ok(Err(ResumeError::Net(e))) => {
                let next = RETRY.get(i + 1).map_or("desisto".to_string(), |s| format!("nova tentativa em {s} s"));
                crate::log(&format!("conexão principal: retomada sem rede ({e}); {next}"));
            }
            Err(_) => {
                let next = RETRY.get(i + 1).map_or("desisto".to_string(), |s| format!("nova tentativa em {s} s"));
                crate::log(&format!("conexão principal: retomada sem resposta em 30 s; {next}"));
            }
        }
    }
    Err(Retry::Failed("sem rede para retomar a sessão".into()))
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
        let server = server_config(&self.server);
        let jid: Jid = jid.clone().into();
        let mut stream = match open(&server, &jid, &password).await {
            Ok(s) => s,
            Err(Error::Auth(e)) => {
                // Só "not-authorized" é senha errada; o resto (conta
                // desativada, servidor segurando por tentativas demais,
                // erro no SCRAM daqui) aparece com o motivo.
                crate::log(&format!("login recusado: {e:?}"));
                return Err(auth_error(e));
            }
            Err(e) => return Err(ConnectionError::Generic { msg: e.to_string() }),
        };
        bind(&mut stream).await.map_err(|e| ConnectionError::Generic { msg: e.to_string() })?;
        let mut early = Vec::new();
        let sm = enable(&mut stream, &mut early).await;
        self.link.resumable.store(sm.as_ref().is_some_and(|s| s.id.is_some()), Ordering::SeqCst);
        self.link.live.store(true, Ordering::SeqCst);
        let ctx = Ctx {
            server,
            jid,
            password,
            link: self.link.clone(),
            keys: self.keys.clone(),
            event_handler: Arc::new(event_handler),
            sender: Arc::new(mpsc::unbounded_channel().0),
            closed: Arc::new(AtomicBool::new(false)),
            leaving: self.leaving.clone(),
            hold: Arc::new(Mutex::new(None)),
            outbox: self.outbox.clone(),
        };
        // Mensagens de conexões anteriores (até de outra abertura do app) que
        // o servidor não confirmou: conferidas no arquivo e reenviadas se faltarem.
        let pending = self.outbox.snapshot();
        Ok(Box::new(Connection::new(ctx, stream, sm, early, pending, self.leaving.clone())))
    }
}

fn auth_error(e: AuthError) -> ConnectionError {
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

/// O que a tarefa da conexão precisa para conversar com o Prose e para retomar.
#[derive(Clone)]
struct Ctx {
    server: ServerConfig,
    jid: Jid,
    password: SecretString,
    link: Link,
    keys: Arc<crate::omemo_keys::Keys>,
    event_handler: Arc<ConnectionEventHandler>,
    sender: Arc<UnboundedSender<Packet>>,
    /// O fim já foi avisado ao Prose (pela tarefa ou por `disconnect`).
    closed: Arc<AtomicBool>,
    /// A sessão pediu o fim (não é queda).
    leaving: Leaving,
    /// Relógios do Prose parados até esse instante (sem conexão, ou logo
    /// depois de retomar). `None`: correndo.
    hold: Arc<Mutex<Option<Instant>>>,
    /// Nossas mensagens ainda sem confirmação, também em arquivo.
    outbox: Arc<Outbox>,
}

impl Ctx {
    fn hold_until(&self, until: Option<Instant>) {
        if let Ok(mut h) = self.hold.lock() {
            *h = until;
        }
    }

    fn offline(&self) {
        self.link.live.store(false, Ordering::SeqCst);
        // Bem longe: só a volta solta os relógios.
        self.hold_until(Some(Instant::now() + Duration::from_secs(10 * 365 * 24 * 3600)));
    }

    fn online(&self) {
        self.link.live.store(true, Ordering::SeqCst);
        self.hold_until(Some(Instant::now() + GRACE));
    }

    fn timers_running(&self) -> bool {
        self.hold.lock().map_or(true, |h| h.is_none_or(|t| Instant::now() >= t))
    }

    /// Avisa o Prose da queda (uma vez só).
    async fn report(&self, msg: String) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.link.live.store(false, Ordering::SeqCst);
        (self.event_handler)(
            Box::new(Connection::with_sender(self.sender.clone(), self.outbox.clone())),
            ConnectionEvent::Disconnected { error: Some(ConnectionError::Generic { msg }) },
        )
        .await;
    }

    /// Entrega ao Prose, com os ajustes que ele precisa para ler.
    async fn deliver(&self, mut stanza: Element) {
        if fix_omemo_prekey(&mut stanza) > 0 && !PREKEY_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log("OMEMO: prekey=\"0\"/\"1\" (Monal e clientes de iOS) trocado por false/true para o Prose ler");
        }
        // Mensagem OMEMO que já abriu: não é aberta de novo.
        self.keys.note(&mut stanza);
        // Retirada no formato atual (Gajim, Conversations): o Prose só lê o antigo.
        if retract_incoming(&mut stanza) > 0 && !RETRACT_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log("retirada no formato novo (message-retract:1) convertida para o Prose ler");
        }
        // O Prose não guarda o marcador de figurinha (XEP-0449).
        if crate::sticker::scan(&stanza) && !STICKER_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log("figurinha recebida (XEP-0449): marcador anotado");
        }
        let conn = Connection::with_sender(self.sender.clone(), self.outbox.clone());
        (self.event_handler)(Box::new(conn), ConnectionEvent::Stanza(stanza)).await;
    }
}

/// A conexão: lê, escreve, confirma (XEP-0198) e, quando o socket cai ou o
/// app sai da tela, guarda a contagem e retoma a sessão depois.
async fn run(
    ctx: Ctx,
    stream: Stream,
    mut sm: Option<Sm>,
    early: Vec<Element>,
    pending: Vec<Pending>,
    mut rx: UnboundedReceiver<Packet>,
) {
    for el in early {
        ctx.deliver(el).await;
    }
    let mut stream = Some(stream);
    let mut check = Check::start(pending);
    if let (Some(c), Some(s)) = (check.as_mut(), stream.as_mut()) {
        for q in c.queries() {
            if let Err(e) = send_counted(s, &mut sm, q, &ctx.outbox).await {
                crate::log(&format!("conferência no arquivo: a consulta não saiu ({e})"));
            }
        }
    }
    let mut park = ctx.link.subscribe();
    // Quando o socket foi embora (queda ou estacionada).
    let mut gone_at = Instant::now();
    let mut tick = time::interval(Duration::from_secs(2));
    let mut last_in = Instant::now();
    // Stanzas que chegaram logo depois de retomar (o que o servidor guardou).
    let mut replay: Option<(Instant, u32)> = None;
    loop {
        let resumable = sm.as_ref().is_some_and(|s| s.id.is_some());
        if *park.borrow_and_update() && resumable {
            if let Some(mut s) = stream.take() {
                // Confirma o que já chegou e fecha o socket sem `</stream>`: o
                // servidor guarda a sessão para a volta.
                let h = sm.as_ref().map_or(0, |s| s.inbound);
                let _ = time::timeout(Duration::from_secs(2), async {
                    let _ = s.send(Packet::Stanza(ack(h))).await;
                    let _ = s.close().await;
                })
                .await;
                ctx.offline();
                gone_at = Instant::now();
                crate::log("conexão principal estacionada: a sessão fica guardada no servidor para a volta");
            }
            if park.changed().await.is_err() {
                break;
            }
            continue;
        }
        let Some(s) = stream.as_mut() else {
            let Some(state) = sm.as_mut() else { break };
            match reconnect(&ctx, state, &mut park, gone_at).await {
                Ok(new) => {
                    stream = Some(new);
                    state.asked = None;
                    ctx.online();
                    last_in = Instant::now();
                    replay = Some((Instant::now(), 0));
                }
                Err(Retry::Parked) => {}
                Err(Retry::Failed(why)) => {
                    left(&ctx);
                    ctx.report(why).await;
                    break;
                }
            }
            continue;
        };
        // Motivo da queda, se o socket foi embora nesta volta.
        let mut lost: Option<String> = None;
        tokio::select! {
            biased;
            changed = park.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            packet = s.next() => match packet {
                Some(Ok(Packet::Stanza(el))) => {
                    last_in = Instant::now();
                    match sm.as_mut() {
                        Some(state) if el.ns() == SM => {
                            if el.name() == "r" {
                                if let Err(e) = s.send(Packet::Stanza(ack(state.inbound))).await {
                                    lost = Some(e.to_string());
                                }
                            } else if el.name() == "a" {
                                if let Some(h) = el.attr("h").and_then(|h| h.parse().ok()) {
                                    ctx.outbox.confirm(&state.acked(h));
                                }
                                state.asked = None;
                            }
                        }
                        _ => {
                            if let Some(state) = sm.as_mut() {
                                if is_stanza(&el) {
                                    state.inbound = state.inbound.wrapping_add(1);
                                }
                            }
                            if let Some((_, n)) = replay.as_mut() {
                                *n += 1;
                            }
                            // Respostas da conferência no arquivo ficam aqui.
                            if !check.as_mut().is_some_and(|c| c.take(&el)) {
                                ctx.deliver(el).await;
                            }
                        }
                    }
                }
                Some(Ok(Packet::Text(_))) => last_in = Instant::now(),
                Some(Ok(Packet::StreamEnd)) => lost = Some("o servidor encerrou o fluxo".into()),
                Some(Ok(Packet::StreamStart(_))) => lost = Some("início de fluxo inesperado".into()),
                Some(Err(e)) => lost = Some(e.to_string()),
                None => lost = Some("conexão fechada".into()),
            },
            packet = rx.recv() => match packet {
                None => break,
                Some(Packet::StreamEnd) => {
                    let _ = time::timeout(Duration::from_secs(2), s.send(Packet::StreamEnd)).await;
                    break;
                }
                Some(Packet::Stanza(el)) => {
                    if let Err(e) = send_counted(s, &mut sm, el, &ctx.outbox).await {
                        lost = Some(e);
                    }
                }
                Some(other) => {
                    if let Err(e) = s.send(other).await {
                        lost = Some(e.to_string());
                    }
                }
            },
            _ = tick.tick() => {
                // Pedimos confirmação e nada chegou: o socket morreu calado.
                if let Some(t) = sm.as_ref().and_then(|s| s.asked) {
                    if t.elapsed() >= SILENT_DEAD && last_in <= t {
                        lost = Some(format!("{} s sem resposta do servidor", SILENT_DEAD.as_secs()));
                    }
                }
                if let Some((t, n)) = replay {
                    if t.elapsed() >= Duration::from_secs(5) {
                        crate::log(&format!("conexão principal: {n} stanza(s) do servidor nos primeiros 5 s depois de retomar"));
                        replay = None;
                    }
                }
                if let Some(c) = check.as_mut() {
                    for el in c.poll(&ctx.outbox) {
                        if let Err(e) = send_counted(s, &mut sm, el, &ctx.outbox).await {
                            lost = Some(e);
                            break;
                        }
                    }
                    if c.done() {
                        check = None;
                    }
                }
            }
        }
        let Some(why) = lost else { continue };
        if ctx.closed.load(Ordering::SeqCst) {
            break;
        }
        if resumable {
            crate::log(&format!("conexão principal caiu ({why}); retomando a sessão"));
            stream = None;
            gone_at = Instant::now();
            ctx.offline();
            continue;
        }
        left(&ctx);
        ctx.report(why).await;
        break;
    }
    // Ping sem resposta (o Prose fecha) ou fim de outro jeito que não foi pedido.
    left(&ctx);
}

/// Envia contando (XEP-0198); a primeira sem confirmação leva um `<r/>` junto.
async fn send_counted(s: &mut Stream, sm: &mut Option<Sm>, el: Element, outbox: &Outbox) -> Result<(), String> {
    if let Some(state) = sm.as_mut() {
        if is_stanza(&el) {
            state.outbound = state.outbound.wrapping_add(1);
            state.unacked.push_back((state.outbound, el.clone(), Utc::now()));
        }
    }
    let copy = worth(&el).then(|| el.clone());
    s.send(Packet::Stanza(el)).await.map_err(|e| e.to_string())?;
    if let Some(copy) = copy {
        // Sem XEP-0198 nada confirma: sai da lista ao sair pelo socket.
        outbox.sent(&copy, sm.is_some());
    }
    if let Some(state) = sm.as_mut() {
        if state.asked.is_none() && !state.unacked.is_empty() {
            state.asked = Some(Instant::now());
            s.send(Packet::Stanza(Element::builder("r", SM).build())).await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// --- Conferência no arquivo (MAM) do que ficou sem confirmação ---------------
//
// Quando a retomada é recusada, o servidor não diz quais das nossas chegaram.
// As mensagens sem confirmação ficam guardadas aqui, também em arquivo (o
// Windows fecha o app fora da tela quando falta memória), e, no login seguinte
// da mesma conta, o app consulta o arquivo do servidor (o nosso, nas conversas;
// o da sala, nas salas) perto da hora do envio. Achou a mesma identificação:
// chegou. Não achou: vai de novo, com a mesma identificação (quem recebe
// descarta repetida).

const MAM: &str = "urn:xmpp:mam:2";
const QUERY_PREFIX: &str = "rs-confere-";
/// Sem resposta do arquivo nesse tempo: reenvia (repetida não aparece).
const CHECK_WAIT: Duration = Duration::from_secs(20);
/// Sala que ainda não entrou: espera isso antes de reenviar mesmo assim.
const ROOM_WAIT: Duration = Duration::from_secs(60);
/// Guardada há mais que isso: não vai mais de novo.
const OUTBOX_MAX_AGE: i64 = 3 * 24 * 3600;

/// Mensagem nossa sem confirmação do servidor.
#[derive(Clone)]
struct Pending {
    el: Element,
    at: DateTime<Utc>,
    /// Saiu pelo socket (senão nem chegou a sair: reenvia sem consultar).
    sent: bool,
}

fn bare(jid: &str) -> &str {
    jid.split('/').next().unwrap_or(jid)
}

/// Mensagem que vale conferir (não estado de digitação nem recibo).
fn worth(el: &Element) -> bool {
    el.name() == "message"
        && el.children().any(|c| matches!(c.name(), "body" | "encrypted" | "reactions" | "retract" | "apply-to"))
}

/// Sala da mensagem, se for de grupo.
fn room_of(el: &Element) -> Option<String> {
    (el.attr("type") == Some("groupchat")).then(|| bare(el.attr("to").unwrap_or_default()).to_string())
}

/// Identificações da mensagem (atributo e XEP-0359).
fn ids_of(el: &Element) -> Vec<String> {
    let mut ids: Vec<String> = el.attr("id").map(str::to_string).into_iter().collect();
    if let Some(o) = el.get_child("origin-id", "urn:xmpp:sid:0").and_then(|o| o.attr("id")) {
        ids.push(o.to_string());
    }
    ids
}

/// A mesma mensagem nossa (pelo id que o Prose deu).
fn same(a: &Element, b: &Element) -> bool {
    a.attr("id").is_some() && a.attr("id") == b.attr("id")
}

/// Uma linha do arquivo: segundos, saiu (0/1) e a stanza em base64.
fn format_pending(p: &Pending) -> String {
    use base64::Engine;
    let xml = String::from(&p.el);
    format!("{} {} {}\n", p.at.timestamp(), u8::from(p.sent), base64::engine::general_purpose::STANDARD.encode(xml))
}

fn parse_pending(line: &str) -> Option<Pending> {
    use base64::Engine;
    let mut parts = line.split(' ');
    let at = DateTime::<Utc>::from_timestamp(parts.next()?.parse().ok()?, 0)?;
    let sent = match parts.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let xml = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(parts.next()?).ok()?).ok()?;
    let el: Element = xml.parse().ok()?;
    worth(&el).then_some(Pending { el, at, sent })
}

/// As nossas mensagens ainda sem confirmação do servidor, de uma conta: na
/// memória e num arquivo na pasta dela, gravado a cada mudança. Entra quando o
/// Prose manda, sai quando o servidor confirma (ou quando o arquivo dele mostra
/// que chegou).
pub struct Outbox {
    path: PathBuf,
    items: Mutex<Vec<Pending>>,
}

impl Outbox {
    pub fn open(path: PathBuf) -> Arc<Outbox> {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let now = Utc::now();
        let items: Vec<Pending> =
            text.lines().filter_map(parse_pending).filter(|p| (now - p.at).num_seconds() < OUTBOX_MAX_AGE).collect();
        if !items.is_empty() {
            crate::log(&format!(
                "pendentes: {} mensagem(ns) nossa(s) sem confirmação, guardada(s) em arquivo; confiro ao entrar",
                items.len()
            ));
        }
        Arc::new(Outbox { path, items: Mutex::new(items) })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pending>> {
        self.items.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, items: &[Pending]) {
        let result = if items.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        } else {
            // Arquivo novo ao lado e troca: uma queda no meio não perde o antigo.
            let text: String = items.iter().map(format_pending).collect();
            let new = self.path.with_extension("novo");
            std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &self.path))
        };
        if let Err(e) = result {
            crate::log(&format!("pendentes: não gravei o arquivo: {e}"));
        }
    }

    /// O Prose mandou: ainda não saiu pelo socket.
    fn add(&self, el: &Element) {
        if !worth(el) || el.attr("id").is_none() {
            return;
        }
        let mut items = self.lock();
        if items.iter().any(|p| same(&p.el, el)) {
            return;
        }
        items.push(Pending { el: el.clone(), at: Utc::now(), sent: false });
        self.save(&items);
    }

    /// Saiu pelo socket. `tracked`: o servidor vai confirmar (sem XEP-0198 não
    /// há como saber, e ela sai da lista).
    fn sent(&self, el: &Element, tracked: bool) {
        if !worth(el) || el.attr("id").is_none() {
            return;
        }
        let mut items = self.lock();
        match (items.iter().position(|p| same(&p.el, el)), tracked) {
            (Some(i), true) => {
                items[i].sent = true;
                items[i].at = Utc::now();
            }
            (None, true) => items.push(Pending { el: el.clone(), at: Utc::now(), sent: true }),
            (Some(i), false) => {
                items.remove(i);
            }
            (None, false) => return,
        }
        self.save(&items);
    }

    /// Confirmadas pelo servidor (ou achadas no arquivo dele).
    fn confirm(&self, els: &[Element]) {
        if els.is_empty() {
            return;
        }
        let mut items = self.lock();
        let before = items.len();
        items.retain(|p| !els.iter().any(|el| same(&p.el, el)));
        if items.len() != before {
            self.save(&items);
        }
    }

    fn snapshot(&self) -> Vec<Pending> {
        self.lock().clone()
    }

    fn len(&self) -> usize {
        self.lock().len()
    }
}

/// A conexão acabou: o que ficou sem confirmação continua na lista (e no
/// arquivo) para o próximo login da conta.
fn left(ctx: &Ctx) {
    let n = ctx.outbox.len();
    if n == 0 || ctx.leaving.load(Ordering::SeqCst) {
        return;
    }
    crate::log(&format!(
        "conexão principal: {n} mensagem(ns) nossa(s) sem confirmação do servidor; confiro no arquivo ao entrar de novo"
    ));
}

/// Uma consulta ao arquivo: o nosso (`None`) ou o de uma sala.
struct Query {
    id: String,
    archive: Option<String>,
    done: bool,
    /// Respondeu com erro (sem arquivo, por exemplo): o que é dela vai de novo.
    blind: bool,
}

struct Check {
    /// Esperando o veredito do arquivo.
    items: Vec<Pending>,
    queries: Vec<Query>,
    /// Identificações achadas no arquivo.
    found: HashSet<String>,
    /// Decididas para reenviar, esperando a sala entrar (as de conversa saem logo).
    missing: Vec<Element>,
    /// Salas em que já entramos nesta conexão.
    joined: HashSet<String>,
    started: Instant,
    decided: bool,
    arrived: usize,
    resent: usize,
}

impl Check {
    fn start(items: Vec<Pending>) -> Option<Check> {
        if items.is_empty() {
            return None;
        }
        let sent = items.iter().filter(|p| p.sent).count();
        crate::log(&format!(
            "conferência no arquivo: {} mensagem(ns) da conexão anterior sem confirmação ({} não chegaram a sair); consultando o servidor",
            items.len(),
            items.len() - sent
        ));
        let mut c = Check {
            items: Vec::new(),
            queries: Vec::new(),
            found: HashSet::new(),
            missing: Vec::new(),
            joined: HashSet::new(),
            started: Instant::now(),
            decided: false,
            arrived: 0,
            resent: 0,
        };
        for p in items {
            if !p.sent {
                c.missing.push(p.el);
                continue;
            }
            let archive = room_of(&p.el);
            if !c.queries.iter().any(|q| q.archive == archive) {
                let id = format!("{QUERY_PREFIX}{}", c.queries.len() + 1);
                c.queries.push(Query { id, archive, done: false, blind: false });
            }
            c.items.push(p);
        }
        Some(c)
    }

    /// As consultas, uma por arquivo, da hora da primeira à da última mensagem
    /// (com folga para relógios diferentes).
    fn queries(&self) -> Vec<Element> {
        self.queries
            .iter()
            .map(|q| {
                let mine = self.items.iter().filter(|p| room_of(&p.el) == q.archive);
                let (mut start, mut end) = (Utc::now(), DateTime::<Utc>::MIN_UTC);
                for p in mine {
                    start = start.min(p.at);
                    end = end.max(p.at);
                }
                let start = start - chrono::Duration::minutes(5);
                let end = end + chrono::Duration::minutes(10);
                mam_query(&q.id, q.archive.as_deref(), start, end)
            })
            .collect()
    }

    /// Resposta da conferência: fica aqui, não vai para o Prose.
    fn take(&mut self, el: &Element) -> bool {
        if el.name() == "presence" {
            // Entramos na sala (status 110: somos nós).
            let me = el
                .get_child("x", "http://jabber.org/protocol/muc#user")
                .is_some_and(|x| x.children().any(|c| c.name() == "status" && c.attr("code") == Some("110")));
            if me && el.attr("type").is_none() {
                if let Some(from) = el.attr("from") {
                    self.joined.insert(bare(from).to_string());
                }
            }
            return false;
        }
        if el.name() == "message" {
            let Some(result) = el.get_child("result", MAM) else { return false };
            if !result.attr("queryid").is_some_and(|q| q.starts_with(QUERY_PREFIX)) {
                return false;
            }
            let inner = result
                .get_child("forwarded", "urn:xmpp:forward:0")
                .and_then(|f| f.get_child("message", ns::JABBER_CLIENT));
            if let Some(m) = inner {
                self.found.extend(ids_of(m));
            }
            return true;
        }
        if el.name() == "iq" {
            let Some(q) = self.queries.iter_mut().find(|q| el.attr("id") == Some(q.id.as_str())) else { return false };
            q.done = true;
            q.blind = el.attr("type") != Some("result");
            if q.blind {
                crate::log(&format!(
                    "conferência no arquivo: {} sem resposta útil ({}); reenvio o que é dele",
                    q.archive.as_deref().unwrap_or("nosso arquivo"),
                    String::from(el).chars().take(200).collect::<String>()
                ));
            }
            return true;
        }
        false
    }

    /// O que já pode ir de novo. As que o arquivo mostrou que chegaram saem da lista.
    fn poll(&mut self, outbox: &Outbox) -> Vec<Element> {
        if !self.decided && (self.queries.iter().all(|q| q.done) || self.started.elapsed() >= CHECK_WAIT) {
            self.decided = true;
            for p in std::mem::take(&mut self.items) {
                let archive = room_of(&p.el);
                let q = self.queries.iter().find(|q| q.archive == archive);
                let checked = q.is_some_and(|q| q.done && !q.blind);
                if checked && ids_of(&p.el).iter().any(|id| self.found.contains(id)) {
                    self.arrived += 1;
                    outbox.confirm(std::slice::from_ref(&p.el));
                } else {
                    self.missing.push(p.el);
                }
            }
        }
        let late = self.started.elapsed() >= ROOM_WAIT;
        let (out, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.missing)
            .into_iter()
            .partition(|el| room_of(el).is_none_or(|r| late || self.joined.contains(&r)));
        self.missing = wait;
        self.resent += out.len();
        if self.done() {
            crate::log(&format!(
                "conferência no arquivo: {} mensagem(ns) já tinha(m) chegado, {} reenviada(s)",
                self.arrived, self.resent
            ));
        }
        out
    }

    fn done(&self) -> bool {
        self.decided && self.missing.is_empty()
    }
}

fn mam_query(id: &str, to: Option<&str>, start: DateTime<Utc>, end: DateTime<Utc>) -> Element {
    const DATA: &str = "jabber:x:data";
    const RSM: &str = "http://jabber.org/protocol/rsm";
    let field = |var: &str, value: String, hidden: bool| {
        let mut f = Element::builder("field", DATA).attr("var", var);
        if hidden {
            f = f.attr("type", "hidden");
        }
        f.append(Element::builder("value", DATA).append(value).build()).build()
    };
    let stamp = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
    let form = Element::builder("x", DATA)
        .attr("type", "submit")
        .append(field("FORM_TYPE", MAM.to_string(), true))
        .append(field("start", stamp(start), false))
        .append(field("end", stamp(end), false))
        .build();
    let set = Element::builder("set", RSM).append(Element::builder("max", RSM).append("100".to_string()).build()).build();
    let query = Element::builder("query", MAM).attr("queryid", id).append(form).append(set).build();
    let mut iq = Element::builder("iq", ns::JABBER_CLIENT).attr("type", "set").attr("id", id);
    if let Some(to) = to {
        iq = iq.attr("to", to);
    }
    iq.append(query).build()
}

struct Connection {
    sender: Arc<UnboundedSender<Packet>>,
    outbox: Arc<Outbox>,
    /// Só na conexão "dona" (a que o Prose guarda); as cópias passadas aos
    /// avisos não têm.
    owner: Option<Owner>,
}

/// O que só a conexão dona tem: as tarefas e quem avisar quando ela acaba.
struct Owner {
    ctx: Ctx,
    /// A sessão pediu o fim (não é queda).
    leaving: Leaving,
    task: JoinHandle<()>,
    ping: JoinHandle<()>,
    timeout: JoinHandle<()>,
}

impl Connection {
    fn new(mut ctx: Ctx, stream: Stream, sm: Option<Sm>, early: Vec<Element>, pending: Vec<Pending>, leaving: Leaving) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        ctx.sender = Arc::new(tx);
        let task = task::spawn(run(ctx.clone(), stream, sm, early, pending, rx));

        // Os dois relógios que o Prose usa (ping a cada 60 s, prazos a cada 2 s),
        // parados enquanto não há socket: senão o ping "sem resposta" derrubaria
        // a sessão que está sendo retomada.
        let timer = |every: Duration, event: fn() -> ConnectionEvent| {
            let ctx = ctx.clone();
            task::spawn(async move {
                let mut interval = time::interval(every);
                loop {
                    interval.tick().await;
                    if !ctx.timers_running() {
                        continue;
                    }
                    let conn = Connection::with_sender(ctx.sender.clone(), ctx.outbox.clone());
                    let fut = (ctx.event_handler)(Box::new(conn), event());
                    task::spawn(async move { fut.await });
                }
            })
        };
        let ping = timer(Duration::from_secs(60), || ConnectionEvent::PingTimer);
        let timeout = timer(Duration::from_secs(2), || ConnectionEvent::TimeoutTimer);

        Connection { sender: ctx.sender.clone(), outbox: ctx.outbox.clone(), owner: Some(Owner { ctx, leaving, task, ping, timeout }) }
    }

    fn with_sender(sender: Arc<UnboundedSender<Packet>>, outbox: Arc<Outbox>) -> Self {
        Connection { sender, outbox, owner: None }
    }
}

impl Drop for Connection {
    /// A conexão dona saiu das mãos do Prose: as tarefas dela param (antes
    /// ficavam vivas e cada reconexão somava mais um relógio de ping).
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() {
            owner.ping.abort();
            owner.timeout.abort();
            owner.ctx.link.live.store(false, Ordering::SeqCst);
            // A tarefa ainda manda o fim do fluxo; numa conexão morta ela
            // poderia esperar para sempre.
            let task = owner.task;
            match tokio::runtime::Handle::try_current() {
                Ok(rt) => {
                    rt.spawn(async move {
                        time::sleep(Duration::from_secs(5)).await;
                        task.abort();
                    });
                }
                Err(_) => task.abort(),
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
        // Entra na lista só se foi para a conexão (numa já encerrada o Prose recebe o erro).
        let copy = worth(&stanza).then(|| stanza.clone());
        self.sender.send(Packet::Stanza(stanza))?;
        if let Some(copy) = copy {
            self.outbox.add(&copy);
        }
        Ok(())
    }

    fn disconnect(&self) {
        let _ = self.sender.send(Packet::StreamEnd);
        // O Prose fecha sozinho quando o ping fica sem resposta (rede caiu sem
        // o Windows avisar), mas não manda o aviso de desconexão: o app ficava
        // "online" sem conexão e nunca entrava de novo. Avisamos aqui.
        let Some(owner) = &self.owner else { return };
        if owner.ctx.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        owner.ctx.link.live.store(false, Ordering::SeqCst);
        // Fim pedido pelo próprio app: não é queda, ninguém precisa entrar de novo.
        if owner.leaving.load(Ordering::SeqCst) {
            crate::log("conexão principal encerrada pelo app");
            return;
        }
        crate::log("conexão principal fechada pelo Prose (ping sem resposta); avisando para entrar de novo");
        let fut = (owner.ctx.event_handler)(
            Box::new(Connection::with_sender(self.sender.clone(), self.outbox.clone())),
            ConnectionEvent::Disconnected {
                error: Some(ConnectionError::Generic { msg: "o servidor parou de responder (ping sem resposta)".into() }),
            },
        );
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(fut);
        }
    }
}

#[cfg(test)]
mod sm_tests {
    use super::*;

    #[test]
    fn confirmacao_tira_da_fila() {
        let mut sm = Sm { id: Some("x".into()), max: 60, inbound: 0, outbound: 0, unacked: VecDeque::new(), asked: None };
        for n in 1..=5u32 {
            sm.unacked.push_back((n, Element::builder("iq", ns::JABBER_CLIENT).build(), Utc::now()));
        }
        sm.acked(3);
        assert_eq!(sm.unacked.iter().map(|(n, _, _)| *n).collect::<Vec<_>>(), vec![4, 5]);
        sm.acked(2);
        assert_eq!(sm.unacked.len(), 2);
        // Contagem que deu a volta em 2^32.
        sm.unacked.clear();
        sm.unacked.push_back((u32::MAX, Element::builder("iq", ns::JABBER_CLIENT).build(), Utc::now()));
        sm.unacked.push_back((0, Element::builder("iq", ns::JABBER_CLIENT).build(), Utc::now()));
        sm.acked(u32::MAX);
        assert_eq!(sm.unacked.iter().map(|(n, _, _)| *n).collect::<Vec<_>>(), vec![0]);
    }

    fn msg(id: &str, to: &str, kind: &str) -> Element {
        Element::builder("message", ns::JABBER_CLIENT)
            .attr("id", id)
            .attr("to", to)
            .attr("type", kind)
            .append(Element::builder("body", ns::JABBER_CLIENT).append("oi".to_string()).build())
            .build()
    }

    fn archived(qid: &str, inner: Element) -> Element {
        let fwd = Element::builder("forwarded", "urn:xmpp:forward:0").append(inner).build();
        let result = Element::builder("result", MAM).attr("queryid", qid).attr("id", "x").append(fwd).build();
        Element::builder("message", ns::JABBER_CLIENT).append(result).build()
    }

    #[test]
    fn conferencia_reenvia_so_o_que_falta() {
        let at = Utc::now();
        let items = vec![
            Pending { el: msg("a", "ana@exemplo.org", "chat"), at, sent: true },
            Pending { el: msg("b", "ana@exemplo.org", "chat"), at, sent: true },
            Pending { el: msg("c", "sala@conf.exemplo.org", "groupchat"), at, sent: true },
            Pending { el: msg("d", "bia@exemplo.org", "chat"), at, sent: false },
        ];
        let path = std::env::temp_dir().join(format!("redstone-pendentes-a-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let outbox = Outbox::open(path.clone());
        for p in &items {
            outbox.add(&p.el);
        }
        let mut c = Check::start(items).unwrap();
        let qs = c.queries();
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[1].attr("to"), Some("sala@conf.exemplo.org"));
        // Só "a" está no nosso arquivo; o da sala responde vazio.
        assert!(c.take(&archived("rs-confere-1", msg("a", "ana@exemplo.org", "chat"))));
        let fin = |id: &str| Element::builder("iq", ns::JABBER_CLIENT).attr("type", "result").attr("id", id).build();
        assert!(c.take(&fin("rs-confere-1")));
        assert!(c.take(&fin("rs-confere-2")));
        // A da sala espera a entrada na sala.
        let mut out: Vec<_> = c.poll(&outbox).iter().map(|e| e.attr("id").unwrap().to_string()).collect();
        out.sort();
        assert_eq!(out, vec!["b", "d"]);
        // "a" chegou: saiu da lista guardada.
        assert_eq!(outbox.snapshot().iter().map(|p| p.el.attr("id").unwrap().to_string()).collect::<Vec<_>>(), vec!["b", "c", "d"]);
        assert!(!c.done());
        let joined = Element::builder("presence", ns::JABBER_CLIENT)
            .attr("from", "sala@conf.exemplo.org/eu")
            .append(
                Element::builder("x", "http://jabber.org/protocol/muc#user")
                    .append(Element::builder("status", "http://jabber.org/protocol/muc#user").attr("code", "110").build())
                    .build(),
            )
            .build();
        assert!(!c.take(&joined));
        let out: Vec<_> = c.poll(&outbox).iter().map(|e| e.attr("id").unwrap().to_string()).collect();
        assert_eq!(out, vec!["c"]);
        assert!(c.done());
        assert_eq!((c.arrived, c.resent), (1, 3));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn lista_sobrevive_ao_app_fechado() {
        let path = std::env::temp_dir().join(format!("redstone-pendentes-b-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let outbox = Outbox::open(path.clone());
        outbox.add(&msg("a", "ana@exemplo.org", "chat"));
        outbox.add(&msg("b", "sala@conf.exemplo.org", "groupchat"));
        outbox.sent(&msg("a", "ana@exemplo.org", "chat"), true);
        // Digitando não entra.
        outbox.add(&Element::builder("message", ns::JABBER_CLIENT).attr("id", "t").build());

        // App fechado e aberto de novo: a lista vem do arquivo.
        let again = Outbox::open(path.clone());
        let items = again.snapshot();
        assert_eq!(items.iter().map(|p| (p.el.attr("id").unwrap(), p.sent)).collect::<Vec<_>>(), vec![("a", true), ("b", false)]);
        assert_eq!(items[1].el.attr("type"), Some("groupchat"));

        // Confirmadas: o arquivo some.
        again.confirm(&[msg("a", "x", "chat"), msg("b", "x", "chat")]);
        assert!(!path.exists());
        assert_eq!(Outbox::open(path.clone()).len(), 0);
    }

    #[test]
    fn sem_confirmacao_do_servidor_sai_da_lista_ao_enviar() {
        let path = std::env::temp_dir().join(format!("redstone-pendentes-c-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let outbox = Outbox::open(path.clone());
        outbox.add(&msg("a", "ana@exemplo.org", "chat"));
        outbox.sent(&msg("a", "ana@exemplo.org", "chat"), false);
        assert_eq!(outbox.len(), 0);
        assert!(!path.exists());
    }

    #[test]
    fn recibo_e_digitando_nao_sao_conferidos() {
        let typing = Element::builder("message", ns::JABBER_CLIENT)
            .append(Element::builder("composing", "http://jabber.org/protocol/chatstates").build())
            .build();
        assert!(!worth(&typing));
        assert!(worth(&msg("a", "ana@exemplo.org", "chat")));
    }
}
