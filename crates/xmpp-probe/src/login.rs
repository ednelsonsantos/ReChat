// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Login completo: STARTTLS, SASL, reinício do stream, bind, ping e (opcional) uma mensagem.
//!
//! Sequência (RFC 6120, seções 5 a 7):
//!   1. abre o stream e lê as features;
//!   2. com TLS ligado: pede STARTTLS, faz o handshake e reabre o stream;
//!   3. autentica com SCRAM-SHA-1 (padrão) ou PLAIN;
//!   4. reabre o stream e lê as novas features (precisa ter <bind/>);
//!   5. faz o bind do recurso e recebe o JID completo;
//!   6. manda um ping XEP-0199 ao servidor e mede o tempo de ida e volta;
//!   7. opcionalmente envia uma mensagem de chat;
//!   8. fecha o stream.

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::crypto::{base64_decode, base64_encode};
use crate::sasl::{plain_payload, Mechanism, Scram, ScramHash};
use crate::{
    attr, connect, escape_attr, escape_text, features_complete, fill_from_features, find_tag,
    read_until, stream_error_condition, stream_header, ProbeConfig, ProbeError, ProbeReport,
    Transport,
};

/// Configuração de um login.
#[derive(Debug, Clone)]
pub struct LoginConfig {
    /// Host, porta, domínio e timeout (o campo `request_starttls` é ignorado).
    pub server: ProbeConfig,
    /// Parte local do JID (ex.: "teste1" em teste1@lumia.test).
    pub username: String,
    pub password: String,
    /// `None`: usa SCRAM-SHA-1 se oferecido, senão PLAIN.
    pub mechanism: Option<Mechanism>,
    /// Recurso pedido no bind (o servidor pode trocar).
    pub resource: String,
    /// Mensagem opcional: (JID de destino, texto).
    pub send_message: Option<(String, String)>,
    /// Faz STARTTLS antes do login. Padrão: ligado quando compilado com a feature "tls".
    /// Ligado e o servidor não oferece STARTTLS: erro (não cai para texto puro sozinho).
    pub use_tls: bool,
    /// PEM com a(s) CA(s) confiáveis. `None`: raízes públicas (webpki-roots).
    pub ca_file: Option<PathBuf>,
    /// CA em memória (tem prioridade sobre `ca_file`). Usado pelo app do Lumia,
    /// que embute o certificado público da CA de teste.
    pub ca_pem: Option<Vec<u8>>,
    /// Depois do login: manda presença e fica ouvindo por este tempo
    /// (mensagens, presenças, pings do servidor). `None`: não ouve.
    pub listen: Option<Duration>,
}

/// Mensagem recebida durante a escuta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingMessage {
    pub from: String,
    pub body: String,
}

/// O que aconteceu durante a escuta.
#[derive(Debug, Clone, Default)]
pub struct ListenReport {
    pub duration: Duration,
    pub messages: Vec<IncomingMessage>,
    /// (de quem, estado): "online", "ausente", "offline"...
    pub presences: Vec<(String, String)>,
    /// Pings do servidor respondidos (XEP-0199).
    pub pings_answered: u32,
    /// Pedidos que o cliente não entende, respondidos com erro (RFC 6120, 8.4).
    pub iq_errors_sent: u32,
    /// O servidor fechou o stream antes do fim.
    pub closed_by_server: bool,
}

impl LoginConfig {
    pub fn new(server: ProbeConfig, username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            server,
            username: username.into(),
            password: password.into(),
            mechanism: None,
            resource: "xmpp-probe".into(),
            send_message: None,
            use_tls: cfg!(feature = "tls"),
            ca_file: None,
            ca_pem: None,
            listen: None,
        }
    }
}

/// Resumo do TLS negociado.
#[derive(Debug, Clone)]
pub struct TlsSummary {
    pub version: String,
    pub cipher_suite: String,
    pub trust: String,
    pub handshake_time: Duration,
}

/// Resultado de um login bem-sucedido.
#[derive(Debug, Clone)]
pub struct LoginReport {
    /// O que o servidor anunciou antes do login (depois do TLS, se houve).
    pub features: ProbeReport,
    /// `Some` quando a sessão foi cifrada com STARTTLS.
    pub tls: Option<TlsSummary>,
    pub mechanism: Mechanism,
    /// SCRAM: o servidor provou que conhece a senha (assinatura "v=" conferida).
    pub server_verified: bool,
    /// JID completo devolvido pelo bind (usuario@dominio/recurso).
    pub jid: String,
    /// O servidor ofereceu Stream Management (XEP-0198) depois do login.
    pub stream_management: bool,
    /// Tempo de ida e volta do ping, se o servidor respondeu.
    pub ping_rtt: Option<Duration>,
    /// Destino da mensagem enviada, se houver.
    pub message_sent_to: Option<String>,
    /// Resultado da escuta, se `LoginConfig::listen` foi pedido.
    pub listened: Option<ListenReport>,
    pub t_connect: Duration,
    pub t_auth: Duration,
    pub t_bind: Duration,
    /// Tudo que o servidor enviou (não inclui o que o cliente mandou, nem a senha).
    pub raw: String,
}

