// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! "Vigia": uma conexão XMPP mínima sobre o `StreamSocket` do Windows, feita
//! para ficar com o socket broker e acordar o app quando chega mensagem.
//!
//! O S2 (experiments/socket-broker) mostrou que só o TLS do próprio Windows
//! (`UpgradeToSslAsync`) sobrevive ao app fechado: as chaves ficam com o
//! sistema. Por isso o login inteiro é feito aqui, sem tokio e sem rustls:
//! TCP, STARTTLS, TLS do Windows (com a validação de certificado do Windows),
//! SASL (SCRAM-SHA-256, SCRAM-SHA-1 ou PLAIN, do `xmpp-probe`), bind e
//! presença; e, se o servidor tiver, carbons (XEP-0280) e "inativo" (CSI,
//! XEP-0352), para receber cópias e acordar menos.

use std::time::{Duration, Instant};

use xmpp_probe::crypto::{base64_decode, base64_encode};
use xmpp_probe::sasl::{Scram, ScramHash};
use xmpp_probe::{fill_from_features, stream_header, ProbeReport};

use crate::background::StreamSocket;
use crate::winrt::GUID;

/// Dados da conta para a vigia.
pub struct Config {
    /// Usuário (parte antes do "@").
    pub username: String,
    pub domain: String,
    pub password: String,
    /// Servidor a conectar (o domínio, ou o host achado pelo SRV).
    pub host: String,
    pub port: u16,
    pub resource: String,
}

/// Conexão pronta para ir ao broker.
pub struct Watcher {
    pub socket: StreamSocket,
    pub jid: String,
    /// Id da sessão retomável (XEP-0198), se foi pedida e o servidor aceitou.
    pub resume_id: Option<String>,
    /// O que já chegou depois do último passo do login (vai para a caixa).
    pub leftover: String,
    /// Etapas do login, para o log (sem senha).
    pub steps: Vec<String>,
}

const TIMEOUT: Duration = Duration::from_secs(20);

/// Pausa que encerra a leitura num despertar comum (mensagens seguidas).
const READ_GAP: Duration = Duration::from_millis(300);
/// A partir de quanto o despertar é uma rajada (entrar nas salas: 650 a
/// 800 KB de presenças com 23 salas).
const BURST_FROM: usize = 32 * 1024;
/// Na rajada, só para quando o servidor fica quieto por este tempo...
const BURST_GAP: Duration = Duration::from_secs(2);
/// ...ou quando o despertar já leu por este tempo (a tarefa de fundo tem
/// pouco mais de 25 s).
const BURST_BUDGET: Duration = Duration::from_secs(15);

/// Lê o que ainda vem chegando neste mesmo despertar (antes, cada mensagem
/// acordava o app de novo). Numa rajada, a leitura não é interrompida no
/// meio: cortar ali (devolver o socket ao Windows com dados chegando, ou
/// cancelar a leitura pendente depois de 300 ms de pausa) pegava às vezes um
/// registro TLS pela metade, e o Schannel não decifrava mais nada
/// (0x80090330, visto no Lumia sempre depois de entrar nas salas; a vigia
/// entrava de novo, nas mesmas salas, e vinha outra rajada).
fn read_burst(socket: &StreamSocket, mut data: Vec<u8>) -> (Vec<u8>, Option<String>) {
    let start = Instant::now();
    let mut reads = 1;
    loop {
        let burst = data.len() >= BURST_FROM;
        if burst && start.elapsed() >= BURST_BUDGET {
            break;
        }
        // Fora da rajada, o limite antigo (21 leituras) segura o despertar curto.
        if !burst && reads > 20 {
            break;
        }
        match socket.read_bytes(if burst { BURST_GAP } else { READ_GAP }) {
            Ok(more) if !more.is_empty() => {
                data.extend_from_slice(&more);
                reads += 1;
            }
            _ => break,
        }
    }
    let note = (data.len() >= BURST_FROM).then(|| {
        format!("vigia: rajada de {} KB em {reads} leituras ({} ms)", data.len() / 1024, start.elapsed().as_millis())
    });
    (data, note)
}

/// Só um despertar por vez mexe no socket. Com o app aberto, o Windows chama
/// a tarefa de fundo no mesmo processo e dois despertares chegavam juntos:
/// cada um lia metade dos registros TLS e nenhum conseguia decifrar (visto no
/// Lumia: `0x80090330` duas vezes no mesmo segundo, logo depois de entrar).
///
/// Um por socket: com várias contas, cada uma tem o seu e os despertares de
/// contas diferentes não se atrapalham.
static SOCKET_BUSY: std::sync::Mutex<Vec<(String, std::sync::Arc<std::sync::Mutex<()>>)>> = std::sync::Mutex::new(Vec::new());

fn socket_busy(socket_id: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    let mut all = SOCKET_BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, lock)) = all.iter().find(|(id, _)| id == socket_id) {
        return lock.clone();
    }
    let lock = std::sync::Arc::new(std::sync::Mutex::new(()));
    all.push((socket_id.to_string(), lock.clone()));
    lock
}

/// O registro da tarefa de fundo é um só para todas as contas.
static REGISTER_BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// De quanto em quanto tempo o Windows acorda a vigia só para manter a
/// conexão (o padrão do broker, ~1 min, iniciava o app ~480 vezes por noite).
const KEEPALIVE: Duration = Duration::from_secs(15 * 60);
/// Espaço em branco ao servidor: o intervalo se ajusta à rede. O Windows
/// acorda a cada ~60 s de qualquer jeito; nos outros despertares não usa a
/// rede. Visto no Lumia: numa rede 4 min bastou por horas, noutra a conexão
/// caía ~3,5 min depois do último tráfego (e cada queda custa um login inteiro).
const KA_START: u64 = 180;
const KA_MIN: u64 = 60;
const KA_MAX: u64 = 600;
/// Conexão que caiu antes disso conta como derrubada por ficar parada.
const KA_SHORT_LIVED: u64 = 20 * 60;
/// Tanto tempo de pé sem cair: tenta um intervalo um pouco maior.
const KA_GROW_AFTER: u64 = 60 * 60;

/// Estado do keepalive entre despertares (cada um pode ser um processo novo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeepAlive {
    /// Segundos entre espaços em branco.
    interval: u64,
    /// Último tráfego (espaço em branco enviado ou dados lidos).
    last: u64,
    /// Quando a conexão atual entrou.
    since: u64,
    /// Última vez que o intervalo foi ajustado.
    changed: u64,
}

impl KeepAlive {
    fn parse(text: &str) -> Self {
        let n: Vec<u64> = text.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        match n[..] {
            [interval, last, since, changed] => Self { interval: interval.clamp(KA_MIN, KA_MAX), last, since, changed },
            _ => Self { interval: KA_START, last: 0, since: 0, changed: 0 },
        }
    }

    fn text(&self) -> String {
        format!("{} {} {} {}", self.interval, self.last, self.since, self.changed)
    }

    /// Conexão nova.
    fn connected(&mut self, now: u64) {
        self.last = now;
        self.since = now;
        self.changed = now;
    }

    /// Hora do espaço em branco? Se a conexão está de pé há muito tempo, aumenta
    /// o intervalo (devolve a nota).
    fn due(&mut self, now: u64) -> (bool, Option<String>) {
        if now.saturating_sub(self.last) < self.interval {
            return (false, None);
        }
        let mut note = None;
        if self.since > 0
            && now.saturating_sub(self.since) >= KA_GROW_AFTER
            && now.saturating_sub(self.changed) >= KA_GROW_AFTER
            && self.interval < KA_MAX
        {
            self.interval = (self.interval + 60).min(KA_MAX);
            self.changed = now;
            note = Some(format!("vigia: conexão estável; espaço em branco a cada {} s", self.interval));
        }
        (true, note)
    }

