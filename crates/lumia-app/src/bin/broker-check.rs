// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! S1 e S2: o "socket broker" do Windows 10 Mobile funciona no Lumia, e com TLS?
//!
//! Três conexões com o servidor de teste do PC (experiments/socket-broker):
//! - **TCP** (S1, porta 5299): sem criptografia;
//! - **TLS rustls** (S2, porta 5298): o TLS roda no app, com as chaves na
//!   memória do processo; o broker só vê bytes cifrados;
//! - **TLS Windows** (S2, porta 5298): `UpgradeToSslAsync`, o TLS do sistema.
//!
//! Cada uma pede acesso a tarefas de fundo, usa a mesma tarefa
//! (SocketActivityTrigger, dentro do app), manda "OLA" e entrega o socket ao
//! Windows. A cada linha do PC, o Windows acorda o app em OnBackgroundActivated
//! (aberto, pausado ou fechado): o app lê, notifica, responde "recebi (tipo)"
//! e devolve o socket. Tudo vai para broker-check.log e aparece na tela.

#![windows_subsystem = "windows"]

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lumia_app::background::{self, Activation, Reason, StreamSocket};
use lumia_app::winrt::{self, ComPtr, Ptr, GUID};
use lumia_app::{notify, watcher, xaml};

const DEFAULT_HOST: &str = "10.0.0.14";
const PORT_TCP: u16 = 5299;
const PORT_TLS: u16 = 5298;
const TASK_NAME: &str = "broker-check";
const TIMEOUT: Duration = Duration::from_secs(10);

/// Ids dos sockets no broker (dizem qual conexão acordou o app).
const ID_TCP: &str = "teste-pc";
const ID_RUSTLS: &str = "tls-rustls";
const ID_WINDOWS: &str = "tls-windows";
const ID_XMPP: &str = "xmpp-vigia";

/// CA de teste do S2 (só o certificado público; gerado em experiments/socket-broker/certs).
static TEST_CA_DER: &[u8] = include_bytes!("../../../../experiments/socket-broker/certs/ca.der");

/// Estado do TLS do rustls: vive só na memória deste processo. Se o Windows
/// iniciar o app do zero para entregar dados, ele não existe mais.
static RUSTLS: Mutex<Option<rustls::ClientConnection>> = Mutex::new(None);

const PAGE: &str = r##"
<Grid xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
      xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
      RequestedTheme="Dark" Background="#000000" Padding="12,8,12,8">
  <Grid.RowDefinitions>
    <RowDefinition Height="Auto"/>
    <RowDefinition Height="Auto"/>
    <RowDefinition Height="Auto"/>
    <RowDefinition Height="*"/>
  </Grid.RowDefinitions>
  <TextBlock Text="Broker Check (S1 a S3a)" FontSize="24" FontWeight="Light" Foreground="White"/>
  <StackPanel Grid.Row="1" Margin="0,8,0,8">
    <TextBox x:Name="Host" InputScope="Url" PlaceholderText="IP do PC (S1/S2) ou servidor XMPP (S3a)"/>
    <TextBox x:Name="Jid" Margin="0,6,0,0" InputScope="EmailSmtpAddress" IsSpellCheckEnabled="False"
             IsTextPredictionEnabled="False" PlaceholderText="conta XMPP (S3a), ex.: voce@xmpp.social.br"/>
    <PasswordBox x:Name="Password" Margin="0,6,0,0" PlaceholderText="senha (S3a; não é guardada)"/>
  </StackPanel>
  <StackPanel Grid.Row="2" Margin="0,0,0,8">
    <StackPanel Orientation="Horizontal">
      <Button x:Name="Tcp" Content="TCP" Margin="0,0,8,0" AllowFocusOnInteraction="False"/>
      <Button x:Name="Rustls" Content="TLS rustls" Margin="0,0,8,0" AllowFocusOnInteraction="False"/>
      <Button x:Name="WinTls" Content="TLS Windows" AllowFocusOnInteraction="False"/>
    </StackPanel>
    <Button x:Name="Vigia" Content="Vigia XMPP (S3a)" Background="#A4122C" Foreground="White" Margin="0,6,0,0"
            HorizontalAlignment="Stretch" AllowFocusOnInteraction="False"/>
  </StackPanel>
  <ScrollViewer x:Name="Scroll" Grid.Row="3" VerticalScrollBarVisibility="Auto">
    <TextBlock x:Name="Log" TextWrapping="Wrap" FontSize="13" Foreground="#CCCCCC"/>
  </ScrollViewer>