/// Resultado de [`check_tls`].
#[derive(Debug, Clone)]
pub struct TlsCheckReport {
    /// Features anunciadas dentro do TLS (mecanismos SASL etc.).
    pub features: ProbeReport,
    pub tls: TlsSummary,
    pub t_connect: Duration,
    /// Da abertura do TCP até as features dentro do TLS.
    pub t_total: Duration,
}

/// Conecta, faz STARTTLS e o handshake, lê as features dentro do TLS e fecha.
/// Não autentica (não precisa de senha). Usuário e senha do `cfg` são ignorados.
pub fn check_tls(cfg: &LoginConfig) -> Result<TlsCheckReport, ProbeError> {
    let t0 = Instant::now();
    let (tcp, peer) = connect(&cfg.server)?;
    let t_connect = t0.elapsed();
    let mut stream = Transport::Plain(tcp);
    let mut buf = String::new();

    send(&mut stream, &stream_header(&cfg.server.domain))?;
    read_until(&mut stream, &mut buf, features_complete)?;
    check_stream_error(&buf, 0)?;
    let mut before = ProbeReport::default();
    fill_from_features(&buf, &mut before);

    let (mut secured, tls, mut features) = start_tls(stream, &mut buf, cfg, &before)?;
    let t_total = t0.elapsed();
    features.peer = peer;
    features.raw = buf.clone();
    close_stream(&mut secured, &mut buf);
    Ok(TlsCheckReport {
        features,
        tls,
        t_connect,
        t_total,
    })
}

impl fmt::Display for ListenReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Escuta:              {:.0} s{}",
            self.duration.as_secs_f64(),
            if self.closed_by_server { " (o servidor fechou o stream)" } else { "" }
        )?;
        if self.presences.is_empty() {
            writeln!(f, "  Presencas:         nenhuma")?;
        }
        for (from, state) in &self.presences {
            writeln!(f, "  Presenca:          {from}: {state}")?;
        }
        if self.messages.is_empty() {
            writeln!(f, "  Mensagens:         nenhuma")?;
        }
        for m in &self.messages {
            writeln!(f, "  Mensagem de {}: {}", m.from, m.body)?;
        }
        if self.pings_answered > 0 || self.iq_errors_sent > 0 {
            writeln!(
                f,
                "  Pedidos do servidor: {} ping(s) respondido(s), {} recusado(s) com erro",
                self.pings_answered, self.iq_errors_sent
            )?;
        }
        Ok(())
    }
}

impl fmt::Display for TlsCheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Servidor: {}", self.features.peer)?;
        writeln!(
            f,
            "Dominio: {}",
            self.features.stream_from.as_deref().unwrap_or("?")
        )?;
        writeln!(f, "TLS: {}", self.tls.version)?;
        writeln!(f, "Cifra: {}", self.tls.cipher_suite)?;
        writeln!(f, "Certificado: confere ({})", self.tls.trust)?;
        writeln!(f, "SASL: {}", self.features.sasl_mechanisms.join(", "))?;
        writeln!(f, "Conexao TCP: {}", ms(self.t_connect))?;
        writeln!(f, "Handshake TLS: {}", ms(self.tls.handshake_time))?;
        writeln!(f, "Total: {}", ms(self.t_total))
    }
}

/// Faz o login completo. Veja a documentação do módulo.
pub fn login(cfg: &LoginConfig) -> Result<LoginReport, ProbeError> {
    let Established { mut stream, mut buf, stanzas_from, mut report } = establish(cfg)?;

    // 7. Mensagem opcional.
    if let Some((to, text)) = &cfg.send_message {
        send(&mut stream, &message_stanza("msg1", to, text))?;
        report.message_sent_to = Some(to.clone());
    }

    // 8. Escuta opcional: presença, mensagens e pedidos do servidor.
    if let Some(duration) = cfg.listen {
        report.listened = Some(listen(&mut stream, &mut buf, stanzas_from, duration, &report.jid)?);
    }

    // 9. Fecha o stream e espera o servidor fechar o dele (curto; erro é ignorado).
    if !report.listened.as_ref().is_some_and(|l| l.closed_by_server) {
        close_stream(&mut stream, &mut buf);
    }
    report.raw = buf;
    Ok(report)
}

