// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Spike A do roadmap: prova minima de conexao XMPP usando so a std.
//!
//! O que este crate faz:
//! 1. Abre TCP com o servidor (host e porta configuraveis, sem DNS SRV).
//! 2. Envia a abertura do stream (RFC 6120, secao 4).
//! 3. Le a resposta ate receber `<stream:features>` e extrai o que o servidor oferece.
//! 4. Opcionalmente pede STARTTLS e confirma se o servidor respondeu `<proceed/>`.
//!
//! 5. Com usuario e senha ([`login`]): faz STARTTLS (rustls + rustls-rustcrypto,
//!    feature "tls"), autentica (SCRAM-SHA-1 ou PLAIN), faz o bind do recurso,
//!    mede um ping e opcionalmente envia uma mensagem.
//!
//! O parser aqui e propositalmente simples (busca de texto): serve para o teste,
//! nao para o cliente final, que vai usar `xmpp-parsers`/`minidom` ou o Prose.

pub mod crypto;
mod login;
pub mod sasl;
pub mod session;
pub mod stanza;
#[cfg(feature = "tls")]
pub mod tls;

pub use login::{
    check_tls, login, IncomingMessage, ListenReport, LoginConfig, LoginReport, TlsCheckReport,
    TlsSummary,
};
pub use sasl::Mechanism;

/// TCP puro ou TCP com TLS por cima (depois do STARTTLS).
pub(crate) enum Transport {
    Plain(TcpStream),
    #[cfg(feature = "tls")]
    Tls(Box<tls::TlsStream>),
}

impl Transport {
    /// Timeout de leitura do socket por baixo (com ou sem TLS).
    pub(crate) fn set_read_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        match self {
            Transport::Plain(s) => s.set_read_timeout(t),
            #[cfg(feature = "tls")]
            Transport::Tls(s) => s.sock.set_read_timeout(t),
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(s) => s.read(buf),
            #[cfg(feature = "tls")]
            Transport::Tls(s) => tls::read(s, buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(s) => s.write(buf),
            #[cfg(feature = "tls")]
            Transport::Tls(s) => tls::write(s, buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Transport::Plain(s) => s.flush(),
            #[cfg(feature = "tls")]
            Transport::Tls(s) => tls::flush(s),
        }
    }
}

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Configuracao de uma sondagem.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// Endereco para conectar (IP ou nome). Ex.: "10.0.0.21".
    pub host: String,
    /// Porta c2s. Padrao XMPP: 5222.
    pub port: u16,
    /// Dominio XMPP (a parte depois do @ no JID). Ex.: "lumia.test".
    pub domain: String,
    /// Se verdadeiro, pede STARTTLS depois de ler as features.
    pub request_starttls: bool,
    /// Tempo maximo de espera por conexao e por leitura.
    pub timeout: Duration,
}

impl ProbeConfig {
    pub fn new(host: impl Into<String>, domain: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: 5222,
            domain: domain.into(),
            request_starttls: false,
            timeout: Duration::from_secs(10),
        }
    }
}

/// O que o servidor anunciou e como ele respondeu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbeReport {
    /// Endereco efetivamente usado na conexao.
    pub peer: String,
    /// Atributo `id` do stream aberto pelo servidor.
    pub stream_id: Option<String>,
    /// Atributo `from` do stream (dominio que o servidor diz ser).
    pub stream_from: Option<String>,
    /// O servidor oferece STARTTLS.
    pub starttls_offered: bool,
    /// O servidor exige STARTTLS (`<required/>` dentro de `<starttls>`).
    pub starttls_required: bool,
    /// Mecanismos SASL anunciados (ex.: SCRAM-SHA-1, PLAIN).
    pub sasl_mechanisms: Vec<String>,
    /// Resultado do pedido de STARTTLS, quando feito.
    pub starttls_result: Option<StartTlsResult>,
    /// Tudo que o servidor enviou, para colar em issue ou comparar com o log do Prosody.
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartTlsResult {
    /// Servidor respondeu `<proceed/>`: o proximo passo e o handshake TLS.
    Proceed,
    /// Servidor respondeu `<failure/>`.
    Failure,
}