    /// A conexão caiu. Se durou pouco, a rede derruba conexões paradas antes
    /// do intervalo: diminui para abaixo do tempo que ela ficou sem tráfego.
    fn dropped(&mut self, now: u64) -> Option<String> {
        if self.since == 0 {
            return None;
        }
        let age = now.saturating_sub(self.since);
        let idle = now.saturating_sub(self.last);
        if age >= KA_SHORT_LIVED || self.interval <= KA_MIN {
            return Some(format!("vigia: durou {age} s, parada {idle} s (intervalo {} s)", self.interval));
        }
        let new = idle.saturating_sub(30).min(self.interval - 30).max(KA_MIN);
        let old = self.interval;
        self.interval = new;
        self.changed = now;
        Some(format!("vigia: durou {age} s, parada {idle} s; espaço em branco de {old} s para {new} s"))
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Entrega o socket ao broker com o keepalive de 15 min (ou o padrão, se o
/// Windows recusar).
/// `Ok(Some(..))`: o Windows recusou o keepalive escolhido (vai para o log).
fn valid_show(show: &str) -> &'static str {
    match show {
        "away" => "away",
        "dnd" => "dnd",
        "xa" => "xa",
        _ => "",
    }
}

fn show_element(show: &str) -> String {
    if show.is_empty() { String::new() } else { format!("<show>{show}</show>") }
}

/// Mensagem de status: uma linha, até `STATUS_TEXT_MAX` caracteres.
pub const STATUS_TEXT_MAX: usize = 200;

pub fn clean_status_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(STATUS_TEXT_MAX).collect()
}

fn hand_over(socket: &StreamSocket, socket_id: &str) -> crate::winrt::Result<Option<String>> {
    match socket.transfer_ownership_with_keepalive(socket_id, KEEPALIVE) {
        Ok(()) => Ok(None),
        Err(e) => socket.transfer_ownership(socket_id).map(|()| Some(format!("vigia: keepalive de 15 min recusado ({e})"))),
    }
}

/// Faz o login completo. `task`: a tarefa do broker (precisa ser ligada antes
/// de conectar). Em caso de erro, devolve a mensagem e as etapas até ali.
pub fn connect(cfg: &Config, task: GUID, resumable: bool) -> Result<Watcher, (String, Vec<String>)> {
    let mut steps = Vec::new();
    match run(cfg, task, resumable, &mut steps) {
        Ok((socket, jid, resume_id, leftover)) => Ok(Watcher { socket, jid, resume_id, leftover, steps }),
        Err(e) => Err((e, steps)),
    }
}

/// Retoma a sessão `id` (XEP-0198) num socket novo, sem bind, presença nem
/// salas: o servidor guardou tudo e reenvia o que a vigia não confirmou.
/// Devolve o socket, quantas das nossas o servidor diz ter recebido e o que
/// já chegou junto da confirmação.
fn resume_session(cfg: &Config, task: GUID, id: &str, h: u32, steps: &mut Vec<String>) -> Result<(StreamSocket, String), String> {
    let (mut stream, features, _) = authenticate(cfg, Some(task), false, steps)?;
    if !features.contains("urn:xmpp:sm:3") {
        return Err("o servidor não oferece mais a retomada".into());
    }
    stream.send(&format!("<resume xmlns='urn:xmpp:sm:3' h='{h}' previd='{}'/>", escape(id)))?;
    let answer = stream.read_until(|b| tag_end(b, "<resumed").is_some() || tag_end(b, "<failed").is_some())?;
    if let Some(end) = tag_end(&answer, "<failed") {
        return Err(format!("recusada ({})", short(&answer[..end])));
    }
    let end = tag_end(&answer, "<resumed").unwrap_or(answer.len());
    let leftover = answer[end..].to_string();
    // O "inativo" do CSI é da conexão: vai de novo (não é stanza, não conta).
    if features.contains("urn:xmpp:csi:0") {
        stream.send("<inactive xmlns='urn:xmpp:csi:0'/>")?;
    }
    Ok((stream.socket, leftover))
}

/// Fim (posição depois do `>`) do primeiro elemento `start` (ex. "<resumed")
/// de `xml`, vazio (`/>`) ou com conteúdo; `None` se ainda não chegou inteiro.
fn tag_end(xml: &str, start: &str) -> Option<usize> {
    let i = xml.find(start)?;
    let rest = &xml[i..];
    let open = rest.find('>')?;
    if rest[..open].ends_with('/') {
        return Some(i + open + 1);
    }
    let name = &start[1..];
    let close = format!("</{name}>");
    rest.find(&close).map(|c| i + c + close.len())
}

fn run(cfg: &Config, task: GUID, resumable: bool, steps: &mut Vec<String>) -> Result<(StreamSocket, String, Option<String>, String), String> {
    let (mut stream, features, jid) = authenticate(cfg, Some(task), true, steps)?;
    // Sessão retomável antes da presença: antes dela o servidor não manda
    // nada, então nenhuma stanza fica de fora da contagem.
    let mut resume_id = None;
    let mut leftover = String::new();
    if resumable && features.contains("urn:xmpp:sm:3") {
        stream.send("<enable xmlns='urn:xmpp:sm:3' resume='true'/>")?;
        let answer = stream.read_until(|b| tag_end(b, "<enabled").is_some() || tag_end(b, "<failed").is_some())?;
        match tag_end(&answer, "<enabled") {
            Some(end) => {
                let tag = &answer[answer.find("<enabled").unwrap_or(0)..];
                resume_id = attr(tag, "id").filter(|_| matches!(attr(tag, "resume").as_deref(), Some("true" | "1")));
                leftover = answer[end..].to_string();
                steps.push(match &resume_id {
                    Some(_) => "sessão retomável ligada (XEP-0198)".into(),
                    None => "o servidor ligou a confirmação de entrega, mas não a retomada".into(),
                });
            }
            None => steps.push(format!("o servidor recusou a sessão retomável ({})", short(&answer))),
        }
        stream.buf.clear();
    }
    let mut extra = String::new();
    if features.contains("urn:xmpp:csi:0") {
        extra.push_str("<inactive xmlns='urn:xmpp:csi:0'/>");
        steps.push("CSI: inativo (o servidor segura o que não é urgente)".into());
    }
    stream.send(&format!(
        "<presence><priority>0</priority></presence>\
         <iq type='set' id='carbons1'><enable xmlns='urn:xmpp:carbons:2'/></iq>{extra}"
    ))?;
    steps.push("presença enviada, carbons pedidos".into());
    Ok((stream.socket, jid, resume_id, leftover))
}

/// Sondagem da retomada de sessão (XEP-0198), numa conexão à parte que não
/// muda nada na vigia: entra com outro recurso, sem presença (ninguém vê),
/// pede uma sessão retomável, anota o que o servidor responde e encerra o
/// stream (encerrado assim, o servidor descarta a sessão na hora).
pub fn probe_resume(cfg: &Config) -> Result<String, String> {
    let mut steps = Vec::new();
    let (mut stream, features, _) = authenticate(cfg, None, true, &mut steps)?;
    let sm3 = features.contains("urn:xmpp:sm:3");
    let csi = if features.contains("urn:xmpp:csi:0") { "CSI sim" } else { "CSI não" };
    if !sm3 {
        let _ = stream.send("</stream:stream>");
        return Ok(format!("retomada de sessão (XEP-0198): o servidor não oferece; {csi}"));
    }
    stream.buf.clear();
    stream.send("<enable xmlns='urn:xmpp:sm:3' resume='true'/>")?;
    let answer = stream.read_until(|b| b.contains("<enabled") || b.contains("<failed"))?;
    let _ = stream.send("</stream:stream>");
    if answer.contains("<failed") {
        return Ok(format!("retomada de sessão (XEP-0198): oferecida, mas o servidor recusou ligar ({}); {csi}", short(&answer)));
    }
    let tag = &answer[answer.find("<enabled").unwrap_or(0)..];
    let resume = matches!(attr(tag, "resume").as_deref(), Some("true" | "1"));
    let max = attr(tag, "max").map(|m| format!("{m} s")).unwrap_or_else(|| "o padrão do servidor (não informado)".into());
    let location = attr(tag, "location").map(|l| format!(", volta por {l}")).unwrap_or_default();
    Ok(if resume {
        format!("retomada de sessão (XEP-0198): oferecida, guarda a sessão por {max}{location}; {csi}")
    } else {
        format!("retomada de sessão (XEP-0198): só confirmação de entrega, sem retomar; {csi}")
    })
}

/// TCP, STARTTLS, SASL e (com `bind`) o bind. Devolve o stream, os recursos
/// anunciados depois do login e o JID. `task`: a tarefa do broker, quando o
/// socket vai para o Windows. Sem `bind` (para retomar a sessão), o JID vem vazio.
fn authenticate(cfg: &Config, task: Option<GUID>, bind: bool, steps: &mut Vec<String>) -> Result<(Stream, String, String), String> {
    let socket = StreamSocket::new().map_err(|e| e.to_string())?;
    if let Some(task) = task {
        socket.enable_transfer_ownership(task).map_err(|e| e.to_string())?;
    }
    let t = Instant::now();
    socket.connect(&cfg.host, cfg.port, TIMEOUT).map_err(|e| format!("conectar em {}:{}: {e}", cfg.host, cfg.port))?;
    steps.push(format!("TCP {}:{} ({} ms)", cfg.host, cfg.port, t.elapsed().as_millis()));
    let mut stream = Stream { socket, buf: String::new(), pending: Vec::new() };

    // 1. Stream sem TLS e STARTTLS.
    let features = stream.open(&cfg.domain)?;
    if !features.starttls_offered {
        return Err("o servidor não oferece STARTTLS".into());
    }
    stream.send("<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>")?;
    let answer = stream.read_until(|b| b.contains("<proceed") || b.contains("<failure"))?;
    if !answer.contains("<proceed") {
        return Err("o servidor recusou o STARTTLS".into());
    }
    stream.buf.clear();
    let t = Instant::now();
    stream
        .socket
        .upgrade_to_tls(&cfg.domain, false, TIMEOUT)
        .map_err(|e| format!("TLS do Windows: {e}{}", tls_hint(e.hr)))?;
    steps.push(format!("TLS do Windows ok ({} ms, certificado de {} validado pelo Windows)", t.elapsed().as_millis(), cfg.domain));

    // 2. Stream com TLS e SASL.
    let features = stream.open(&cfg.domain)?;
    let mechanisms = features.sasl_mechanisms;
    let mechanism = ["SCRAM-SHA-256", "SCRAM-SHA-1", "PLAIN"]
        .into_iter()
        .find(|m| mechanisms.iter().any(|x| x == m))
        .ok_or_else(|| format!("nenhum mecanismo de login conhecido ({})", mechanisms.join(", ")))?;
    match mechanism {
        "PLAIN" => {
            let payload = xmpp_probe::sasl::plain_payload(&cfg.username, &cfg.password);
            stream.send(&format!("<auth xmlns='urn:ietf:params:xml:ns:xmpp-sasl' mechanism='PLAIN'>{payload}</auth>"))?;
            stream.expect_success()?;
        }
        scram => {
            let hash = if scram == "SCRAM-SHA-256" { ScramHash::Sha256 } else { ScramHash::Sha1 };
            let mut sc = Scram::new(hash, &cfg.username, &cfg.password);
            stream.send(&format!(
                "<auth xmlns='urn:ietf:params:xml:ns:xmpp-sasl' mechanism='{scram}'>{}</auth>",
                base64_encode(sc.client_first().as_bytes())
            ))?;
            let challenge = stream.read_until(|b| b.contains("</challenge>") || b.contains("<failure"))?;
            let server_first = element_text(&challenge, "challenge").ok_or_else(|| sasl_failure(&challenge))?;
            let server_first = String::from_utf8(base64_decode(&server_first).ok_or("desafio SCRAM inválido")?)
                .map_err(|_| "desafio SCRAM inválido")?;
            let client_final = sc.client_final(&server_first)?;
            stream.buf.clear();
            stream.send(&format!(
                "<response xmlns='urn:ietf:params:xml:ns:xmpp-sasl'>{}</response>",
                base64_encode(client_final.as_bytes())
            ))?;
            let success = stream.expect_success()?;
            if let Some(b64) = element_text(&success, "success").filter(|s| !s.is_empty()) {
                let server_final = String::from_utf8(base64_decode(&b64).ok_or("resposta SCRAM inválida")?)
                    .map_err(|_| "resposta SCRAM inválida")?;
                sc.verify_server_final(&server_final)?;
            }
        }
    }
    steps.push(format!("login {mechanism} ok"));

    // 3. Stream autenticado: bind, presença, carbons e CSI.
    stream.buf.clear();
    stream.send(&stream_header(&cfg.domain))?;
    let features = stream.read_until(|b| b.contains("</stream:features>"))?;
    stream.buf.clear();
    if !bind {
        return Ok((stream, features, String::new()));
    }
    stream.send(&format!(
        "<iq type='set' id='bind1'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'><resource>{}</resource></bind></iq>",
        escape(&cfg.resource)
    ))?;
    let bound = stream.read_until(|b| b.contains("</iq>") || b.contains("type='error'") || b.contains("type=\"error\""))?;
    let jid = element_text(&bound, "jid").ok_or_else(|| format!("bind falhou: {}", short(&bound)))?;
    steps.push(format!("bind: {jid}"));
    stream.buf.clear();
    Ok((stream, features, jid))
}

/// Dica para os erros de certificado do Windows.
fn tls_hint(hr: i32) -> &'static str {
    match hr as u32 {
        0x800B0109 => " (a autoridade do certificado não está na lista do Lumia)",
        0x800B0101 => " (certificado fora da validade; confira o relógio do Lumia)",
        0x800B010F => " (o certificado não é deste domínio)",
        0x80090325 => " (cadeia de certificado não confiável)",
        _ => "",
    }
}