/// `<message type='chat'>` com o texto escapado.
pub(crate) fn message_stanza(id: &str, to: &str, text: &str) -> String {
    format!(
        "<message type='chat' id='{}' to='{}'><body>{}</body></message>",
        escape_attr(id),
        escape_attr(to),
        escape_text(text)
    )
}

/// Conexão pronta para trocar stanzas (depois do bind e do ping).
pub(crate) struct Established {
    pub(crate) stream: Transport,
    /// Tudo que o servidor mandou até aqui.
    pub(crate) buf: String,
    /// Posição em `buf` a partir da qual só há stanzas (depois das features pós-login).
    pub(crate) stanzas_from: usize,
    /// Relatório parcial (sem mensagem, escuta nem `raw`).
    pub(crate) report: LoginReport,
}

/// Etapas 1 a 6: conecta, STARTTLS, SASL, reinício do stream, bind e ping.
pub(crate) fn establish(cfg: &LoginConfig) -> Result<Established, ProbeError> {
    let t0 = Instant::now();
    let (tcp, peer) = connect(&cfg.server)?;
    let t_connect = t0.elapsed();
    let mut stream = Transport::Plain(tcp);
    let domain = &cfg.server.domain;
    let mut buf = String::new();

    // 1. Stream inicial e features.
    send(&mut stream, &stream_header(domain))?;
    read_until(&mut stream, &mut buf, features_complete)?;
    check_stream_error(&buf, 0)?;
    let mut features = ProbeReport {
        peer,
        ..Default::default()
    };
    fill_from_features(&buf, &mut features);

    // 2. STARTTLS.
    let mut tls = None;
    if cfg.use_tls {
        let (secured, summary, after) = start_tls(stream, &mut buf, cfg, &features)?;
        stream = secured;
        tls = Some(summary);
        // Depois do TLS valem as features novas (mecanismos SASL podem mudar).
        let peer = features.peer.clone();
        features = after;
        features.peer = peer;
    } else if features.starttls_required {
        return Err(ProbeError::TlsRequired);
    }
    let mechanism = choose_mechanism(cfg.mechanism, &features.sasl_mechanisms)?;

    // 3. SASL.
    let t1 = Instant::now();
    let server_verified = match mechanism {
        Mechanism::Plain => {
            send(
                &mut stream,
                &format!(
                    "<auth xmlns='urn:ietf:params:xml:ns:xmpp-sasl' mechanism='PLAIN'>{}</auth>",
                    plain_payload(&cfg.username, &cfg.password)
                ),
            )?;
            match read_sasl_reply(&mut stream, &mut buf)? {
                SaslReply::Success(_) => false,
                SaslReply::Challenge(_) => {
                    return Err(protocol("o servidor mandou challenge no PLAIN", &buf))
                }
            }
        }
        Mechanism::ScramSha1 | Mechanism::ScramSha256 => {
            let hash = if mechanism == Mechanism::ScramSha256 { ScramHash::Sha256 } else { ScramHash::Sha1 };
            let mut scram = Scram::new(hash, &cfg.username, &cfg.password);
            send(
                &mut stream,
                &format!(
                    "<auth xmlns='urn:ietf:params:xml:ns:xmpp-sasl' mechanism='{}'>{}</auth>",
                    mechanism.name(),
                    base64_encode(scram.client_first().as_bytes())
                ),
            )?;
            let server_first = match read_sasl_reply(&mut stream, &mut buf)? {
                SaslReply::Challenge(c) => decode_utf8(&c, &buf)?,
                SaslReply::Success(_) => {
                    return Err(protocol("o servidor aceitou sem o desafio SCRAM", &buf))
                }
            };
            let client_final = scram
                .client_final(&server_first)
                .map_err(|e| protocol(&e, &buf))?;
            send(
                &mut stream,
                &format!(
                    "<response xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>{}</response>",
                    base64_encode(client_final.as_bytes())
                ),
            )?;
            // O "v=" pode vir dentro do <success> ou num último <challenge>.
            let server_final = match read_sasl_reply(&mut stream, &mut buf)? {
                SaslReply::Success(s) => s,
                SaslReply::Challenge(c) => {
                    send(&mut stream, "<response xmlns='urn:ietf:params:xml:ns:xmpp-sasl'/>")?;
                    match read_sasl_reply(&mut stream, &mut buf)? {
                        SaslReply::Success(_) => c,
                        SaslReply::Challenge(_) => {
                            return Err(protocol("challenge SCRAM a mais", &buf))
                        }
                    }
                }
            };
            let server_final = decode_utf8(&server_final, &buf)?;
            scram
                .verify_server_final(&server_final)
                .map_err(|e| protocol(&e, &buf))?;
            true
        }
    };
    let t_auth = t1.elapsed();

    // 4. Reinício do stream depois do SASL (RFC 6120, 6.4.6).
    let t2 = Instant::now();
    let start = buf.len();
    send(&mut stream, &stream_header(domain))?;
    read_until(&mut stream, &mut buf, |s| features_complete(&s[start..]))?;
    check_stream_error(&buf, start)?;
    let post_features = buf[start..].to_string();
    if !post_features.contains("urn:ietf:params:xml:ns:xmpp-bind") {
        return Err(protocol("o servidor não ofereceu <bind/> depois do login", &buf));
    }
    let stream_management = post_features.contains("urn:xmpp:sm:3");
    // Daqui em diante tudo que chega são stanzas (a escuta começa a contar daqui).
    let stanzas_from = buf.len();

    // 5. Bind do recurso.
    send(
        &mut stream,
        &format!(
            "<iq type='set' id='bind1'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'>\
             <resource>{}</resource></bind></iq>",
            escape_text(&cfg.resource)
        ),
    )?;
    let reply = read_iq_reply(&mut stream, &mut buf, "bind1")?;
    if iq_type(&reply).as_deref() != Some("result") {
        return Err(protocol("o bind do recurso falhou", &buf));
    }
    let jid = element_text(&reply, "jid")
        .ok_or_else(|| protocol("resposta do bind sem <jid>", &buf))?;
    let t_bind = t2.elapsed();

    // 6. Ping ao servidor (XEP-0199). Erro aqui não derruba o login.
    let t3 = Instant::now();
    send(
        &mut stream,
        &format!(
            "<iq type='get' id='ping1' to='{}'><ping xmlns='urn:xmpp:ping'/></iq>",
            escape_attr(domain)
        ),
    )?;
    let ping_rtt = match read_iq_reply(&mut stream, &mut buf, "ping1") {
        Ok(r) if iq_type(&r).as_deref() == Some("result") => Some(t3.elapsed()),
        Ok(_) => None,
        Err(e @ ProbeError::Io(_)) | Err(e @ ProbeError::ClosedEarly { .. }) => return Err(e),
        Err(_) => None,
    };

    Ok(Established {
        stream,
        buf,
        stanzas_from,
        report: LoginReport {
            features,
            tls,
            mechanism,
            server_verified,
            jid,
            stream_management,
            ping_rtt,
            message_sent_to: None,
            listened: None,
            t_connect,
            t_auth,
            t_bind,
            raw: String::new(),
        },
    })
}