#[derive(Debug)]
pub enum ProbeError {
    /// Nao foi possivel resolver o host.
    Resolve(String, io::Error),
    /// Nenhum endereco aceitou a conexao.
    Connect(String, io::Error),
    /// Erro de leitura ou escrita depois de conectado.
    Io(io::Error),
    /// O servidor fechou a conexao antes de mandar as features.
    ClosedEarly { raw: String },
    /// O servidor mandou `<stream:error>`.
    StreamError { condition: String, raw: String },
    /// Tempo esgotado esperando resposta.
    Timeout { raw: String },
    /// O servidor exige TLS antes do login, e o TLS foi desligado (--no-tls ou sem a feature).
    TlsRequired,
    /// Falha no STARTTLS ou no handshake TLS (ex.: certificado nao confiavel).
    Tls(String),
    /// Nenhum mecanismo SASL que este cliente sabe usar foi oferecido.
    NoUsableMechanism { offered: Vec<String> },
    /// O servidor recusou o login (`<failure>`), ex.: senha errada.
    AuthFailed {
        condition: String,
        text: Option<String>,
        raw: String,
    },
    /// Resposta inesperada ou invalida (nonce, assinatura, bind...).
    Protocol { detail: String, raw: String },
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProbeError::Resolve(h, e) => write!(f, "nao foi possivel resolver '{h}': {e}"),
            ProbeError::Connect(h, e) => write!(f, "falha ao conectar em {h}: {e}"),
            ProbeError::Io(e) => write!(f, "erro de rede: {e}"),
            ProbeError::ClosedEarly { .. } => {
                write!(
                    f,
                    "o servidor fechou a conexao antes de enviar stream:features"
                )
            }
            ProbeError::StreamError { condition, .. } => {
                write!(f, "o servidor recusou o stream: {condition}")
            }
            ProbeError::Timeout { .. } => write!(f, "tempo esgotado esperando o servidor"),
            ProbeError::TlsRequired => write!(
                f,
                "o servidor exige TLS antes do login, e o TLS esta desligado \
                 (tire o --no-tls, ou compile com a feature \"tls\")"
            ),
            ProbeError::Tls(msg) => write!(f, "{msg}"),
            ProbeError::NoUsableMechanism { offered } => write!(
                f,
                "nenhum mecanismo SASL suportado (servidor ofereceu: {})",
                if offered.is_empty() { "nenhum".to_string() } else { offered.join(", ") }
            ),
            ProbeError::AuthFailed { condition, text, .. } => {
                write!(f, "login recusado: {condition}")?;
                if condition == "not-authorized" {
                    write!(f, " (usuario ou senha errados)")?;
                }
                if let Some(t) = text {
                    write!(f, " - {t}")?;
                }
                Ok(())
            }
            ProbeError::Protocol { detail, .. } => write!(f, "resposta inesperada: {detail}"),
        }
    }
}

impl ProbeError {
    /// O que o servidor mandou antes do erro, quando houver.
    pub fn raw(&self) -> Option<&str> {
        match self {
            ProbeError::ClosedEarly { raw }
            | ProbeError::StreamError { raw, .. }
            | ProbeError::Timeout { raw }
            | ProbeError::AuthFailed { raw, .. }
            | ProbeError::Protocol { raw, .. } => Some(raw),
            _ => None,
        }
    }
}

impl std::error::Error for ProbeError {}

/// Executa a sondagem completa.
pub fn probe(cfg: &ProbeConfig) -> Result<ProbeReport, ProbeError> {
    let (mut stream, peer) = connect(cfg)?;
    let mut report = ProbeReport {
        peer,
        ..Default::default()
    };

    stream
        .write_all(stream_header(&cfg.domain).as_bytes())
        .map_err(ProbeError::Io)?;

    let mut buf = String::new();
    read_until(&mut stream, &mut buf, features_complete)?;

    if let Some(condition) = stream_error_condition(&buf) {
        return Err(ProbeError::StreamError {
            condition,
            raw: buf,
        });
    }

    fill_from_features(&buf, &mut report);

    if cfg.request_starttls && report.starttls_offered {
        stream
            .write_all(b"<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>")
            .map_err(ProbeError::Io)?;
        let start = buf.len();
        read_until(&mut stream, &mut buf, |s| {
            let tail = &s[start..];
            tail.contains("<proceed") || tail.contains("<failure")
        })?;
        let tail = &buf[start..];
        report.starttls_result = Some(if tail.contains("<proceed") {
            StartTlsResult::Proceed
        } else {
            StartTlsResult::Failure
        });
        // Depois de <proceed/> o proximo byte deveria ser o ClientHello do TLS.
        // Como o TLS ainda nao existe aqui, fechamos o socket.
    } else {
        // Fecha o stream de forma educada para nao deixar sessao pendurada no servidor.
        let _ = stream.write_all(b"</stream:stream>");
    }

    report.raw = buf;
    Ok(report)
}