</Grid>
"##;

thread_local! {
    static UI: std::cell::RefCell<Option<(ComPtr, ComPtr, ComPtr)>> = const { std::cell::RefCell::new(None) };
    /// Campos da conta do S3a: (JID, senha).
    static ACCOUNT: std::cell::RefCell<Option<(ComPtr, ComPtr)>> = const { std::cell::RefCell::new(None) };
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC: {info}"))));
    log("broker-check iniciado (processo novo)");
    // Antes do start: o Windows pode abrir o app direto em segundo plano.
    xaml::on_background_activated(on_background);
    if let Err(e) = winrt::init_apartment().and_then(|()| xaml::start(on_launched)) {
        log(&format!("ERRO fatal: {e}"));
        std::process::exit(1);
    }
}

fn on_launched() -> winrt::Result<()> {
    let root = xaml::load(PAGE)?;
    xaml::show(&root)?;
    let _ = xaml::keep_in_visible_area(&root);
    let host = xaml::find(&root, "Host")?;
    xaml::set_text_box_text(&host, DEFAULT_HOST)?;
    xaml::on_click(&xaml::find(&root, "Tcp")?, || start(Kind::Tcp))?;
    xaml::on_click(&xaml::find(&root, "Rustls")?, || start(Kind::Rustls))?;
    xaml::on_click(&xaml::find(&root, "WinTls")?, || start(Kind::WindowsTls))?;
    xaml::on_click(&xaml::find(&root, "Vigia")?, start_watcher)?;
    let (jid, password) = (xaml::find(&root, "Jid")?, xaml::find(&root, "Password")?);
    ACCOUNT.with(|a| *a.borrow_mut() = Some((jid, password)));
    let (log_box, scroll) = (xaml::find(&root, "Log")?, xaml::find(&root, "Scroll")?);
    UI.with(|u| *u.borrow_mut() = Some((host, log_box, scroll)));
    show_log();
    xaml::start_timer(Duration::from_secs(1), |_| show_log())?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Tcp,
    Rustls,
    WindowsTls,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Tcp => ID_TCP,
            Kind::Rustls => ID_RUSTLS,
            Kind::WindowsTls => ID_WINDOWS,
        }
    }
}

/// Cofre do Windows (deste app) e arquivos da vigia.
const VAULT_RESOURCE: &str = "broker-check-vigia";

fn host_file() -> std::path::PathBuf {
    std::env::temp_dir().join("vigia-host.txt")
}

fn inbox_file() -> std::path::PathBuf {
    std::env::temp_dir().join("vigia-inbox.txt")
}

/// S3a/S3b: login XMPP completo sobre o StreamSocket com o TLS do Windows, e a
/// conexão entregue ao broker. Campo de servidor vazio (ou um IP do PC):
/// conecta no próprio domínio da conta. Com o login aceito, a conta vai para
/// o cofre do Windows (para a vigia reconectar sozinha) e o servidor para um arquivo.
fn start_watcher() {
    let fields = ACCOUNT.with(|a| {
        a.borrow().as_ref().map(|(j, p)| {
            (xaml::text_box_text(j).unwrap_or_default(), xaml::password_box_text(p).unwrap_or_default())
        })
    });
    let host_field = UI.with(|u| u.borrow().as_ref().and_then(|(h, _, _)| xaml::text_box_text(h).ok())).unwrap_or_default();
    let Some((jid, password)) = fields else { return };
    let jid = jid.trim().to_lowercase();
    if !jid.contains('@') || password.is_empty() {
        log("vigia: digite a conta completa (voce@servidor) e a senha");
        return show_log();
    }
    let host = host_field.trim();
    let host = if host.is_empty() || host.starts_with("192.168.") || host.starts_with("10.") { String::new() } else { host.to_string() };
    let task = match task_id() {
        Ok(t) => t,
        Err(e) => return log(&format!("vigia: tarefa: {e}")),
    };
    if login_watcher(&jid, &password, &host, task) {
        if let Err(e) = winrt::PasswordVault::open().and_then(|v| v.save(VAULT_RESOURCE, &jid, &password)) {
            log(&format!("vigia: cofre: {e}"));
        }
        let _ = std::fs::write(host_file(), &host);
    }
    show_log();
}