/// Manda presença e processa o que chegar até `duration` acabar.
///
/// `seen_from`: posição em `buf` a partir da qual tudo são stanzas (depois das
/// features pós-login). O que já chegou ali (resposta do bind, do ping...) passa
/// pelo mesmo tratamento; respostas `result` são simplesmente ignoradas.
fn listen(
    stream: &mut Transport,
    buf: &mut String,
    seen_from: usize,
    duration: Duration,
    own_jid: &str,
) -> Result<ListenReport, ProbeError> {
    use crate::stanza::{Item, Splitter};

    let mut report = ListenReport::default();
    let mut splitter = Splitter::new();
    splitter.push(&buf[seen_from..]);

    // Presença inicial: avisa os contatos que estamos online e pede a deles.
    send(stream, "<presence/>")?;

    // Leitura em fatias curtas para conseguir parar no prazo.
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(ProbeError::Io)?;
    let start = Instant::now();
    let mut chunk = [0u8; 4096];
    let mut pending_utf8: Vec<u8> = Vec::new();

    'outer: while start.elapsed() < duration {
        while let Some(item) = splitter.next_item() {
            match item {
                Item::StreamEnd => {
                    report.closed_by_server = true;
                    break 'outer;
                }
                Item::Element(el) => match process_stanza(stream, &el, own_jid)? {
                    Some(Incoming::Message(m)) => report.messages.push(m),
                    Some(Incoming::Presence { from, state }) => report.presences.push((from, state)),
                    Some(Incoming::SubscriptionRequest { from }) => {
                        report.presences.push((from, "pediu para ver sua presenca".into()))
                    }
                    Some(Incoming::PingAnswered) => report.pings_answered += 1,
                    Some(Incoming::IqRefused) => report.iq_errors_sent += 1,
                    None => {}
                },
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                report.closed_by_server = true;
                break;
            }
            Ok(n) => {
                pending_utf8.extend_from_slice(&chunk[..n]);
                let valid = match std::str::from_utf8(&pending_utf8) {
                    Ok(s) => s.len(),
                    Err(e) => e.valid_up_to(),
                };
                let text = std::str::from_utf8(&pending_utf8[..valid]).unwrap_or_default().to_string();
                pending_utf8.drain(..valid);
                buf.push_str(&text);
                splitter.push(&text);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(ProbeError::Io(e)),
        }
    }
    report.duration = start.elapsed();

    if !report.closed_by_server {
        // Sai de forma educada: os contatos veem "offline" na hora.
        let _ = send(stream, "<presence type='unavailable'/>");
    }
    Ok(report)
}