/// Abre o TCP (tentando cada endereco resolvido) e aplica os timeouts.
/// Devolve o socket e o endereco efetivamente usado.
pub(crate) fn connect(cfg: &ProbeConfig) -> Result<(TcpStream, String), ProbeError> {
    let target = format!("{}:{}", cfg.host, cfg.port);
    let addrs: Vec<_> = target
        .to_socket_addrs()
        .map_err(|e| ProbeError::Resolve(target.clone(), e))?
        .collect();

    let mut last_err = io::Error::new(io::ErrorKind::NotFound, "nenhum endereco");
    let mut stream = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, cfg.timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = e,
        }
    }
    let stream = stream.ok_or_else(|| ProbeError::Connect(target.clone(), last_err))?;
    stream
        .set_read_timeout(Some(cfg.timeout))
        .map_err(ProbeError::Io)?;
    stream
        .set_write_timeout(Some(cfg.timeout))
        .map_err(ProbeError::Io)?;
    let peer = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or(target);
    Ok((stream, peer))
}

/// Abertura do stream do lado do cliente (RFC 6120, 4.7).
pub fn stream_header(domain: &str) -> String {
    format!(
        "<?xml version='1.0'?><stream:stream to='{}' version='1.0' xml:lang='pt' \
         xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>",
        escape_attr(domain)
    )
}

pub(crate) fn escape_attr(s: &str) -> String {
    escape_text(s).replace('\'', "&apos;").replace('"', "&quot;")
}

/// Escapa texto para dentro de um elemento XML (ex.: `<body>`).
pub(crate) fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn read_until<S: Read + ?Sized>(
    stream: &mut S,
    buf: &mut String,
    done: impl Fn(&str) -> bool,
) -> Result<(), ProbeError> {
    let mut chunk = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        if done(buf) || stream_error_condition(buf).is_some() {
            return Ok(());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(ProbeError::ClosedEarly { raw: buf.clone() }),
            Ok(n) => {
                pending.extend_from_slice(&chunk[..n]);
                // Converte so a parte que ja e UTF-8 valido (um caractere pode chegar partido).
                let valid = match std::str::from_utf8(&pending) {
                    Ok(s) => s.len(),
                    Err(e) => e.valid_up_to(),
                };
                buf.push_str(std::str::from_utf8(&pending[..valid]).unwrap_or_default());
                pending.drain(..valid);
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(ProbeError::Timeout { raw: buf.clone() })
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(ProbeError::Io(e)),
        }
    }
}

/// As features terminam com `</stream:features>` ou chegam vazias como `<stream:features/>`.
pub(crate) fn features_complete(s: &str) -> bool {
    s.contains("</stream:features>") || s.contains("<stream:features/>")
}

/// Extrai a condicao de um `<stream:error>`, se houver.
pub fn stream_error_condition(s: &str) -> Option<String> {
    let start = s.find("<stream:error")?;
    let body = &s[start..];
    let close = body.find('>')?;
    let inner = &body[close + 1..];
    let tag_start = inner.find('<')?;
    let name: String = inner[tag_start + 1..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if name.is_empty() {
        Some("desconhecida".into())
    } else {
        Some(name)
    }
}

/// Preenche o relatorio a partir do cabecalho do stream e das features.
pub fn fill_from_features(s: &str, report: &mut ProbeReport) {
    if let Some(header) = find_tag(s, "stream:stream") {
        report.stream_id = attr(header, "id");
        report.stream_from = attr(header, "from");
    }

    let features = match s.find("<stream:features") {
        Some(i) => &s[i..],
        None => return,
    };

    if let Some(i) = features.find("<starttls") {
        report.starttls_offered = true;
        let block = &features[i..];
        let end = block
            .find("</starttls>")
            .or_else(|| block.find("/>").map(|p| p + 2))
            .unwrap_or(block.len());
        report.starttls_required = block[..end].contains("<required");
    }

    // Só os mecanismos do SASL clássico (<mechanisms>), que é o que usamos.
    // Servidores modernos repetem a lista dentro de <authentication> (SASL2,
    // XEP-0388); ler os dois duplicava a lista (visto no isacloud.im).
    let Some(m) = features.find("<mechanisms") else { return };
    let block = &features[m..];
    let block = &block[..block.find("</mechanisms>").unwrap_or(block.len())];
    let mut rest = block;
    while let Some(i) = rest.find("<mechanism>") {
        let after = &rest[i + "<mechanism>".len()..];
        match after.find("</mechanism>") {
            Some(j) => {
                report.sasl_mechanisms.push(after[..j].trim().to_string());
                rest = &after[j..];
            }
            None => break,
        }
    }
}

/// Devolve o texto da tag de abertura `<name ...>`.
pub(crate) fn find_tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let i = s.find(&open)?;
    let rest = &s[i..];
    let end = rest.find('>')?;
    Some(&rest[..=end])
}