/// Login da vigia e entrega ao broker. `host` vazio: o domínio da conta.
fn login_watcher(jid: &str, password: &str, host: &str, task: GUID) -> bool {
    let Some((user, domain)) = jid.split_once('@') else { return false };
    let host = if host.is_empty() { domain } else { host };
    log(&format!("vigia: entrando como {jid} via {host}:5222..."));
    let cfg = watcher::Config {
        username: user.to_string(),
        domain: domain.to_string(),
        password: password.to_string(),
        host: host.to_string(),
        port: 5222,
        resource: "BrokerCheck-vigia".into(),
    };
    match watcher::connect(&cfg, task, false) {
        Ok(w) => {
            for s in &w.steps {
                log(&format!("vigia: {s}"));
            }
            // Conexão nova: a sobra de stanza da anterior não vale mais.
            let mut inbox = watcher::Inbox::load(inbox_file());
            inbox.reset_stream();
            let _ = inbox.save();
            match w.socket.transfer_ownership(ID_XMPP) {
                Ok(()) => {
                    log(&format!("PRONTO: vigia {} entregue ao Windows.", w.jid));
                    true
                }
                Err(e) => {
                    log(&format!("ERRO: entregar a vigia ao Windows: {e}"));
                    false
                }
            }
        }
        Err((e, steps)) => {
            for s in &steps {
                log(&format!("vigia: {s}"));
            }
            log(&format!("ERRO (vigia): {e}"));
            false
        }
    }
}

/// A conexão da vigia caiu: entra de novo com a conta do cofre (em segundo
/// plano, no mesmo despertar). Usa a tarefa já registrada; não recomeça o
/// registro aqui, porque isso cancelaria a própria tarefa em execução.
fn reconnect_watcher(why: &str) {
    log(&format!("vigia: conexão caiu ({why}); reconectando..."));
    let account = winrt::PasswordVault::open().and_then(|v| v.load(VAULT_RESOURCE));
    let Ok(Some((jid, password))) = account else {
        log("vigia: sem conta no cofre; abra o app e toque em Vigia XMPP");
        return;
    };
    let Some(task) = stored_task() else {
        log("vigia: tarefa não registrada; abra o app e toque em Vigia XMPP");
        let _ = notify::show_toast("RedstoneChat (vigia)", "Desconectada. Abra o app para ligar de novo.");
        return;
    };
    let host = std::fs::read_to_string(host_file()).unwrap_or_default();
    if !login_watcher(&jid, &password, host.trim(), task) {
        let _ = notify::show_toast("RedstoneChat (vigia)", "Desconectada e não consegui entrar de novo. Abra o app.");
    }
}

/// S3b em segundo plano: stanzas que chegaram para a vigia.
fn handle_xmpp(socket: &StreamSocket, wait: Duration) {
    let data = match socket.read_bytes(wait) {
        Ok(d) if d.is_empty() => return reconnect_watcher("o servidor fechou"),
        Ok(d) => d,
        Err(e) if e.hr == background::E_TIMEOUT => {
            // Nada chegou: é o keepalive. Um espaço em branco mantém a
            // conexão viva no servidor e no roteador (RFC 6120, 4.6.1).
            if let Err(e) = socket.write_bytes(b" ", TIMEOUT) {
                return reconnect_watcher(&format!("keepalive: {e}"));
            }
            log("vigia: keepalive");
            give_back(ID_XMPP, socket);
            return;
        }
        Err(e) => {
            log(&format!("vigia: ERRO ao ler ({e}); socket devolvido"));
            give_back(ID_XMPP, socket);
            return;
        }
    };
    let mut inbox = watcher::Inbox::load(inbox_file());
    let batch = inbox.feed(&data);
    if let Err(e) = inbox.save() {
        log(&format!("vigia: estado: {e}"));
    }
    log(&format!(
        "vigia: {} bytes, {} mensagem(ns), {} resposta(s)",
        data.len(),
        batch.messages.len(),
        batch.replies.len()
    ));
    for reply in &batch.replies {
        let _ = socket.write_bytes(reply.as_bytes(), TIMEOUT);
    }
    for m in &batch.messages {
        log(&format!("vigia: mensagem de {}", m.from));
        if let Err(e) = notify::show_toast(&m.from, &m.body) {
            log(&format!("toast: {e}"));
        }
        let _ = notify::update_tile(&m.from, &m.body, 1);
    }
    if batch.closed {
        return reconnect_watcher("o servidor encerrou o stream");
    }
    give_back(ID_XMPP, socket);
}