/// O que uma stanza recebida significa para quem está usando a conexão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Incoming {
    Message(IncomingMessage),
    Presence { from: String, state: String },
    /// Alguém pediu para ver a nossa presença (presence type='subscribe').
    SubscriptionRequest { from: String },
    /// Ping do servidor, já respondido.
    PingAnswered,
    /// Pedido que não entendemos, já recusado com erro.
    IqRefused,
}

/// Trata uma stanza recebida: responde o que o protocolo exige (pings, pedidos
/// desconhecidos) e devolve o que interessa a quem usa a conexão.
pub(crate) fn process_stanza(
    stream: &mut Transport,
    el: &str,
    own_jid: &str,
) -> Result<Option<Incoming>, ProbeError> {
    let name: String = el[1..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-')
        .collect();
    let tag = find_tag(el, &name).unwrap_or(el);
    let from = attr(tag, "from").unwrap_or_default();

    match name.as_str() {
        "message" => {
            if let Some(body) = element_text(el, "body").filter(|b| !b.is_empty()) {
                return Ok(Some(Incoming::Message(IncomingMessage { from, body })));
            }
        }
        // O servidor devolve a nossa própria presença (RFC 6121, 4.2.2); não é novidade.
        "presence" if from == own_jid => {}
        "presence" if attr(tag, "type").as_deref() == Some("subscribe") => {
            return Ok(Some(Incoming::SubscriptionRequest { from }));
        }
        "presence" => {
            let state = match attr(tag, "type").as_deref() {
                None => match element_text(el, "show").as_deref() {
                    Some("away") => "ausente",
                    Some("xa") => "ausente ha muito tempo",
                    Some("dnd") => "nao perturbe",
                    Some("chat") => "disponivel para conversar",
                    _ => "online",
                },
                Some("unavailable") => "offline",
                Some("subscribe") => "pediu para ver sua presenca",
                Some("subscribed") => "aceitou o pedido",
                Some("error") => "erro de presenca",
                Some(_) => "outro",
            };
            return Ok(Some(Incoming::Presence { from, state: state.to_string() }));
        }
        "iq" => {
            let id = attr(tag, "id").unwrap_or_default();
            let to_attr = if from.is_empty() {
                String::new()
            } else {
                format!(" to='{}'", escape_attr(&from))
            };
            match attr(tag, "type").as_deref() {
                Some("get") if el.contains("urn:xmpp:ping") => {
                    send(stream, &format!("<iq type='result' id='{}'{to_attr}/>", escape_attr(&id)))?;
                    return Ok(Some(Incoming::PingAnswered));
                }
                // RFC 6120, 8.4: todo get/set precisa de resposta, mesmo que seja erro.
                Some("get" | "set") => {
                    send(
                        stream,
                        &format!(
                            "<iq type='error' id='{}'{to_attr}><error type='cancel'>\
                             <service-unavailable xmlns='urn:ietf:params:xml:ns:xmpp-stanzas'/>\
                             </error></iq>",
                            escape_attr(&id)
                        ),
                    )?;
                    return Ok(Some(Incoming::IqRefused));
                }
                _ => {} // result/error: respostas a pedidos nossos
            }
        }
        "stream:error" => {
            let condition = stream_error_condition(el).unwrap_or_else(|| "desconhecida".into());
            return Err(ProbeError::StreamError { condition, raw: el.to_string() });
        }
        _ => {} // ex.: <r>/<a> do Stream Management, que não habilitamos
    }
    Ok(None)
}

/// Pede STARTTLS, faz o handshake e reabre o stream. Devolve o transporte cifrado,
/// o resumo do TLS e as features anunciadas depois do TLS.
#[cfg(feature = "tls")]
fn start_tls(
    stream: Transport,
    buf: &mut String,
    cfg: &LoginConfig,
    features: &ProbeReport,
) -> Result<(Transport, TlsSummary, ProbeReport), ProbeError> {
    use crate::tls;

    if !features.starttls_offered {
        return Err(ProbeError::Tls(
            "o servidor não oferece STARTTLS (use --no-tls para testar sem cifrar)".into(),
        ));
    }
    let Transport::Plain(mut tcp) = stream else {
        return Err(protocol("STARTTLS pedido duas vezes", buf));
    };

    // A configuração é montada antes de pedir STARTTLS: erro no --ca não deixa o
    // servidor esperando um handshake que não vai acontecer.
    let (config, trust) =
        tls::client_config(cfg.ca_file.as_deref(), cfg.ca_pem.as_deref()).map_err(ProbeError::Tls)?;

    tcp.write_all(b"<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>")
        .map_err(ProbeError::Io)?;
    let start = buf.len();
    read_until(&mut tcp, buf, |s| {
        let t = &s[start..];
        element_complete(t, "proceed") || element_complete(t, "failure")
    })?;
    check_stream_error(buf, start)?;
    if !element_complete(&buf[start..], "proceed") {
        return Err(ProbeError::Tls("o servidor recusou o STARTTLS (<failure/>)".into()));
    }

    let (secured, info) =
        tls::handshake(tcp, &cfg.server.domain, config, trust).map_err(ProbeError::Tls)?;
    let mut stream = Transport::Tls(Box::new(secured));

    // Novo stream dentro do TLS (RFC 6120, 5.4.3.3).
    let start = buf.len();
    send(&mut stream, &stream_header(&cfg.server.domain))?;
    read_until(&mut stream, buf, |s| features_complete(&s[start..]))?;
    check_stream_error(buf, start)?;
    let mut after = ProbeReport::default();
    fill_from_features(&buf[start..], &mut after);

    let summary = TlsSummary {
        version: info.version,
        cipher_suite: info.cipher_suite,
        trust: info.trust,
        handshake_time: info.handshake_time,
    };
    Ok((stream, summary, after))
}

#[cfg(not(feature = "tls"))]
fn start_tls(
    _stream: Transport,
    _buf: &mut String,
    _cfg: &LoginConfig,
    _features: &ProbeReport,
) -> Result<(Transport, TlsSummary, ProbeReport), ProbeError> {
    Err(ProbeError::Tls(
        "TLS pedido, mas o xmpp-probe foi compilado sem a feature \"tls\"".into(),
    ))
}

fn choose_mechanism(
    wanted: Option<Mechanism>,
    offered: &[String],
) -> Result<Mechanism, ProbeError> {
    let has = |m: Mechanism| offered.iter().any(|o| o == m.name());
    let pick = match wanted {
        Some(m) if has(m) => Some(m),
        Some(_) => None,
        None => Mechanism::PREFERENCE.into_iter().find(|m| has(*m)),
    };
    pick.ok_or_else(|| ProbeError::NoUsableMechanism {
        offered: offered.to_vec(),
    })
}

pub(crate) fn send(stream: &mut Transport, data: &str) -> Result<(), ProbeError> {
    stream.write_all(data.as_bytes()).map_err(ProbeError::Io)?;
    // No TLS os dados podem ficar no buffer do rustls até um flush.
    stream.flush().map_err(ProbeError::Io)
}

fn check_stream_error(buf: &str, from: usize) -> Result<(), ProbeError> {
    match stream_error_condition(&buf[from..]) {
        Some(condition) => Err(ProbeError::StreamError {
            condition,
            raw: buf.to_string(),
        }),
        None => Ok(()),
    }
}

fn protocol(detail: &str, buf: &str) -> ProbeError {
    ProbeError::Protocol {
        detail: detail.to_string(),
        raw: buf.to_string(),
    }
}

fn decode_utf8(b64: &str, buf: &str) -> Result<String, ProbeError> {
    let bytes = base64_decode(b64).ok_or_else(|| protocol("base64 inválido na resposta SASL", buf))?;
    String::from_utf8(bytes).map_err(|_| protocol("resposta SASL não é UTF-8", buf))
}

enum SaslReply {
    Challenge(String),
    Success(String),
}

/// Lê até chegar um `<challenge>`, `<success>` ou `<failure>` completo.
fn read_sasl_reply(stream: &mut Transport, buf: &mut String) -> Result<SaslReply, ProbeError> {
    let start = buf.len();
    read_until(stream, buf, |s| {
        let t = &s[start..];
        ["challenge", "success", "failure"]
            .iter()
            .any(|tag| element_complete(t, tag))
    })?;
    check_stream_error(buf, start)?;
    let tail = &buf[start..];

    if element_complete(tail, "failure") {
        let inner = element_inner(tail, "failure").unwrap_or_default();
        let condition = first_child_name(&inner).unwrap_or_else(|| "desconhecida".into());
        let text = element_text(&inner, "text");
        return Err(ProbeError::AuthFailed {
            condition,
            text,
            raw: buf.clone(),
        });
    }
    if element_complete(tail, "challenge") {
        return Ok(SaslReply::Challenge(
            element_inner(tail, "challenge").unwrap_or_default(),
        ));
    }
    Ok(SaslReply::Success(
        element_inner(tail, "success").unwrap_or_default(),
    ))
}

/// Lê até chegar a resposta `<iq>` com o id pedido e devolve o XML dela.
fn read_iq_reply(stream: &mut Transport, buf: &mut String, id: &str) -> Result<String, ProbeError> {
    let start = buf.len();
    read_until(stream, buf, |s| iq_with_id(&s[start..], id).is_some())?;
    check_stream_error(buf, start)?;
    Ok(iq_with_id(&buf[start..], id).unwrap_or_default().to_string())
}

/// Encontra um `<iq ... id='X'>...</iq>` (ou `<iq .../>`) completo.
fn iq_with_id<'a>(s: &'a str, id: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = s[from..].find("<iq") {
        let begin = from + i;
        let rest = &s[begin..];
        let tag_end = rest.find('>')?;
        let tag = &rest[..=tag_end];
        if attr(tag, "id").as_deref() == Some(id) {
            if tag.ends_with("/>") {
                return Some(tag);
            }
            let close = rest.find("</iq>")?;
            return Some(&rest[..close + "</iq>".len()]);
        }
        from = begin + tag_end + 1;
    }
    None
}