/// Le um atributo com aspas simples ou duplas.
pub(crate) fn attr(tag: &str, name: &str) -> Option<String> {
    for quote in ['\'', '"'] {
        let key = format!(" {name}={quote}");
        if let Some(i) = tag.find(&key) {
            let rest = &tag[i + key.len()..];
            if let Some(j) = rest.find(quote) {
                return Some(rest[..j].to_string());
            }
        }
    }
    None
}

impl fmt::Display for ProbeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Conectado em:        {}", self.peer)?;
        writeln!(
            f,
            "Stream id:           {}",
            self.stream_id.as_deref().unwrap_or("(nao informado)")
        )?;
        writeln!(
            f,
            "Dominio do servidor: {}",
            self.stream_from.as_deref().unwrap_or("(nao informado)")
        )?;
        let tls = match (self.starttls_offered, self.starttls_required) {
            (true, true) => "oferecido e obrigatorio",
            (true, false) => "oferecido, opcional",
            (false, _) => "nao oferecido",
        };
        writeln!(f, "STARTTLS:            {tls}")?;
        let mechs = if self.sasl_mechanisms.is_empty() {
            "(nenhum antes do TLS)".to_string()
        } else {
            self.sasl_mechanisms.join(", ")
        };
        writeln!(f, "SASL:                {mechs}")?;
        if let Some(r) = &self.starttls_result {
            let txt = match r {
                StartTlsResult::Proceed => "proceed (servidor pronto para o handshake TLS)",
                StartTlsResult::Failure => "failure (servidor recusou)",
            };
            writeln!(f, "Pedido de STARTTLS:  {txt}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROSODY_SAMPLE: &str = "<?xml version='1.0'?><stream:stream xmlns='jabber:client' \
        xml:lang='en' version='1.0' id='abc-123' from='lumia.test' \
        xmlns:stream='http://etherx.jabber.org/streams'><stream:features>\
        <starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'><required/></starttls>\
        <mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><mechanism>SCRAM-SHA-1</mechanism>\
        <mechanism>PLAIN</mechanism></mechanisms></stream:features>";

    #[test]
    fn parses_features() {
        let mut r = ProbeReport::default();
        fill_from_features(PROSODY_SAMPLE, &mut r);
        assert_eq!(r.stream_id.as_deref(), Some("abc-123"));
        assert_eq!(r.stream_from.as_deref(), Some("lumia.test"));
        assert!(r.starttls_offered);
        assert!(r.starttls_required);
        assert_eq!(r.sasl_mechanisms, vec!["SCRAM-SHA-1", "PLAIN"]);
    }

    /// Features reais do isacloud.im depois do TLS: SASL2 e SASL clássico juntos.
    #[test]
    fn ignores_sasl2_duplicate_list() {
        let s = "<stream:features><authentication xmlns='urn:xmpp:sasl:2'>\
                 <mechanism>SCRAM-SHA-256</mechanism><mechanism>PLAIN</mechanism></authentication>\
                 <mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><mechanism>SCRAM-SHA-256</mechanism>\
                 <mechanism>SCRAM-SHA-256-PLUS</mechanism><mechanism>PLAIN</mechanism></mechanisms>\
                 </stream:features>";
        let mut r = ProbeReport::default();
        fill_from_features(s, &mut r);
        assert_eq!(r.sasl_mechanisms, vec!["SCRAM-SHA-256", "SCRAM-SHA-256-PLUS", "PLAIN"]);
        assert!(features_complete(PROSODY_SAMPLE));
    }

    #[test]
    fn optional_starttls() {
        let s = "<stream:stream id=\"x\"><stream:features>\
                 <starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/></stream:features>";
        let mut r = ProbeReport::default();
        fill_from_features(s, &mut r);
        assert_eq!(r.stream_id.as_deref(), Some("x"));
        assert!(r.starttls_offered);
        assert!(!r.starttls_required);
    }

    #[test]
    fn detects_stream_error() {
        let s = "<stream:stream><stream:error><host-unknown \
                 xmlns='urn:ietf:params:xml:ns:xmpp-streams'/></stream:error>";
        assert_eq!(stream_error_condition(s).as_deref(), Some("host-unknown"));
    }

    #[test]
    fn header_escapes_domain() {
        assert!(stream_header("a'b").contains("to='a&apos;b'"));
    }
}