/// Leitura de stanzas sobre o StreamSocket (UTF-8 que pode chegar cortado).
struct Stream {
    socket: StreamSocket,
    buf: String,
    pending: Vec<u8>,
}

impl Stream {
    fn send(&self, xml: &str) -> Result<(), String> {
        self.socket.write_bytes(xml.as_bytes(), TIMEOUT).map_err(|e| format!("enviar: {e}"))
    }

    /// Abre o stream e lê os recursos anunciados.
    fn open(&mut self, domain: &str) -> Result<ProbeReport, String> {
        self.buf.clear();
        self.send(&stream_header(domain))?;
        let features = self.read_until(|b| b.contains("</stream:features>") || b.contains("<stream:features/>"))?;
        let mut report = ProbeReport::default();
        fill_from_features(&features, &mut report);
        Ok(report)
    }

    fn read_until(&mut self, done: impl Fn(&str) -> bool) -> Result<String, String> {
        let start = Instant::now();
        while !done(&self.buf) {
            if self.buf.contains("</stream:stream>") || self.buf.contains("<stream:error") {
                return Err(format!("o servidor encerrou: {}", short(&self.buf)));
            }
            if start.elapsed() > TIMEOUT {
                return Err(format!("sem resposta do servidor em {} s", TIMEOUT.as_secs()));
            }
            let data = self.socket.read_bytes(TIMEOUT).map_err(|e| format!("ler: {e}"))?;
            if data.is_empty() {
                return Err("o servidor fechou a conexão".into());
            }
            self.pending.extend_from_slice(&data);
            let valid = match std::str::from_utf8(&self.pending) {
                Ok(s) => s.len(),
                Err(e) => e.valid_up_to(),
            };
            self.buf.push_str(std::str::from_utf8(&self.pending[..valid]).unwrap_or_default());
            self.pending.drain(..valid);
        }
        Ok(self.buf.clone())
    }

    fn expect_success(&mut self) -> Result<String, String> {
        let answer = self.read_until(|b| b.contains("<success") || b.contains("<failure"))?;
        if answer.contains("<failure") {
            return Err(sasl_failure(&answer));
        }
        // Espera o fim do <success .../> ou </success>.
        self.read_until(|b| b.contains("</success>") || b.contains("/>"))
    }
}

fn sasl_failure(xml: &str) -> String {
    if xml.contains("not-authorized") {
        "usuário ou senha recusados".into()
    } else {
        format!("login recusado: {}", short(xml))
    }
}

/// Texto de um elemento simples (`<tag ...>texto</tag>`), sem prefixo de namespace.
fn element_text(xml: &str, tag: &str) -> Option<String> {
    let open = xml.find(&format!("<{tag}"))?;
    let after = &xml[open..];
    if after[..after.find('>')?].ends_with('/') {
        return Some(String::new());
    }
    let body_start = open + after.find('>')? + 1;
    let end = xml[body_start..].find(&format!("</{tag}>"))?;
    Some(xml[body_start..body_start + end].trim().to_string())
}

fn short(s: &str) -> String {
    s.chars().take(160).collect()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&apos;")
}

// ---------------------------------------------------------------------------
// S3b: o que chega em segundo plano
// ---------------------------------------------------------------------------

/// Mensagem para notificar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Remetente sem recurso.
    pub from: String,
    pub body: String,
}

/// Quando uma sala de grupo avisa com o app fechado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomAlerts {
    /// Toda mensagem.
    All,
    /// Só quando citam o nosso apelido (padrão).
    Mentions,
    /// Nunca (a vigia nem entra na sala).
    None,
}

impl RoomAlerts {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "todas" => Some(Self::All),
            "menções" | "mencoes" => Some(Self::Mentions),
            "nenhum" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "todas",
            Self::Mentions => "menções",
            Self::None => "nenhum",
        }
    }
}

/// Uma sala em que a vigia entra (o mesmo apelido do app: o servidor junta as
/// duas conexões num participante só).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedRoom {
    pub jid: String,
    pub nick: String,
    pub alerts: RoomAlerts,
    /// Nome de usuário da conta (a parte antes do "@"): também conta como menção.
    pub user: String,
}

/// O texto cita a gente? Conta o apelido inteiro, a primeira palavra dele
/// (o Prose usa o nome de exibição: "Ednelson dos Santos" -> "ednelson") e o
/// nome de usuário da conta; sem diferença de maiúsculas, com 3 letras ou mais.
fn mentions(text: &str, nick: &str, user: &str) -> bool {
    let text = text.to_lowercase();
    let nick = nick.trim().to_lowercase();
    // Apelido curto ("Ed"): só como palavra solta, para não pegar "pedido".
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if !nick.is_empty() && (words.contains(&nick.as_str()) || (nick.chars().count() >= 3 && text.contains(&nick))) {
        return true;
    }
    let first = nick.split_whitespace().next().unwrap_or_default().to_string();
    [first, user.trim().to_lowercase()]
        .iter()
        .any(|word| word.chars().count() >= 3 && text.contains(word.as_str()))
}

/// Resultado de um despertar.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// Mensagens novas (sem repetidas) para notificar.
    pub messages: Vec<Message>,
    /// Respostas a mandar ao servidor (pings, consultas que a vigia não atende).
    pub replies: Vec<String>,
    /// O servidor encerrou o stream: é preciso reconectar.
    pub closed: bool,
}

/// Estado da vigia entre despertares. O Windows pode iniciar o app do zero a
/// cada mensagem, então o que sobrou de uma stanza partida e os ids já vistos
/// ficam num arquivo.
pub struct Inbox {
    path: std::path::PathBuf,
    /// Bytes recebidos que ainda não formam uma stanza inteira.
    pending: Vec<u8>,
    /// Ids das últimas mensagens notificadas (para não repetir).
    seen: Vec<String>,
    /// Salas vigiadas (não fica no arquivo: vem do `Service` a cada despertar).
    pub rooms: Vec<WatchedRoom>,
    /// Sessão retomável (XEP-0198): id, stanzas recebidas desde que ligou
    /// (o "h" que o servidor pede) e quando chegou a última (segundos Unix).
    pub sm: Option<SmState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmState {
    pub id: String,
    pub h: u32,
    pub when: u64,
}

const SEEN_KEEP: usize = 100;

impl Inbox {
    pub fn load(path: std::path::PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut pending = Vec::new();
        let mut seen = Vec::new();
        let mut sm = None;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("sm ") {
                let mut parts = rest.split_whitespace();
                if let (Some(id), Some(h), Some(when)) = (parts.next(), parts.next(), parts.next()) {
                    if let (Ok(h), Ok(when)) = (h.parse(), when.parse()) {
                        sm = Some(SmState { id: id.to_string(), h, when });
                    }
                }
            }
            if let Some(b64) = line.strip_prefix("pending ") {
                pending = base64_decode(b64.trim()).unwrap_or_default();
            } else if let Some(ids) = line.strip_prefix("seen ") {
                seen = ids.split_whitespace().map(str::to_string).collect();
            }
        }
        Self { path, pending, seen, rooms: Vec::new(), sm }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let mut text = format!("seen {}\npending {}\n", self.seen.join(" "), base64_encode(&self.pending));
        if let Some(sm) = &self.sm {
            text.push_str(&format!("sm {} {} {}\n", sm.id, sm.h, sm.when));
        }
        // Arquivo novo e troca: um processo fechado no meio não deixa a
        // contagem pela metade (contagem errada = mensagem repetida ou perdida).
        let new = self.path.with_extension("novo");
        std::fs::write(&new, text)?;
        std::fs::rename(&new, &self.path)
    }