fn iq_type(iq: &str) -> Option<String> {
    find_tag(iq, "iq").and_then(|t| attr(t, "type"))
}

/// `<tag .../>` ou `<tag ...>...</tag>` já chegou inteiro?
fn element_complete(s: &str, tag: &str) -> bool {
    let Some(i) = find_open(s, tag) else {
        return false;
    };
    let rest = &s[i..];
    match rest.find('>') {
        Some(end) if rest[..=end].ends_with("/>") => true,
        Some(_) => rest.contains(&format!("</{tag}>")),
        None => false,
    }
}

/// Conteúdo entre `<tag ...>` e `</tag>` (vazio se a tag for `<tag/>`).
fn element_inner(s: &str, tag: &str) -> Option<String> {
    let i = find_open(s, tag)?;
    let rest = &s[i..];
    let end = rest.find('>')?;
    if rest[..=end].ends_with("/>") {
        return Some(String::new());
    }
    let body = &rest[end + 1..];
    let close = body.find(&format!("</{tag}>"))?;
    Some(body[..close].to_string())
}

fn element_text(s: &str, tag: &str) -> Option<String> {
    element_inner(s, tag).map(|t| unescape_xml(t.trim()))
}

/// Desfaz as cinco entidades padrão do XML (`&amp;` por último).
fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Posição de `<tag` seguida de espaço, `>` ou `/` (para `<success` não casar `<successful`).
fn find_open(s: &str, tag: &str) -> Option<usize> {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(i) = s[from..].find(&open) {
        let pos = from + i;
        match s[pos + open.len()..].chars().next() {
            Some(' ' | '>' | '/' | '\t' | '\n' | '\r') => return Some(pos),
            None => return None,
            _ => from = pos + open.len(),
        }
    }
    None
}