fn start(kind: Kind) {
    let host = UI.with(|u| u.borrow().as_ref().and_then(|(h, _, _)| xaml::text_box_text(h).ok())).unwrap_or_default();
    match connect(kind, host.trim()) {
        Ok(()) => log(&format!("PRONTO ({kind:?}): socket entregue ao Windows. Pode sair do app ou fechá-lo.")),
        Err(e) => log(&format!("ERRO ({kind:?}): {e}")),
    }
    show_log();
}

fn connect(kind: Kind, host: &str) -> Result<(), String> {
    let task = task_id().map_err(|e| e.to_string())?;
    let socket = StreamSocket::new().map_err(|e| e.to_string())?;
    socket.enable_transfer_ownership(task).map_err(|e| e.to_string())?;
    let port = if matches!(kind, Kind::Tcp) { PORT_TCP } else { PORT_TLS };
    log(&format!("{kind:?}: conectando em {host}:{port}..."));
    socket.connect(host, port, TIMEOUT).map_err(|e| e.to_string())?;
    match kind {
        Kind::Tcp => socket.write_text("OLA do Lumia (TCP)\n", TIMEOUT).map_err(|e| e.to_string())?,
        Kind::WindowsTls => {
            socket.upgrade_to_tls(host, true, TIMEOUT).map_err(|e| format!("TLS do Windows: {e}"))?;
            log("TLS Windows: handshake ok");
            socket.write_text("OLA do Lumia (TLS Windows)\n", TIMEOUT).map_err(|e| e.to_string())?;
        }
        Kind::Rustls => {
            let mut conn = rustls_handshake(&socket, host)?;
            log(&format!(
                "TLS rustls: handshake ok ({:?}, {:?})",
                conn.protocol_version(),
                conn.negotiated_cipher_suite().map(|s| s.suite())
            ));
            rustls_send(&socket, &mut conn, "OLA do Lumia (TLS rustls)\n")?;
            *RUSTLS.lock().map_err(|_| "estado do rustls travado")? = Some(conn);
        }
    }
    socket.transfer_ownership(kind.id()).map_err(|e| e.to_string())?;
    Ok(())
}

static TASK: std::sync::OnceLock<GUID> = std::sync::OnceLock::new();

fn task_file() -> std::path::PathBuf {
    std::env::temp_dir().join("broker-task.txt")
}

/// Id da tarefa já registrada (sem recomeçar nada): para o segundo plano.
fn stored_task() -> Option<GUID> {
    let id = std::fs::read_to_string(task_file()).ok().and_then(|t| u128::from_str_radix(t.trim(), 16).ok())?;
    let id = GUID::from_u128(id);
    background::is_task_registered(id).unwrap_or(false).then_some(id)
}

/// Id da tarefa. Na primeira conexão de cada abertura do app, recomeça o
/// acesso e o registro (RemoveAccess, RequestAccessAsync, Register), como a
/// Microsoft pede depois de atualizar o app; as outras conexões reaproveitam.
/// O id fica num arquivo para o próximo recomeço apagar o registro antigo.
fn task_id() -> winrt::Result<GUID> {
    if let Some(id) = TASK.get() {
        return Ok(*id);
    }
    let path = task_file();
    let old = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| u128::from_str_radix(t.trim(), 16).ok())
        .map(GUID::from_u128);
    let (access, id) = background::reset_socket_task(TASK_NAME, old)?;
    log(&format!("acesso a tarefas de fundo: {access} (4 = sempre, 5 = conforme bateria, 6/7 = negado)"));
    log(&format!("tarefa registrada de novo: {id:?}"));
    let _ = std::fs::write(&path, format!("{:032x}", id.to_u128()));
    Ok(*TASK.get_or_init(|| id))
}

// --- TLS do rustls sobre o StreamSocket --------------------------------------