    /// Recomeça (nova conexão: a sobra da anterior não vale mais).
    pub fn reset_stream(&mut self) {
        self.pending.clear();
    }

    /// Processa os bytes de um despertar.
    pub fn feed(&mut self, data: &[u8]) -> Batch {
        self.pending.extend_from_slice(data);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(s) => s.len(),
            Err(e) => e.valid_up_to(),
        };
        let mut splitter = xmpp_probe::stanza::Splitter::new();
        splitter.push(std::str::from_utf8(&self.pending[..valid]).unwrap_or_default());
        let mut batch = Batch::default();
        while let Some(item) = splitter.next_item() {
            match item {
                xmpp_probe::stanza::Item::StreamEnd => batch.closed = true,
                xmpp_probe::stanza::Item::Element(el) => self.element(&el, &mut batch),
            }
        }
        // O que sobrou: texto incompleto + bytes de um caractere cortado.
        let mut rest = splitter.pending().trim_start().as_bytes().to_vec();
        rest.extend_from_slice(&self.pending[valid..]);
        self.pending = rest;
        batch
    }

    fn element(&mut self, el: &str, batch: &mut Batch) {
        // XEP-0198: toda stanza recebida conta; o servidor pergunta com <r/> e
        // a vigia responde quantas recebeu. Assim ele sabe o que reenviar se a
        // conexão cair.
        if let Some(sm) = &mut self.sm {
            if el.starts_with("<message") || el.starts_with("<presence") || el.starts_with("<iq") {
                sm.h = sm.h.wrapping_add(1);
                sm.when = unix_now();
            } else if (el.starts_with("<r ") || el.starts_with("<r/")) && el.contains("urn:xmpp:sm:3") {
                batch.replies.push(format!("<a xmlns='urn:xmpp:sm:3' h='{}'/>", sm.h));
            }
        }
        if el.starts_with("<stream:error") {
            batch.closed = true;
        } else if el.starts_with("<iq") {
            if let Some(reply) = iq_reply(el) {
                batch.replies.push(reply);
            }
        } else if el.starts_with("<message") {
            let found = if attr(el, "type").as_deref() == Some("groupchat") {
                self.groupchat(el)
            } else {
                parse_message(el)
            };
            if let Some((id, message)) = found {
                if !self.seen.contains(&id) {
                    self.seen.push(id);
                    if self.seen.len() > SEEN_KEEP {
                        self.seen.remove(0);
                    }
                    batch.messages.push(message);
                }
            }
        } else if el.starts_with("<presence") && attr(el, "type").as_deref() == Some("subscribe") {
            // Pedido para ver a presença (alguém quer adicionar a conta): avisa
            // uma vez por pessoa (o servidor reenvia o pedido a cada conexão).
            if let Some(from) = attr(el, "from") {
                let bare = from.split('/').next().unwrap_or_default().to_lowercase();
                let id = format!("sub:{bare}");
                if !bare.is_empty() && !self.seen.contains(&id) {
                    self.seen.push(id);
                    if self.seen.len() > SEEN_KEEP {
                        self.seen.remove(0);
                    }
                    batch.messages.push(Message { from: bare, body: SUBSCRIBE_NOTICE.to_string() });
                }
            }
        }
        // outras presenças, carbons já tratados, <r/> etc.: nada a fazer em segundo plano.
    }

    /// Mensagem de sala: avisa conforme os avisos da sala; nunca as nossas
    /// (o servidor devolve a cópia) nem o histórico (`<delay>`).
    fn groupchat(&self, el: &str) -> Option<(String, Message)> {
        let from = attr(el, "from")?;
        let (room, nick) = from.split_once('/')?;
        let watch = self.rooms.iter().find(|r| r.jid.eq_ignore_ascii_case(room))?;
        if nick == watch.nick || el.contains("<delay") {
            return None;
        }
        let encrypted = el.contains("eu.siacs.conversations.axolotl") || el.contains("urn:xmpp:omemo");
        let body = element_text(el, "body").filter(|b| encrypted || !b.trim().is_empty())?;
        let text = if encrypted {
            OMEMO_NOTICE.to_string()
        } else if is_sticker(el) {
            STICKER_NOTICE.to_string()
        } else {
            unescape(&body)
        };
        let wanted = match watch.alerts {
            RoomAlerts::All => true,
            RoomAlerts::Mentions => mentions(&text, &watch.nick, &watch.user),
            RoomAlerts::None => false,
        };
        if !wanted {
            return None;
        }
        let id = tag_attr(el, "<stanza-id", "id")
            .or_else(|| attr(el, "id"))
            .unwrap_or_else(|| format!("{from}:{}", text.len()));
        Some((id, Message { from: room.to_lowercase(), body: format!("{nick}: {text}") }))
    }
}

/// Resposta a uma consulta do servidor: ping (XEP-0199) responde "ok"; as
/// outras get/set recebem "serviço indisponível" (RFC 6120, 8.4), como pede o padrão.
fn iq_reply(iq: &str) -> Option<String> {
    let kind = attr(iq, "type")?;
    if kind != "get" && kind != "set" {
        return None;
    }
    let id = escape(&attr(iq, "id").unwrap_or_default());
    let to = attr(iq, "from").map(|f| format!(" to='{}'", escape(&f))).unwrap_or_default();
    Some(if iq.contains("urn:xmpp:ping") {
        format!("<iq type='result' id='{id}'{to}/>")
    } else {
        format!(
            "<iq type='error' id='{id}'{to}><error type='cancel'>\
             <service-unavailable xmlns='urn:ietf:params:xml:ns:xmpp-stanzas'/></error></iq>"
        )
    })
}

const SUBSCRIBE_NOTICE: &str = "Quer adicionar você aos contatos. Abra o RedstoneChat para aceitar.";

/// A mensagem é o aviso de pedido de presença (não uma mensagem de verdade)?
pub fn is_subscribe_notice(body: &str) -> bool {
    body == SUBSCRIBE_NOTICE
}
const STICKER_NOTICE: &str = "\u{1F3AD} Figurinha";

/// Figurinha (XEP-0449): o corpo é só o endereço do arquivo, o aviso diz "Figurinha".
fn is_sticker(el: &str) -> bool {
    el.contains("urn:xmpp:stickers:0")
}

const OMEMO_NOTICE: &str = "Nova mensagem criptografada (OMEMO). Abra o RedstoneChat para ler.";

/// (id para não repetir, mensagem) de uma `<message>` que merece notificação.
fn parse_message(el: &str) -> Option<(String, Message)> {
    let kind = attr(el, "type").unwrap_or_default();
    if kind == "error" || kind == "groupchat" {
        return None; // erros não interessam; grupos ficam para quando houver salas
    }
    // Carbons (XEP-0280): "sent" é cópia do que você mandou de outro aparelho;
    // "received" embrulha uma mensagem para você entregue a outro aparelho.
    if el.contains("<sent xmlns='urn:xmpp:carbons") || el.contains("<sent xmlns=\"urn:xmpp:carbons") {
        return None;
    }
    let inner;
    let el = if el.contains("<received xmlns='urn:xmpp:carbons") || el.contains("<received xmlns=\"urn:xmpp:carbons") {
        let start = el.find("<forwarded")?;
        let msg = el[start..].find("<message")? + start;
        inner = el[msg..].to_string();
        inner.as_str()
    } else {
        el
    };
    let encrypted = el.contains("eu.siacs.conversations.axolotl") || el.contains("urn:xmpp:omemo");
    let body = match element_text(el, "body") {
        Some(b) if encrypted || !b.trim().is_empty() => b,
        _ if encrypted => String::new(),
        _ => return None, // sem texto: "digitando...", recibos, marcadores
    };
    let body = if encrypted {
        OMEMO_NOTICE.to_string()
    } else if is_sticker(el) {
        STICKER_NOTICE.to_string()
    } else {
        unescape(&body)
    };
    let from = attr(el, "from").unwrap_or_default();
    let from = from.split('/').next().unwrap_or_default().to_string();
    // Id estável: o do arquivo do servidor (stanza-id), o de origem, ou o da mensagem.
    let id = tag_attr(el, "<stanza-id", "id")
        .or_else(|| tag_attr(el, "<origin-id", "id"))
        .or_else(|| attr(el, "id"))
        .unwrap_or_else(|| format!("{from}:{}", body.len()));
    Some((id, Message { from, body }))
}

/// Atributo da primeira tag de `xml`.
fn attr(xml: &str, name: &str) -> Option<String> {
    let head = &xml[..xml.find('>')?];
    for quote in ['\'', '"'] {
        let key = format!(" {name}={quote}");
        if let Some(i) = head.find(&key) {
            let rest = &head[i + key.len()..];
            return rest.find(quote).map(|j| unescape(&rest[..j]));
        }
    }
    None
}