/// Nome do primeiro elemento filho (ex.: "not-authorized" dentro de `<failure>`).
fn first_child_name(inner: &str) -> Option<String> {
    let i = inner.find('<')?;
    let name: String = inner[i + 1..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!name.is_empty()).then_some(name)
}

pub(crate) fn close_stream(stream: &mut Transport, buf: &mut String) {
    if send(stream, "</stream:stream>").is_err() {
        return;
    }
    let tcp = match stream {
        Transport::Plain(s) => &*s,
        #[cfg(feature = "tls")]
        Transport::Tls(s) => &s.sock,
    };
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
    let mut chunk = [0u8; 2048];
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !buf.ends_with("</stream:stream>") {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.push_str(&String::from_utf8_lossy(&chunk[..n])),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    #[cfg(feature = "tls")]
    if let Transport::Tls(s) = stream {
        crate::tls::close(s);
    }
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

impl fmt::Display for LoginReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Conectado em:        {}", self.features.peer)?;
        match &self.tls {
            Some(t) => {
                writeln!(f, "TLS:                 {} com {}", t.version, t.cipher_suite)?;
                writeln!(f, "Certificado:         confere ({})", t.trust)?;
                writeln!(f, "Handshake TLS:       {}", ms(t.handshake_time))?;
            }
            None => writeln!(f, "TLS:                 desligado (tudo trafega legivel na rede)")?,
        }
        writeln!(f, "Mecanismos SASL:     {}", self.features.sasl_mechanisms.join(", "))?;
        writeln!(f, "Login:               OK com {}", self.mechanism.name())?;
        if self.mechanism != Mechanism::Plain {
            writeln!(
                f,
                "Servidor verificado: {}",
                if self.server_verified {
                    "sim (assinatura SCRAM do servidor confere)"
                } else {
                    "nao"
                }
            )?;
        } else if self.tls.is_none() {
            writeln!(f, "Aviso:               PLAIN sem TLS manda a senha legivel na rede")?;
        }
        writeln!(f, "JID completo:        {}", self.jid)?;
        writeln!(
            f,
            "Stream Management:   {}",
            if self.stream_management { "oferecido (XEP-0198)" } else { "nao oferecido" }
        )?;
        match self.ping_rtt {
            Some(rtt) => writeln!(f, "Ping ao servidor:    {}", ms(rtt))?,
            None => writeln!(f, "Ping ao servidor:    sem resposta")?,
        }
        if let Some(to) = &self.message_sent_to {
            writeln!(f, "Mensagem enviada:    para {to}")?;
        }
        if let Some(l) = &self.listened {
            write!(f, "{l}")?;
        }
        writeln!(
            f,
            "Tempos:              conexao {}, login {}, bind {}",
            ms(self.t_connect),
            ms(self.t_auth),
            ms(self.t_bind)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_iq_by_id() {
        let s = "<iq type='result' id='other'/><iq id='bind1' type='result'>\
                 <bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'><jid>a@b/c</jid></bind></iq>";
        let iq = iq_with_id(s, "bind1").unwrap();
        assert_eq!(iq_type(iq).as_deref(), Some("result"));
        assert_eq!(element_text(iq, "jid").as_deref(), Some("a@b/c"));
        assert_eq!(iq_with_id("<iq id='ping1' type='result'/>", "ping1"), Some("<iq id='ping1' type='result'/>"));
        assert!(iq_with_id("<iq id='bind1' type='result'><bind>", "bind1").is_none());
    }

    #[test]
    fn parses_sasl_elements() {
        let f = "<failure xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><not-authorized/>\
                 <text xml:lang='en'>Invalid username or password</text></failure>";
        assert!(element_complete(f, "failure"));
        let inner = element_inner(f, "failure").unwrap();
        assert_eq!(first_child_name(&inner).as_deref(), Some("not-authorized"));
        assert_eq!(element_text(&inner, "text").as_deref(), Some("Invalid username or password"));

        assert!(element_complete("<success xmlns='urn:ietf:params:xml:ns:xmpp-sasl'/>", "success"));
        assert_eq!(element_inner("<success xmlns='x'>dj1h</success>", "success").as_deref(), Some("dj1h"));
        assert!(!element_complete("<challenge xmlns='x'>abc", "challenge"));
        assert_eq!(
            element_text("<text>doesn&apos;t &amp;lt; &lt;b&gt;</text>", "text").as_deref(),
            Some("doesn't &lt; <b>")
        );
    }

    #[test]
    fn mechanism_choice() {
        let both = vec!["PLAIN".to_string(), "SCRAM-SHA-1".to_string()];
        assert_eq!(choose_mechanism(None, &both).unwrap(), Mechanism::ScramSha1);
        // Como o isacloud.im: SHA-256 vence o PLAIN; com os dois SCRAM, o SHA-256 vence.
        let isacloud = ["SCRAM-SHA-256", "SCRAM-SHA-256-PLUS", "PLAIN", "OAUTHBEARER"].map(String::from);
        assert_eq!(choose_mechanism(None, &isacloud).unwrap(), Mechanism::ScramSha256);
        let all = ["PLAIN", "SCRAM-SHA-1", "SCRAM-SHA-256"].map(String::from);
        assert_eq!(choose_mechanism(None, &all).unwrap(), Mechanism::ScramSha256);
        assert_eq!(choose_mechanism(Some(Mechanism::Plain), &both).unwrap(), Mechanism::Plain);
        let only_oauth = vec!["OAUTHBEARER".to_string()];
        assert!(choose_mechanism(None, &only_oauth).is_err());
        assert!(choose_mechanism(Some(Mechanism::Plain), &["SCRAM-SHA-1".to_string()]).is_err());
    }
}