fn rustls_handshake(socket: &StreamSocket, host: &str) -> Result<rustls::ClientConnection, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(TEST_CA_DER))
        .map_err(|e| format!("CA de teste: {e}"))?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    while conn.is_handshaking() {
        flush_tls(socket, &mut conn)?;
        if conn.wants_read() {
            let data = socket.read_bytes(TIMEOUT).map_err(|e| e.to_string())?;
            if data.is_empty() {
                return Err("o servidor fechou durante o handshake".into());
            }
            feed_tls(&mut conn, &data)?;
        }
    }
    flush_tls(socket, &mut conn)?;
    Ok(conn)
}

fn flush_tls(socket: &StreamSocket, conn: &mut rustls::ClientConnection) -> Result<(), String> {
    while conn.wants_write() {
        let mut out = Vec::new();
        conn.write_tls(&mut out).map_err(|e| e.to_string())?;
        socket.write_bytes(&out, TIMEOUT).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn feed_tls(conn: &mut rustls::ClientConnection, data: &[u8]) -> Result<(), String> {
    let mut rest = data;
    while !rest.is_empty() {
        conn.read_tls(&mut rest).map_err(|e| e.to_string())?;
        conn.process_new_packets().map_err(|e| format!("TLS: {e}"))?;
    }
    Ok(())
}

fn rustls_send(socket: &StreamSocket, conn: &mut rustls::ClientConnection, text: &str) -> Result<(), String> {
    conn.writer().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    flush_tls(socket, conn)
}

/// Texto já decifrado que está esperando no rustls.
fn rustls_plaintext(conn: &mut rustls::ClientConnection) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match conn.reader().read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break, // WouldBlock: acabou o que havia
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// --- Segundo plano ------------------------------------------------------------

/// O Windows acordou o app por causa de um socket.
fn on_background(args: Ptr) {
    let activation = match Activation::from_args(args) {
        Ok(a) => a,
        Err(e) => return log(&format!("ativação de fundo: {e}")),
    };
    match activation.socket() {
        Ok(Some((reason, id, socket))) => {
            log(&format!("ACORDOU: {reason:?} (socket {id})"));
            match (reason, socket) {
                (Reason::SocketActivity | Reason::KeepAliveTimerExpired, Some(socket)) if id == ID_XMPP => {
                    let wait = if reason == Reason::SocketActivity { READ_IN_BACKGROUND } else { READ_ON_KEEPALIVE };
                    handle_xmpp(&socket, wait)
                }
                (Reason::SocketActivity, Some(socket)) => handle_data(&id, &socket, READ_IN_BACKGROUND),
                // Visto no Lumia: com mensagens chegando, o Windows passou a
                // acordar o app só com KeepAliveTimerExpired; devolver o socket
                // sem ler deixava as mensagens paradas nele (4 a 9 nunca lidas).
                // Então o keepalive também lê, com espera curta.
                (Reason::KeepAliveTimerExpired, Some(socket)) => handle_data(&id, &socket, READ_ON_KEEPALIVE),
                (Reason::SocketClosed, _) if id == ID_XMPP => reconnect_watcher("o Windows avisou que o socket fechou"),
                (Reason::SocketClosed, _) | (_, None) => {
                    log(&format!("{id}: conexão fechada"));
                    let _ = notify::show_toast("Broker Check", &format!("{id}: conexão fechada"));
                }
                _ => {}
            }
        }
        Ok(None) => log("ativação de fundo sem socket"),
        Err(e) => log(&format!("ERRO na ativação: {e}")),
    }
    // `activation` sai daqui: Complete() no deferral.
}

/// O que uma ativação encontrou no socket.
enum Got {
    Text(String),
    /// Acordou sem texto: os dados já tinham sido lidos na ativação anterior
    /// (uma mensagem pode chegar em mais de um pacote) ou eram só controle do
    /// TLS (ex.: ticket de sessão do TLS 1.3). O socket volta para o Windows.
    Nothing,
}

/// Espera curta: numa ativação os dados já chegaram; se não há nada, é um
/// acordar "vazio" (visto no Lumia: LoadAsync esgotava os 10 s e a conexão caía).
const READ_IN_BACKGROUND: Duration = Duration::from_secs(2);
/// No despertar de keepalive quase nunca há dado: espera ainda menor.
const READ_ON_KEEPALIVE: Duration = Duration::from_millis(500);

const CLOSED: &str = "o PC fechou a conexão";

fn give_back(id: &str, socket: &StreamSocket) {
    if let Err(e) = socket.transfer_ownership(id) {
        log(&format!("{id}: ERRO ao devolver o socket: {e}"));
    }
}

fn handle_data(id: &str, socket: &StreamSocket, wait: Duration) {
    let result = match id {
        ID_RUSTLS => receive_rustls(socket, wait),
        _ => match socket.read_available(wait) {
            Ok(text) if text.is_empty() => Err(CLOSED.into()),
            Ok(text) => Ok(Got::Text(text)),
            Err(e) if e.hr == background::E_TIMEOUT => Ok(Got::Nothing),
            Err(e) => Err(e.to_string()),
        },
    };
    let text = match result {
        Ok(Got::Text(text)) if !text.trim().is_empty() => text.trim().to_string(),
        Ok(_) => {
            log(&format!("{id}: acordou sem texto; socket devolvido"));
            give_back(id, socket);
            return;
        }
        Err(e) if e == CLOSED => {
            log(&format!("{id}: {e}"));
            let _ = notify::show_toast("Broker Check", &format!("{id}: {e}"));
            return;
        }
        Err(e) => {
            // Erro de leitura que não é o fim da conexão: devolve o socket
            // mesmo assim (visto no Lumia: desistir aqui derrubava a conexão
            // 2 s depois de responder duas mensagens).
            log(&format!("{id}: ERRO ao ler ({e}); socket devolvido"));
            give_back(id, socket);
            return;
        }
    };
    log(&format!("{id}: recebido: {text}"));
    if let Err(e) = notify::show_toast(&format!("Broker Check ({id})"), &text) {
        log(&format!("toast: {e}"));
    }
    let _ = notify::update_tile(&format!("Broker Check ({id})"), &text, 1);
    let reply = format!("recebi ({id}): {text}\n");
    let sent = match id {
        ID_RUSTLS => RUSTLS
            .lock()
            .map_err(|_| "estado do rustls travado".to_string())
            .and_then(|mut g| match g.as_mut() {
                Some(conn) => rustls_send(socket, conn, &reply),
                None => Err("sem estado TLS".into()),
            }),
        _ => socket.write_text(&reply, TIMEOUT).map_err(|e| e.to_string()),
    };
    if let Err(e) = sent {
        log(&format!("{id}: resposta: {e}"));
    }
    match socket.transfer_ownership(id) {
        Ok(()) => log(&format!("{id}: socket devolvido ao Windows")),
        Err(e) => log(&format!("{id}: ERRO ao devolver o socket: {e}")),
    }
}

/// Bytes cifrados do broker -> texto, usando o estado TLS da memória.
fn receive_rustls(socket: &StreamSocket, wait: Duration) -> Result<Got, String> {
    let mut guard = RUSTLS.lock().map_err(|_| "estado do rustls travado".to_string())?;
    let Some(conn) = guard.as_mut() else {
        // O processo é novo: as chaves do TLS sumiram com o anterior.
        return Err("chaves do TLS perdidas (o Windows iniciou o app do zero); seria preciso reconectar".into());
    };
    let data = match socket.read_bytes(wait) {
        Ok(data) => data,
        Err(e) if e.hr == background::E_TIMEOUT => return Ok(Got::Nothing),
        Err(e) => return Err(e.to_string()),
    };
    if data.is_empty() {
        return Err(CLOSED.into());
    }
    feed_tls(conn, &data)?;
    let text = rustls_plaintext(conn);
    Ok(if text.trim().is_empty() { Got::Nothing } else { Got::Text(text) })
}

// --- Log ----------------------------------------------------------------------

fn show_log() {
    let text = std::fs::read_to_string(log_path()).unwrap_or_default();
    let tail: Vec<&str> = text.lines().rev().take(40).collect();
    let text = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    UI.with(|u| {
        if let Some((_, log, scroll)) = u.borrow().as_ref() {
            let _ = xaml::set_text_block_text(log, &text);
            let _ = xaml::scroll_to_end(scroll);
        }
    });
}

fn log_path() -> std::path::PathBuf {
    std::env::temp_dir().join("broker-check.log")
}

fn log(text: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    // Hora de Brasília (UTC-3), só para ler o log; o teste não depende dela.
    let clock = format!("{:02}:{:02}:{:02}", (secs / 3600 + 21) % 24, secs / 60 % 60, secs % 60);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = writeln!(f, "[{clock}] {text}");
    }
}