/// Atributo de uma tag interna (`<stanza-id ... id='x'/>`).
fn tag_attr(xml: &str, tag: &str, name: &str) -> Option<String> {
    attr(&xml[xml.find(tag)?..], name)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// S3c: a vigia como serviço do app
// ---------------------------------------------------------------------------

/// A vigia de um app: tarefa de fundo, socket no broker, conta no cofre e o
/// estado entre despertares em arquivos de `dir` (pasta permanente do app).
pub struct Service {
    /// Estado desta conta (caixa de entrada, servidor, salas, status...).
    pub dir: std::path::PathBuf,
    /// Registro da tarefa de fundo, o mesmo para todas as contas (uma tarefa
    /// só, com um socket por conta: o Windows limita as tarefas por app).
    pub shared_dir: std::path::PathBuf,
    /// Id do socket no broker (diz de qual conta é o despertar).
    pub socket_id: String,
    pub task_name: &'static str,
    /// Entrada do cofre do Windows com (endereço, senha).
    pub vault_resource: String,
    /// Recurso XMPP da vigia (aparece como "aparelho" no Gajim).
    pub resource: &'static str,
    /// Retomar a sessão (XEP-0198) quando a conexão cai, em vez de entrar do
    /// zero e de novo em todas as salas.
    pub resume: bool,
}

/// Até quando tentar retomar: o servidor do teste guarda a sessão por 24 h
/// (86400 s, log de 05/12); com folga, para não pedir uma que já expirou.
const RESUME_WITHIN: u64 = 23 * 3600;

/// O que a vigia achou num despertar.
pub struct Wake {
    pub messages: Vec<Message>,
    /// Linhas para o log do app.
    pub notes: Vec<String>,
}

impl Service {
    fn file(&self, name: &str) -> std::path::PathBuf {
        self.dir.join(name)
    }

    fn shared(&self, name: &str) -> std::path::PathBuf {
        self.shared_dir.join(name)
    }

    /// O pedido de `jid` foi respondido no app: um pedido novo da mesma
    /// pessoa (ex. depois de ser removida) volta a avisar.
    pub fn forget_request(&self, jid: &str) {
        let mut inbox = Inbox::load(self.file("vigia-inbox.txt"));
        let id = format!("sub:{}", jid.to_lowercase());
        inbox.seen.retain(|s| s != &id);
        let _ = inbox.save();
    }

    /// A vigia está de pé (socket aberto com o Windows)?
    pub fn is_running(&self) -> bool {
        crate::background::broker_has_socket(&self.socket_id).unwrap_or(false)
    }

    /// Liga a vigia (se ainda não estiver): login e entrega ao Windows.
    /// `host`/`port`: servidor já resolvido (SRV ou manual).
    ///
    /// A tarefa de fundo só é registrada de novo quando o app mudou (outro
    /// executável): depois de uma atualização os registros antigos continuam
    /// listados mas não valem (visto no S2: TransferOwnership 0x80070490). Sem
    /// atualização, reaproveita e não derruba a vigia que já está de pé.
    pub fn start(&self, jid: &str, password: &str, host: &str, port: u16) -> Result<Vec<String>, String> {
        let lock = socket_busy(&self.socket_id);
        let _busy = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.start_locked(jid, password, host, port).map(|(notes, _)| notes)
    }

    /// `start` com o socket já reservado (quem chama segura `SOCKET_BUSY`).
    /// Devolve também as mensagens que o servidor reenviou ao retomar a sessão.
    fn start_locked(&self, jid: &str, password: &str, host: &str, port: u16) -> Result<(Vec<String>, Vec<Message>), String> {
        let _ = std::fs::create_dir_all(&self.dir);
        let build = build_stamp();
        let registering = REGISTER_BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let saved_build = std::fs::read_to_string(self.shared("vigia-build.txt")).unwrap_or_default();
        let mut notes = Vec::new();
        let task = match self.stored_task() {
            Some(task) if saved_build.trim() == build => {
                if self.is_running() {
                    return Ok((vec!["vigia já está ligada".into()], Vec::new()));
                }
                task
            }
            old => {
                let (access, task) = crate::background::reset_socket_task(self.task_name, old).map_err(|e| e.to_string())?;
                notes.push(format!("tarefa de fundo registrada (acesso {access})"));
                let _ = std::fs::write(self.shared("vigia-task.txt"), format!("{:032x}", task.to_u128()));
                let _ = std::fs::write(self.shared("vigia-build.txt"), &build);
                notes.extend(self.register_retries());
                task
            }
        };
        drop(registering);
        let _ = std::fs::write(self.file("vigia-host.txt"), format!("{host}:{port}"));
        let (more, messages) = self.login(jid, password, host, port, task)?;
        notes.extend(more);
        Ok((notes, messages))
    }

    /// Tarefas extras que dão nova chance à vigia quando a reconexão falha (visto
    /// no teste longo: com a tela apagada a rede ainda dormia, a reconexão não
    /// conectou e, sem socket, nada mais acordava a vigia): internet de volta,
    /// a cada 15 minutos e app atualizado. Os ids ficam num arquivo.
    fn register_retries(&self) -> Vec<String> {
        use crate::background::{register_retry_task, Retry};
        self.unregister_retries();
        let mut ids = Vec::new();
        let mut notes = Vec::new();
        for (suffix, kind) in [("rede", Retry::InternetAvailable), ("15min", Retry::Every15Minutes), ("atualizado", Retry::AppUpdated)] {
            match register_retry_task(&format!("{}-{suffix}", self.task_name), kind) {
                Ok(id) => ids.push(format!("{:032x}", id.to_u128())),
                Err(e) => notes.push(format!("gatilho {suffix}: {e}")),
            }
        }
        let _ = std::fs::write(self.shared("vigia-retry.txt"), ids.join(" "));
        notes.push(format!("{} gatilho(s) de nova tentativa", ids.len()));
        notes
    }

    fn unregister_retries(&self) {
        let ids = std::fs::read_to_string(self.shared("vigia-retry.txt")).unwrap_or_default();
        for id in ids.split_whitespace().filter_map(|t| u128::from_str_radix(t, 16).ok()) {
            let _ = crate::background::unregister_task(GUID::from_u128(id), false);
        }
        let _ = std::fs::remove_file(self.shared("vigia-retry.txt"));
    }

    /// Um gatilho de nova tentativa acordou o app: se a vigia não está de pé
    /// (ou o app foi atualizado), liga de novo com a conta do cofre.
    pub fn retry(&self) -> Wake {
        let mut wake = Wake { messages: Vec::new(), notes: Vec::new() };
        let lock = socket_busy(&self.socket_id);
        let Ok(_busy) = lock.try_lock() else {
            return wake; // a vigia está entrando ou lendo agora mesmo
        };
        let saved_build = std::fs::read_to_string(self.shared("vigia-build.txt")).unwrap_or_default();
        if saved_build.trim() == build_stamp() && self.is_running() {
            return wake; // tudo certo
        }
        let account = crate::winrt::PasswordVault::open().and_then(|v| v.load(&self.vault_resource));
        let Ok(Some((jid, password))) = account else {
            wake.notes.push("vigia: sem conta no cofre".into());
            return wake;
        };
        let (host, port) = self.saved_host(&jid);
        wake.notes.push("vigia: nova tentativa".into());
        match self.start_locked(&jid, &password, &host, port) {
            Ok((notes, messages)) => {
                wake.notes.extend(notes);
                // Retomada depois de a rede voltar: o que chegou com ela fora.
                wake.messages.extend(messages);
            }
            // Logo depois de instalar, o gatilho "app atualizado" e o app que
            // está abrindo registram a tarefa juntos; o Windows recusa um
            // (cota, 0x80070718) e o do app vale. Não é falha.
            Err(e) if e.contains("0x80070718") => {
                wake.notes.push("vigia: registro fica com o app que está abrindo (0x80070718, sem problema)".into())
            }
            Err(e) => wake.notes.push(format!("vigia: não liguei ({e})")),
        }
        wake
    }

    fn saved_host(&self, jid: &str) -> (String, u16) {
        let saved = std::fs::read_to_string(self.file("vigia-host.txt")).unwrap_or_default();
        saved
            .trim()
            .rsplit_once(':')
            .and_then(|(h, p)| Some((h.to_string(), p.parse().ok()?)))
            .unwrap_or_else(|| (jid.split('@').nth(1).unwrap_or_default().to_string(), 5222))
    }

    /// Desliga a vigia desta conta e apaga o estado dela. `last`: não sobrou
    /// vigia de outra conta, então cancela as tarefas (o Windows fecha o
    /// socket). Senão o socket desta conta fecha no próximo despertar dela
    /// (`handle` não acha mais o servidor salvo e não devolve ao Windows).
    pub fn stop(&self, last: bool) {
        if last {
            if let Some(task) = self.stored_task() {
                let _ = crate::background::unregister_task(task, true);
            }
            self.unregister_retries();
            for f in ["vigia-task.txt", "vigia-build.txt"] {
                let _ = std::fs::remove_file(self.shared(f));
            }
        }
        for f in ["vigia-host.txt", "vigia-inbox.txt", "vigia-inbox.novo", "vigia-salas-dentro.txt", "vigia-status-enviado.txt"] {
            let _ = std::fs::remove_file(self.file(f));
        }
    }

    /// A vigia desta conta foi ligada (e não desligada depois)?
    pub fn is_on(&self) -> bool {
        self.file("vigia-host.txt").exists()
    }

    fn stored_task(&self) -> Option<GUID> {
        let text = std::fs::read_to_string(self.shared("vigia-task.txt")).ok()?;
        let id = GUID::from_u128(u128::from_str_radix(text.trim(), 16).ok()?);
        crate::background::is_task_registered(id).unwrap_or(false).then_some(id)
    }

    /// Entra: retoma a sessão anterior se der (XEP-0198), senão do zero.
    /// Devolve as notas e as mensagens que o servidor reenviou na retomada.
    fn login(&self, jid: &str, password: &str, host: &str, port: u16, task: GUID) -> Result<(Vec<String>, Vec<Message>), String> {
        let (user, domain) = jid.split_once('@').ok_or("endereço sem @")?;
        let cfg = Config {
            username: user.to_string(),
            domain: domain.to_string(),
            password: password.to_string(),
            host: host.to_string(),
            port,
            resource: self.resource.to_string(),
        };
        let mut inbox = Inbox::load(self.file("vigia-inbox.txt"));
        inbox.rooms = self.rooms();
        let mut notes = Vec::new();
        let previous = inbox.sm.clone().filter(|sm| self.resume && unix_now().saturating_sub(sm.when) < RESUME_WITHIN);
        if let Some(sm) = previous {
            let mut steps = Vec::new();
            match resume_session(&cfg, task, &sm.id, sm.h, &mut steps) {
                Ok((socket, leftover)) => {
                    // A sobra da conexão anterior ficou sem contar: o servidor reenvia.
                    inbox.reset_stream();
                    let batch = inbox.feed(leftover.as_bytes());
                    let _ = inbox.save();
                    for reply in &batch.replies {
                        let _ = socket.write_bytes(reply.as_bytes(), TIMEOUT);
                    }
                    let mut ka = self.keepalive();
                    ka.connected(unix_now());
                    self.save_keepalive(&ka);
                    notes.extend(steps.into_iter().filter(|s| s.starts_with("TCP") || s.starts_with("login")));
                    notes.push(format!(
                        "sessão retomada (XEP-0198), sem entrar de novo nas salas; {} mensagem(ns) reenviada(s) já aqui",
                        batch.messages.len()
                    ));
                    // As salas e o status só mudam se o app trocou alguma coisa.
                    self.sync_status(&socket, &mut notes);
                    self.sync_rooms(&socket, &mut notes);
                    let refused = hand_over(&socket, &self.socket_id).map_err(|e| format!("entregar ao Windows: {e}"))?;
                    notes.extend(refused);
                    return Ok((notes, batch.messages));
                }
                Err(e) => notes.push(format!("retomada de sessão: {e}; entrando do zero")),
            }
        }
        let w = connect(&cfg, task, self.resume).map_err(|(e, _)| e)?;
        inbox.reset_stream();
        inbox.sm = w.resume_id.clone().map(|id| SmState { id, h: 0, when: unix_now() });
        let batch = inbox.feed(w.leftover.as_bytes());
        let _ = inbox.save();
        let mut ka = self.keepalive();
        ka.connected(unix_now());
        self.save_keepalive(&ka);
        notes.extend(w.steps);
        // Conexão nova: o status escolhido no app e as salas, de novo.
        let _ = std::fs::remove_file(self.file("vigia-salas-dentro.txt"));
        let _ = std::fs::remove_file(self.file("vigia-status-enviado.txt"));
        self.sync_status(&w.socket, &mut notes);
        self.sync_rooms(&w.socket, &mut notes);
        let refused = hand_over(&w.socket, &self.socket_id).map_err(|e| format!("entregar ao Windows: {e}"))?;
        notes.push(refused.unwrap_or_else(|| "keepalive do Windows: 15 min".into()));
        notes.push(format!("espaço em branco a cada {} s", ka.interval));
        notes.push(format!("vigia {} com o Windows", w.jid));
        Ok((notes, batch.messages))
    }

    /// Sonda a retomada de sessão do servidor desta conta uma vez (o resultado
    /// fica em `vigia-retomada.txt`; uma falha tenta de novo no dia seguinte).
    /// `None`: já sondado.
    pub fn probe_resume_once(&self, jid: &str, password: &str, host: &str, port: u16) -> Option<String> {
        let path = self.file("vigia-retomada.txt");
        let now = unix_now();
        if let Ok(text) = std::fs::read_to_string(&path) {
            let (when, ok) = text.split_once(' ').map_or((0, false), |(w, r)| (w.parse().unwrap_or(0), r.starts_with("ok")));
            if ok || now.saturating_sub(when) < 86_400 {
                return None;
            }
        }
        let (user, domain) = jid.split_once('@')?;
        let cfg = Config {
            username: user.to_string(),
            domain: domain.to_string(),
            password: password.to_string(),
            host: host.to_string(),
            port,
            resource: "RedstoneChat-teste".into(),
        };
        let result = probe_resume(&cfg);
        let line = match &result {
            Ok(r) => format!("{now} ok {r}"),
            Err(e) => format!("{now} falhou {e}"),
        };
        let _ = std::fs::write(&path, line);
        Some(match result {
            Ok(r) => r,
            Err(e) => format!("retomada de sessão: a sondagem falhou ({e}); tenta de novo amanhã"),
        })
    }

    /// Um despertar da vigia (já filtrado pelo `socket_id`). Lê, responde,
    /// mantém viva e, se a conexão caiu, entra de novo com a conta do cofre.
    pub fn handle(&self, reason: crate::background::Reason, socket: Option<StreamSocket>) -> Wake {
        use crate::background::{Reason, E_TIMEOUT};
        let mut wake = Wake { messages: Vec::new(), notes: Vec::new() };
        let lock = socket_busy(&self.socket_id);
        let _busy = match lock.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                // O outro despertar lê o que chegou e devolve o socket ao Windows.
                wake.notes.push("vigia: outro despertar já está lendo".into());
                return wake;
            }
        };
        // Conta removida (ou vigia desligada) com a de outra conta ainda de pé:
        // a tarefa continua, então este socket fecha aqui, sem voltar ao Windows.
        if !self.is_on() {
            if let Some(s) = &socket {
                let _ = s.write_bytes(b"</stream:stream>", TIMEOUT);
            }
            wake.notes.push(format!("vigia: {} desligada, conexão fechada", self.socket_id));
            return wake;
        }
        let socket = match (reason, socket) {
            (Reason::SocketActivity | Reason::KeepAliveTimerExpired, Some(s)) => s,
            _ => {
                self.reconnect("o Windows avisou que a conexão fechou", &mut wake);
                return wake;
            }
        };
        // O Lumia (W10M 1703) ignora o keepalive de 15 min e dispara
        // KeepAliveTimerExpired a cada ~60 s (visto no log). Sem dados para
        // ler (senão seria SocketActivity): não lê nada e só manda o espaço
        // em branco quando o intervalo vence, para o rádio dormir no resto.
        if reason == Reason::KeepAliveTimerExpired {
            let mut ka = self.keepalive();
            let (due, note) = ka.due(unix_now());
            wake.notes.extend(note);
            self.save_keepalive(&ka);
            if !due {
                // Sem ler nada; só o status, se o app trocou (fica para no máximo ~1 min).
                self.sync_status(&socket, &mut wake.notes);
                self.give_back(&socket, &mut wake);
                return wake;
            }
        }
        let wait = if reason == Reason::SocketActivity { Duration::from_secs(2) } else { Duration::from_millis(500) };
        let data = match socket.read_bytes(wait) {
            Ok(d) if d.is_empty() => {
                self.reconnect("o servidor fechou", &mut wake);
                return wake;
            }
            Ok(d) => {
                let (d, note) = read_burst(&socket, d);
                wake.notes.extend(note);
                d
            }
            Err(e) if e.hr == E_TIMEOUT => {
                // Keepalive: um espaço em branco mantém a conexão viva (RFC 6120, 4.6.1).
                if let Err(e) = socket.write_bytes(b" ", TIMEOUT) {
                    self.reconnect(&format!("keepalive: {e}"), &mut wake);
                    return wake;
                }
                self.mark_traffic();
                self.sync_status(&socket, &mut wake.notes);
                self.sync_rooms(&socket, &mut wake.notes);
                self.give_back(&socket, &mut wake);
                return wake;
            }
            Err(e) => {
                // A conexão não se recupera de um erro de leitura (visto no
                // Lumia: 0x80090330, TLS sem conseguir decifrar, repetido a cada
                // minuto por 20 min sem mensagem nenhuma): entra de novo.
                self.reconnect(&format!("erro ao ler ({e})"), &mut wake);
                return wake;
            }
        };
        self.mark_traffic();
        let mut inbox = Inbox::load(self.file("vigia-inbox.txt"));
        inbox.rooms = self.rooms();
        let batch = inbox.feed(&data);
        let _ = inbox.save();
        for reply in &batch.replies {
            let _ = socket.write_bytes(reply.as_bytes(), TIMEOUT);
        }
        wake.notes.push(format!("vigia: {} bytes, {} mensagem(ns)", data.len(), batch.messages.len()));
        wake.messages = batch.messages;
        if batch.closed {
            self.reconnect("o servidor encerrou o stream", &mut wake);
        } else {
            self.sync_status(&socket, &mut wake.notes);
            self.sync_rooms(&socket, &mut wake.notes);
            self.give_back(&socket, &mut wake);
        }
        wake
    }

    /// Salas que a vigia deve acompanhar ("endereço<TAB>apelido<TAB>avisos").
    pub fn set_rooms(&self, rooms: &[WatchedRoom]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let text: String =
            rooms.iter().map(|r| format!("{}\t{}\t{}\t{}\n", r.jid.to_lowercase(), r.nick, r.alerts.as_str(), r.user)).collect();
        std::fs::write(self.file("vigia-salas.txt"), text)
    }

    fn rooms(&self) -> Vec<WatchedRoom> {
        std::fs::read_to_string(self.file("vigia-salas.txt"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut parts = l.split('\t');
                let (jid, nick, alerts) = (parts.next()?, parts.next()?, parts.next()?);
                let user = parts.next().unwrap_or_default().to_string();
                Some(WatchedRoom { jid: jid.to_string(), nick: nick.to_string(), alerts: RoomAlerts::parse(alerts)?, user })
            })
            .filter(|r| !r.jid.is_empty() && !r.nick.is_empty())
            .collect()
    }

    /// Entra nas salas que faltam e sai das que não interessam mais, nesta
    /// conexão (o que já entrou fica em `vigia-salas-dentro.txt`; um login
    /// novo começa do zero). Sem histórico ao entrar: só o que chegar depois.
    fn sync_rooms(&self, socket: &StreamSocket, notes: &mut Vec<String>) {
        let path = self.file("vigia-salas-dentro.txt");
        let mut inside: Vec<(String, String)> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(j, n)| (j.to_string(), n.to_string())))
            .collect();
        let mut wanted: Vec<(String, String)> = self
            .rooms()
            .into_iter()
            .filter(|r| r.alerts != RoomAlerts::None)
            .map(|r| (r.jid, r.nick))
            .collect();
        // A ordem não importa (o app pode gravar as salas em outra ordem).
        inside.sort();
        wanted.sort();
        if inside == wanted {
            return;
        }
        let mut xml = String::new();
        for (jid, nick) in inside.iter().filter(|r| !wanted.contains(r)) {
            xml.push_str(&format!("<presence type='unavailable' to='{}/{}'/>", escape(jid), escape(nick)));
        }
        let mut joined = 0;
        let show = self.presence_payload();
        for (jid, nick) in wanted.iter().filter(|r| !inside.contains(r)) {
            xml.push_str(&format!(
                "<presence to='{}/{}'>{show}<x xmlns='http://jabber.org/protocol/muc'><history maxstanzas='0'/></x></presence>",
                escape(jid),
                escape(nick)
            ));
            joined += 1;
        }
        match socket.write_bytes(xml.as_bytes(), TIMEOUT) {
            Ok(()) => {
                let text: String = wanted.iter().map(|(j, n)| format!("{j}\t{n}\n")).collect();
                let _ = std::fs::write(&path, text);
                notes.push(format!("vigia: salas acompanhadas: {} (entrou em {joined})", wanted.len()));
            }
            Err(e) => notes.push(format!("vigia: não entrei nas salas ({e})")),
        }
    }

    /// Status que a vigia anuncia: o mesmo escolhido no app ("" = disponível,
    /// "away", "dnd", "xa"). Sem isso a vigia ficava "disponível" e o Gajim e
    /// o Conversations mostravam esse, não o "ausente" do app.
    pub fn set_show(&self, show: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.file("vigia-status.txt"), valid_show(show))
    }

    fn show(&self) -> String {
        valid_show(std::fs::read_to_string(self.file("vigia-status.txt")).unwrap_or_default().trim()).to_string()
    }

    /// Mensagem de status escolhida no app ("" = nenhuma), a mesma que a
    /// conexão principal manda.
    pub fn set_status_text(&self, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.file("vigia-status-texto.txt"), clean_status_text(text))
    }

    fn status_text(&self) -> String {
        clean_status_text(&std::fs::read_to_string(self.file("vigia-status-texto.txt")).unwrap_or_default())
    }

    /// `<show>` e `<status>` da presença da vigia.
    fn presence_payload(&self) -> String {
        let text = self.status_text();
        let status = if text.is_empty() { String::new() } else { format!("<status>{}</status>", escape(&text)) };
        show_element(&self.show()) + &status
    }

    /// Manda o status de novo se o app trocou desde o último envio (para a
    /// conta e para as salas em que a vigia está).
    fn sync_status(&self, socket: &StreamSocket, notes: &mut Vec<String>) {
        let show = self.show();
        let text = self.status_text();
        // O que foi mandado por último: status e mensagem (linhas antigas só
        // com o status continuam valendo como "sem mensagem").
        let current = if text.is_empty() { show.clone() } else { format!("{show}
{text}") };
        let sent_path = self.file("vigia-status-enviado.txt");
        let sent = std::fs::read_to_string(&sent_path).ok();
        if sent.as_deref().map(str::trim_end) == Some(current.as_str()) || (sent.is_none() && current.is_empty()) {
            if sent.is_none() {
                let _ = std::fs::write(&sent_path, "");
            }
            return;
        }
        let element = self.presence_payload();
        let mut xml = format!("<presence><priority>0</priority>{element}</presence>");
        let inside = std::fs::read_to_string(self.file("vigia-salas-dentro.txt")).unwrap_or_default();
        for (jid, nick) in inside.lines().filter_map(|l| l.split_once('\t')) {
            xml.push_str(&format!("<presence to='{}/{}'>{element}</presence>", escape(jid), escape(nick)));
        }
        match socket.write_bytes(xml.as_bytes(), TIMEOUT) {
            Ok(()) => {
                let _ = std::fs::write(&sent_path, &current);
                let with_text = if text.is_empty() { "" } else { " com mensagem" };
                notes.push(format!("vigia: status {}{with_text}", if show.is_empty() { "disponível" } else { show.as_str() }));
            }
            Err(e) => notes.push(format!("vigia: não mandei o status ({e})")),
        }
    }

    fn keepalive(&self) -> KeepAlive {
        KeepAlive::parse(&std::fs::read_to_string(self.file("vigia-keepalive.txt")).unwrap_or_default())
    }

    fn save_keepalive(&self, ka: &KeepAlive) {
        let _ = std::fs::write(self.file("vigia-keepalive.txt"), ka.text());
    }

    /// Houve tráfego agora (conta como keepalive para a rede).
    fn mark_traffic(&self) {
        let mut ka = self.keepalive();
        ka.last = unix_now();
        self.save_keepalive(&ka);
    }

    fn give_back(&self, socket: &StreamSocket, wake: &mut Wake) {
        match hand_over(socket, &self.socket_id) {
            Ok(None) => {}
            Ok(Some(note)) => wake.notes.push(note),
            Err(e) => wake.notes.push(format!("vigia: erro ao devolver o socket ({e})")),
        }
    }

    /// Entra de novo, no mesmo despertar, com a tarefa já registrada (não
    /// recomeça o registro: isso cancelaria a própria tarefa em execução).
    fn reconnect(&self, why: &str, wake: &mut Wake) {
        wake.notes.push(format!("vigia: conexão caiu ({why}); entrando de novo"));
        let mut ka = self.keepalive();
        wake.notes.extend(ka.dropped(unix_now()));
        ka.since = 0; // não conta a mesma queda duas vezes se o login falhar
        self.save_keepalive(&ka);
        let account = crate::winrt::PasswordVault::open().and_then(|v| v.load(&self.vault_resource));
        let (Ok(Some((jid, password))), Some(task)) = (account, self.stored_task()) else {
            wake.notes.push("vigia: sem conta ou sem tarefa; abra o app".into());
            return;
        };
        let (host, port) = self.saved_host(&jid);
        match self.login(&jid, &password, &host, port, task) {
            Ok((notes, messages)) => {
                wake.notes.extend(notes);
                wake.messages.extend(messages);
            }
            // Logo depois da queda a rede às vezes ainda está dormindo e o TCP
            // falha na hora (0x800005B4, 0x80072AF9). Antes a vigia só voltava
            // no gatilho de 15 min; agora tenta mais uma vez neste despertar.
            Err(e) if e.contains("ConnectAsync") => {
                wake.notes.push(format!("vigia: não consegui entrar ({e}); tento de novo em 8 s"));
                std::thread::sleep(Duration::from_secs(8));
                match self.login(&jid, &password, &host, port, task) {
                    Ok((notes, messages)) => {
                        wake.notes.extend(notes);
                        wake.messages.extend(messages);
                    }
                    Err(e) => wake.notes.push(format!("vigia: não consegui entrar de novo ({e})")),
                }
            }
            Err(e) => wake.notes.push(format!("vigia: não consegui entrar de novo ({e})")),
        }
    }
}

/// Identifica a versão instalada do app pela data do executável.
fn build_stamp() -> String {
    std::env::current_exe()
        .and_then(std::fs::metadata)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::element_text;
    use super::{Inbox, Message, OMEMO_NOTICE, SUBSCRIBE_NOTICE};

    fn inbox() -> Inbox {
        Inbox { path: std::env::temp_dir().join("watcher-test-inbox.txt"), pending: Vec::new(), seen: Vec::new(), rooms: Vec::new(), sm: None }
    }

    #[test]
    fn room_messages_follow_the_alerts() {
        use super::{RoomAlerts, WatchedRoom};
        let mut ib = inbox();
        ib.rooms = vec![
            WatchedRoom { jid: "sala@muc.x.org".into(), nick: "Ed".into(), alerts: RoomAlerts::Mentions, user: "edd".into() },
            WatchedRoom { jid: "geral@muc.x.org".into(), nick: "Ed".into(), alerts: RoomAlerts::All, user: "edd".into() },
        ];
        let msg = |room: &str, nick: &str, id: &str, body: &str, extra: &str| {
            format!("<message type='groupchat' from='{room}/{nick}' id='{id}'><body>{body}</body>{extra}</message>")
        };
        // Sem citar: nada. Citando (sem diferença de maiúsculas): avisa, com quem falou.
        assert!(ib.feed(msg("sala@muc.x.org", "Ana", "1", "bom dia", "").as_bytes()).messages.is_empty());
        let batch = ib.feed(msg("sala@muc.x.org", "Ana", "2", "oi ed, tudo bem?", "").as_bytes());
        assert_eq!(batch.messages, vec![Message { from: "sala@muc.x.org".into(), body: "Ana: oi ed, tudo bem?".into() }]);
        // Sala "todas": avisa sem citar; a nossa própria e o histórico não.
        assert_eq!(ib.feed(msg("geral@muc.x.org", "Bia", "3", "olá", "").as_bytes()).messages.len(), 1);
        assert!(ib.feed(msg("geral@muc.x.org", "Ed", "4", "minha", "").as_bytes()).messages.is_empty());
        let old = msg("geral@muc.x.org", "Bia", "5", "antiga", "<delay xmlns='urn:xmpp:delay' stamp='2026-01-01T00:00:00Z'/>");
        assert!(ib.feed(old.as_bytes()).messages.is_empty());
        // Nome de exibição como apelido: vale a primeira palavra e o usuário da conta.
        assert!(super::mentions("oi Ana!", "Ana Silva", "anasilva"));
        assert!(super::mentions("@anasilva olha", "Ana Silva", "anasilva"));
        assert!(!super::mentions("bom dia a todos", "Ana Silva", "anasilva"));
        let edd = msg("sala@muc.x.org", "Ana", "7", "edd, viu?", "");
        assert_eq!(ib.feed(edd.as_bytes()).messages.len(), 1);
        // Sala que não acompanhamos: nada.
        assert!(ib.feed(msg("outra@muc.x.org", "Ana", "6", "ed", "").as_bytes()).messages.is_empty());
    }

    #[test]
    fn keepalive_adapts_to_the_network() {
        use super::{KeepAlive, KA_MIN, KA_START};
        let mut ka = KeepAlive::parse("");
        assert_eq!(ka.interval, KA_START);
        ka.connected(1000);
        assert!(!ka.due(1000 + KA_START - 1).0);
        assert!(ka.due(1000 + KA_START).0);
        ka.last = 1000 + KA_START;
        // Caiu 150 s depois do último tráfego, com 6 min de conexão: diminui.
        ka.dropped(ka.last + 150).unwrap();
        assert_eq!(ka.interval, 120);
        // Queda depois de horas de pé: não mexe.
        ka.connected(10_000);
        ka.last = 10_000 + 3 * 3600;
        ka.dropped(ka.last + 10).unwrap();
        assert_eq!(ka.interval, 120);
        // Nunca abaixo do mínimo.
        ka.connected(50_000);
        ka.dropped(50_010).unwrap();
        assert_eq!(ka.interval, KA_MIN);
        // Uma hora estável: aumenta 1 min.
        ka.connected(60_000);
        ka.last = 60_000 + 3600;
        let (due, note) = ka.due(60_000 + 3600 + KA_MIN);
        assert!(due && note.is_some());
        assert_eq!(ka.interval, KA_MIN + 60);
        assert_eq!(KeepAlive::parse(&ka.text()), ka);
    }

    #[test]
    fn message_split_across_wakeups() {
        let mut ib = inbox();
        let xml = "<message type='chat' from='ana@x.org/gajim' id='m1'><body>olá, ação ✓</body></message>";
        let (a, b) = xml.as_bytes().split_at(xml.find('ç').unwrap() + 1); // corta no meio do "ç"
        assert!(ib.feed(a).messages.is_empty());
        let batch = ib.feed(b);
        assert_eq!(batch.messages, vec![Message { from: "ana@x.org".into(), body: "olá, ação ✓".into() }]);
        assert!(ib.pending.is_empty());
    }

    #[test]
    fn skips_duplicates_states_and_sent_carbons() {
        let mut ib = inbox();
        let sticker = "<message type='chat' from='a@x/r' id='s1'><body>https://up.x/a.png</body><x xmlns='jabber:x:oob'><url>https://up.x/a.png</url></x><sticker xmlns='urn:xmpp:stickers:0'/></message>";
        assert_eq!(super::parse_message(sticker).unwrap().1.body, super::STICKER_NOTICE);
        let msg = "<message type='chat' from='a@x/r' id='m1'><body>oi</body></message>";
        assert_eq!(ib.feed(msg.as_bytes()).messages.len(), 1);
        assert_eq!(ib.feed(msg.as_bytes()).messages.len(), 0, "repetida");
        let typing = "<message type='chat' from='a@x/r' id='m2'><composing xmlns='http://jabber.org/protocol/chatstates'/></message>";
        assert!(ib.feed(typing.as_bytes()).messages.is_empty());
        let sent = "<message from='eu@y' to='eu@y/vigia'><sent xmlns='urn:xmpp:carbons:2'><forwarded xmlns='urn:xmpp:forward:0'>\
                    <message from='eu@y/gajim' to='a@x' id='m3'><body>enviada</body></message></forwarded></sent></message>";
        assert!(ib.feed(sent.as_bytes()).messages.is_empty());
    }

    #[test]
    fn unwraps_received_carbon_and_omemo() {
        let mut ib = inbox();
        let carbon = "<message from='eu@y' to='eu@y/vigia'><received xmlns='urn:xmpp:carbons:2'><forwarded xmlns='urn:xmpp:forward:0'>\
                      <message from='b@z/m' to='eu@y/gajim' type='chat' id='c1'><body>para o gajim</body></message></forwarded></received></message>";
        assert_eq!(ib.feed(carbon.as_bytes()).messages, vec![Message { from: "b@z".into(), body: "para o gajim".into() }]);
        let omemo = "<message from='c@z/m' type='chat' id='o1'><encrypted xmlns='eu.siacs.conversations.axolotl'/><body>[This message is OMEMO encrypted]</body></message>";
        assert_eq!(ib.feed(omemo.as_bytes()).messages[0].body, OMEMO_NOTICE);
    }

    #[test]
    fn subscription_request_once_per_person() {
        let mut ib = inbox();
        let sub = "<presence from='Isa@x.org' to='eu@y' type='subscribe' id='s1'/>";
        assert_eq!(ib.feed(sub.as_bytes()).messages, vec![Message { from: "isa@x.org".into(), body: SUBSCRIBE_NOTICE.into() }]);
        assert!(ib.feed(sub.as_bytes()).messages.is_empty(), "reenviado na reconexão");
        assert!(ib.feed(b"<presence from='b@x/r'/>").messages.is_empty());
    }

    #[test]
    fn answers_pings_and_unknown_queries() {
        let mut ib = inbox();
        let batch = ib.feed(b"<iq type='get' id='p1' from='x.org'><ping xmlns='urn:xmpp:ping'/></iq><iq type='get' id='d1' from='x.org'><query xmlns='http://jabber.org/protocol/disco#info'/></iq>");
        assert_eq!(batch.replies[0], "<iq type='result' id='p1' to='x.org'/>");
        assert!(batch.replies[1].contains("service-unavailable") && batch.replies[1].contains("id='d1'"));
        assert!(ib.feed(b"</stream:stream>").closed);
    }

    #[test]
    fn state_survives_a_new_process() {
        let mut ib = inbox();
        ib.feed(b"<message type='chat' from='a@x' id='m9'><body>x</body></message><message type='chat' fr");
        ib.save().unwrap();
        let mut again = Inbox::load(ib.path.clone());
        assert_eq!(again.feed(b"om='a@x' id='m9'><body>x</body></message>").messages.len(), 0, "m9 já vista");
        let _ = std::fs::remove_file(&ib.path);
    }

    #[test]
    fn counts_stanzas_and_answers_the_server() {
        // Arquivo próprio: os testes rodam juntos e o de `inbox()` é compartilhado.
        let mut ib = inbox();
        ib.path = std::env::temp_dir().join("watcher-test-sm.txt");
        // Sem sessão retomável: nada conta, nada responde.
        assert!(ib.feed(b"<r xmlns='urn:xmpp:sm:3'/>").replies.is_empty());
        ib.sm = Some(super::SmState { id: "s1".into(), h: 0, when: 0 });
        let batch = ib.feed(
            b"<presence from='sala@x/ana'/><message type='chat' from='a@x' id='m1'><body>oi</body></message>\
              <iq type='get' id='p1' from='x'><ping xmlns='urn:xmpp:ping'/></iq><a xmlns='urn:xmpp:sm:3' h='3'/>\
              <r xmlns='urn:xmpp:sm:3'/><presence from='sala@x/bia'/><r xmlns='urn:xmpp:sm:3'/><mess",
        );
        // As respostas saem com o h de cada momento; <a/> e <r/> não contam.
        assert_eq!(batch.replies.len(), 3);
        assert_eq!(batch.replies[1], "<a xmlns='urn:xmpp:sm:3' h='3'/>");
        assert_eq!(batch.replies[2], "<a xmlns='urn:xmpp:sm:3' h='4'/>");
        // A stanza cortada só conta quando chega inteira, mesmo num processo novo.
        ib.save().unwrap();
        let mut again = Inbox::load(ib.path.clone());
        assert_eq!(again.sm.as_ref().map(|s| s.h), Some(4));
        again.feed(b"age type='chat' from='b@x' id='m2'><body>x</body></message>");
        assert_eq!(again.sm.as_ref().map(|s| s.h), Some(5));
        let _ = std::fs::remove_file(&ib.path);
    }

    #[test]
    fn finds_the_end_of_a_tag() {
        assert_eq!(super::tag_end("x<resumed xmlns='a' h='2'/><message", "<resumed"), Some(27));
        assert_eq!(super::tag_end("<failed xmlns='a'><item-not-found/></failed>z", "<failed"), Some(44));
        assert_eq!(super::tag_end("<failed xmlns='a'><item", "<failed"), None);
        assert_eq!(super::tag_end("<enabled", "<enabled"), None);
    }

    #[test]
    fn reads_element_text() {
        let xml = "<iq type='result' id='bind1'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'><jid>a@b/c</jid></bind></iq>";
        assert_eq!(element_text(xml, "jid").as_deref(), Some("a@b/c"));
        assert_eq!(element_text("<success xmlns='x'/>", "success").as_deref(), Some(""));
        assert_eq!(element_text("<challenge xmlns='x'>abc=</challenge>", "challenge").as_deref(), Some("abc="));
    }
}
