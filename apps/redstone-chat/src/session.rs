// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sessão XMPP movida pelo Prose, com a mesma forma da `xmpp_probe::Session`:
//! a tela lê **eventos** simples e manda **comandos**, sem tocar no Prose.
//!
//! Por dentro: uma thread com um runtime do tokio. O Prose avisa mudanças
//! (`ClientEvent`) pelo delegate; a sessão busca o que mudou (mensagens novas,
//! contatos, pedidos de presença) e traduz para `Event`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use jid::BareJid;
use prose_core_client::dtos::{
    Availability, MucId, ParticipantId, PresenceSubRequestId, RoomEnvelope, SendMessageRequest, SendMessageRequestBody,
    UserId,
};
use prose_core_client::infra::encryption::{EncryptionKeysRepository, SessionRepository};
use prose_core_client::infra::general::OsRngProvider;
use prose_core_client::{
    open_store, Client, ClientDelegate, ClientEvent, ClientRoomEventType, ConnectionEvent, FsAvatarRepository,
    PlatformDriver, SecretString, SignalServiceHandle,
};
use prose_xmpp::ConnectionError;
use xmpp_parsers::bookmarks2::{Autojoin, Conference};

use crate::connector::{self, Server};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(40);
/// Quantas mensagens antigas mostrar por conversa.
const HISTORY: usize = 30;

/// Um contato da lista.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactInfo {
    pub jid: String,
    /// Nome para mostrar (apelido do roster ou do perfil; o Prose cai para o
    /// endereço quando não há).
    pub name: String,
    /// Estado em português ("online", "ausente"...).
    pub state: String,
    /// Foto (arquivo JPEG que o Prose guardou na pasta do app), se tiver.
    pub avatar: Option<PathBuf>,
}

/// A nossa conta, para o painel da conta.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountView {
    pub jid: String,
    /// Nome de exibição (perfil ou apelido; o Prose cai para o usuário).
    pub name: String,
    /// "online", "ausente", "nao perturbe"...
    pub availability: String,
    /// Foto (arquivo que o Prose guardou), se tiver.
    pub avatar: Option<PathBuf>,
}

/// Uma sala de grupo (MUC): em que a conta está agora e/ou salva na lista
/// de salas da conta (XEP-0402, a mesma do Gajim e do Conversations).
#[derive(Debug, Clone, PartialEq)]
pub struct RoomInfo {
    pub jid: String,
    pub name: String,
    /// Nosso apelido na sala (vazio se não estamos nela).
    pub nick: String,
    pub members: usize,
    /// Estamos na sala agora.
    pub joined: bool,
    /// Está na lista de salas salvas da conta.
    pub saved: bool,
    /// Sala fechada (membros, sem anonimato): dá para usar OMEMO.
    pub omemo: bool,
    /// Assunto (ou descrição) da sala, se houver.
    pub subject: String,
    /// Nomes de quem está na sala agora ("(você)" no nosso).
    pub participants: Vec<String>,
    /// Foto da sala (vCard da sala, XEP-0486), gravada na pasta do app.
    pub avatar: Option<PathBuf>,
}

/// Uma mensagem para a tela.
#[derive(Debug, Clone)]
pub struct Line {
    pub mine: bool,
    pub body: String,
    /// Quando, em segundos desde 1970 (UTC). A tela formata na hora local.
    pub stamp: i64,
    /// Em salas: quem escreveu (apelido). Em conversas particulares: `None`.
    pub author: Option<String>,
    /// Veio ou foi cifrada com OMEMO.
    pub encrypted: bool,
    /// Identificação da mensagem no Prose (para não mostrar a mesma duas vezes).
    pub id: String,
    /// Reações (XEP-0444): emoji, quantas pessoas e se uma delas somos nós.
    pub reactions: Vec<(String, usize, bool)>,
    /// Resposta a outra mensagem (XEP-0461): quem escreveu e o trecho.
    pub reply: Option<(String, String)>,
    /// Figurinha (XEP-0449): desenhada sem balão.
    pub sticker: bool,
    /// Nossa mensagem chegou ao aparelho do contato (XEP-0333 "received").
    pub delivered: bool,
    /// Nossa mensagem foi lida (XEP-0333 "displayed").
    pub read: bool,
    /// Corrigida depois de enviada (XEP-0308).
    pub edited: bool,
    /// Na fila de envio sem conexão (balão provisório, com relógio).
    pub pending: bool,
}

/// Banco do Prose da sessão atual: liga o id da mensagem na tela ao id que
/// veio no stanza (para achar figurinhas cifradas com OMEMO).
static PROSE_DB: std::sync::RwLock<Option<prose_core_client::Store<PlatformDriver>>> = std::sync::RwLock::new(None);

/// Marca a linha como figurinha quando o conector viu o `<sticker/>` nela.
/// Em texto claro basta o endereço; com OMEMO o corpo veio cifrado e o que
/// liga é o id da mensagem, lido do registro do Prose.
async fn mark_sticker(line: &mut Line, me: &UserId, room_key: &str) {
    if line.sticker {
        return;
    }
    let body = line.body.trim();
    let media = body.starts_with("aesgcm://") || body.starts_with("https://") || body.starts_with("http://");
    if !media || body.contains(char::is_whitespace) {
        return;
    }
    let Some(db) = PROSE_DB.read().ok().and_then(|d| d.clone()) else { return };
    let key = format!("{me}-{room_key}-{}", line.id);
    if let Ok(Some(record)) = db.get::<_, serde_json::Value>("messages", &key).await {
        let ids = ["remote_id", "server_id"].map(|f| record[f].as_str().unwrap_or_default().to_string());
        if ids.iter().any(|id| crate::sticker::is_sticker_id(id)) {
            line.sticker = true;
            crate::sticker::remember_url(body);
        }
    }
}

/// Avisa o contato que lemos até a mensagem `id` (XEP-0333 "displayed"),
/// como o Conversations e o Gajim. O aviso leva o id que veio no stanza.
async fn send_displayed(client: &Client, me: &UserId, peer: &str, id: &str) {
    let Some(db) = PROSE_DB.read().ok().and_then(|d| d.clone()) else { return };
    let key = format!("{me}-user:{peer}-{id}");
    let Ok(Some(record)) = db.get::<_, serde_json::Value>("messages", &key).await else { return };
    let Some(remote) = record["remote_id"].as_str().filter(|r| !r.is_empty()).map(str::to_string) else { return };
    let Ok(to) = BareJid::new(peer) else { return };
    let mut message = xmpp_parsers::message::Message::chat(Some(jid::Jid::from(to)));
    message.id = Some(format!("rs-lido-{:016x}", rand::random::<u64>()));
    message.payloads.push(
        minidom::Element::builder("displayed", "urn:xmpp:chat-markers:0").attr("id", remote.as_str()).build(),
    );
    message.payloads.push(minidom::Element::builder("store", "urn:xmpp:hints").build());
    if let Err(e) = client.debug.xmpp_client().send_raw_stanza(message) {
        crate::log(&format!("aviso de leitura: {e:?}"));
    }
}

/// Chave da conversa no banco do Prose ("user:..." ou "muc:...").
fn room_key(room: &RoomEnvelope) -> String {
    let jid = room.to_generic_room().jid().to_string();
    match room {
        RoomEnvelope::DirectMessage(_) => format!("user:{jid}"),
        _ => format!("muc:{jid}"),
    }
}

/// O que a sessão avisa à tela.
#[derive(Debug, Clone)]
pub enum Event {
    Online { jid: String },
    /// Lista de contatos completa.
    Contacts(Vec<ContactInfo>),
    /// Salas de grupo, lista completa.
    Rooms(Vec<RoomInfo>),
    /// Resultado de uma busca de salas: onde procurou e (endereço, nome).
    RoomSearch { place: String, rooms: Vec<(String, String)> },
    /// Últimas mensagens de uma conversa, da mais antiga para a mais nova.
    /// Vem logo depois do login, do banco do Prose e do arquivo do servidor (MAM).
    History { peer: String, messages: Vec<Line> },
    /// `peer`: o contato, ou a sala.
    Message { peer: String, line: Line },
    /// Mensagem nossa registrada pelo Prose (enviada daqui ou de outro aparelho).
    Sent { to: String, line: Line },
    /// OMEMO ligado ou não, por conversa (só as que mudaram ou apareceram).
    Encryption(HashMap<String, bool>),
    /// A nossa conta mudou (nome, foto, status).
    Account(AccountView),
    /// Este aparelho no OMEMO: impressão digital e quantos aparelhos a conta tem.
    OmemoDevice { fingerprint: String, devices: usize },
    SubscriptionRequest { from: String },
    /// Aviso da aba SALAS (erro ao entrar ou procurar).
    RoomNotice(String),
    /// Mensagem que mudou (reação, correção): troca pela de mesma `id`.
    Updated { peer: String, line: Line },
    /// Mensagens apagadas (retiradas) na conversa `peer`.
    Deleted { peer: String, ids: Vec<String> },
    /// Quem está digitando na conversa `peer` (vazio: ninguém).
    Typing { peer: String, names: Vec<String> },
    /// Aparelhos OMEMO de um contato: (impressão digital, confiança, ativo).
    PeerDevices { peer: String, devices: Vec<(String, String, bool)> },
    /// Endereços bloqueados (XEP-0191), lista completa.
    Blocked(Vec<String>),
    /// Aviso para mostrar na conversa (ex.: erro ao enviar).
    Notice(String),
    Offline { reason: String, auth_failed: bool },
}

enum Command {
    /// `encrypt_new`: se a conversa ainda não existe, já começa com OMEMO.
    Send { to: String, body: String, encrypt_new: bool },
    SetEncryption { peer: String, on: bool },
    SetAvatar { path: PathBuf },
    SetName { name: String },
    SetAvailability { state: String },
    /// A mensagem de status mudou (o texto fica em `crate::status_text()`).
    SetStatusText,
    ApprovePresence { jid: String },
    DenyPresence { jid: String },
    RequestPresence { jid: String },
    /// Tira o contato da lista (`roster`) e fecha a conversa com ele.
    RemoveContact { jid: String, roster: bool },
    /// Bloqueia (`block`) ou desbloqueia o endereço (XEP-0191).
    Block { jid: String, block: bool },
    JoinRoom { jid: String, password: Option<String> },
    /// Estamos (ou não) digitando na conversa `peer`.
    Composing { peer: String, on: bool },
    LoadDevices { peer: String },
    /// Liga ou desliga a nossa reação `emoji` na mensagem `id`.
    React { peer: String, id: String, emoji: String },
    /// Retira (apaga para todos) uma mensagem nossa.
    Retract { peer: String, id: String },
    /// Corrige uma mensagem nossa (XEP-0308).
    Edit { peer: String, id: String, text: String },
    /// Lemos a conversa até a mensagem `id`: avisa quem mandou (XEP-0333).
    MarkRead { peer: String, id: String },
    /// Manda um arquivo (foto ou documento) para `to`.
    /// `sticker`: figurinha da biblioteca (vai como está, com o marcador, e o
    /// arquivo fica; o anexo comum é apagado depois do envio).
    SendFile { to: String, path: PathBuf, encrypt_new: bool, sticker: bool },
    /// `forget`: também tira da lista de salas salvas.
    LeaveRoom { jid: String, forget: bool },
    SearchRooms { server: String },
    Quit,
}

pub struct ProseSession {
    events: mpsc::Receiver<Event>,
    commands: UnboundedSender<Command>,
    thread: Option<JoinHandle<()>>,
    /// Pedido de fim, ouvido mesmo durante a carga inicial.
    stop: connector::Leaving,
    /// Algo a enviar já passou pela fila nesta sessão (ver `ask_to_stop`).
    queued: std::cell::Cell<bool>,
    /// Conexão principal: estacionar com o app fora da tela (retomada de sessão).
    link: connector::Link,
}

impl ProseSession {
    /// Conecta em outra thread. `dir`: pasta do banco e do cache do Prose;
    /// `server`: host e porta manuais, ou `None` para achar pelo DNS.
    pub fn start(jid: String, password: String, dir: PathBuf, server: Server) -> Self {
        let (event_tx, events) = mpsc::channel();
        let (commands, command_rx) = unbounded_channel();
        let stop = connector::Leaving::default();
        let link = connector::LinkState::new();
        let thread = std::thread::Builder::new()
            .name("prose-session".into())
            .spawn({
                let stop = stop.clone();
                let link = link.clone();
                move || run(jid, password, dir, server, event_tx, command_rx, stop, link)
            })
            .ok();
        Self { events, commands, thread, stop, queued: std::cell::Cell::new(false), link }
    }

    /// O servidor guarda a sessão: dá para estacionar em vez de desligar.
    pub fn can_park(&self) -> bool {
        self.link.resumable()
    }

    /// App fora da tela: fecha o socket sem encerrar a sessão no servidor.
    pub fn park(&self) {
        self.link.park();
    }

    /// App de volta: pede a sessão guardada (se o servidor recusar, a sessão
    /// termina com `connector::RESUME_REFUSED` e o app entra do zero).
    pub fn unpark(&self) {
        self.link.unpark();
    }

    /// Há socket de pé agora (falso estacionada ou retomando).
    pub fn link_live(&self) -> bool {
        self.link.live()
    }

    fn queue(&self, command: Command) -> bool {
        if changes_something(&command) {
            self.queued.set(true);
        }
        self.commands.send(command).is_ok()
    }

    /// Pede o fim. Durante a carga inicial ela para na próxima etapa, a não ser
    /// que haja algo a enviar na fila: aí a fila é cumprida antes, na ordem.
    /// Depois da carga o pedido de agora não conta: vale só o `Quit` da fila.
    fn ask_to_stop(&self) {
        let _ = self.commands.send(Command::Quit);
        if !self.queued.get() {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn try_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn send_message(&self, to: &str, body: &str, encrypt_new: bool) -> bool {
        self.queue(Command::Send { to: to.into(), body: body.into(), encrypt_new })
    }

    /// Troca a foto da conta (o Prose redimensiona e publica, XEP-0084).
    pub fn set_avatar(&self, path: &std::path::Path) -> bool {
        self.queue(Command::SetAvatar { path: path.to_path_buf() })
    }

    /// Troca o nome de exibição (perfil vCard e apelido, XEP-0172).
    pub fn set_name(&self, name: &str) -> bool {
        self.queue(Command::SetName { name: name.into() })
    }

    /// "online", "ausente" ou "nao perturbe".
    pub fn set_availability(&self, state: &str) -> bool {
        self.queue(Command::SetAvailability { state: state.into() })
    }

    /// Manda de novo a presença com a mensagem de status escolhida.
    pub fn refresh_status_text(&self) -> bool {
        self.queue(Command::SetStatusText)
    }

    /// Liga ou desliga o OMEMO da conversa com `peer`.
    pub fn set_encryption(&self, peer: &str, on: bool) -> bool {
        self.queue(Command::SetEncryption { peer: peer.into(), on })
    }

    pub fn approve_presence(&self, jid: &str) -> bool {
        self.queue(Command::ApprovePresence { jid: jid.into() })
    }

    pub fn deny_presence(&self, jid: &str) -> bool {
        self.queue(Command::DenyPresence { jid: jid.into() })
    }

    /// Remove o contato da lista (se `roster`) e fecha a conversa.
    pub fn remove_contact(&self, jid: &str, roster: bool) -> bool {
        self.queue(Command::RemoveContact { jid: jid.into(), roster })
    }

    /// Bloqueia ou desbloqueia `jid` no servidor: bloqueado, nada dele chega.
    pub fn block(&self, jid: &str, block: bool) -> bool {
        self.queue(Command::Block { jid: jid.into(), block })
    }

    pub fn request_presence(&self, jid: &str) -> bool {
        self.queue(Command::RequestPresence { jid: jid.into() })
    }

    /// Entra numa sala com senha (salas protegidas).
    pub fn join_room_with(&self, jid: &str, password: Option<String>) -> bool {
        self.queue(Command::JoinRoom { jid: jid.into(), password })
    }

    /// Avisa o contato (ou a sala) que estamos digitando, ou que paramos.
    pub fn set_composing(&self, peer: &str, on: bool) -> bool {
        self.queue(Command::Composing { peer: peer.into(), on })
    }

    /// Manda um arquivo já copiado para a pasta do app.
    pub fn send_file(&self, to: &str, path: &std::path::Path, encrypt_new: bool) -> bool {
        self.queue(Command::SendFile { to: to.into(), path: path.to_path_buf(), encrypt_new, sticker: false })
    }

    /// Manda uma figurinha da biblioteca (XEP-0449).
    pub fn send_sticker(&self, to: &str, path: &std::path::Path, encrypt_new: bool) -> bool {
        self.queue(Command::SendFile { to: to.into(), path: path.to_path_buf(), encrypt_new, sticker: true })
    }

    pub fn react(&self, peer: &str, id: &str, emoji: &str) -> bool {
        self.queue(Command::React { peer: peer.into(), id: id.into(), emoji: emoji.into() })
    }

    pub fn edit(&self, peer: &str, id: &str, text: &str) -> bool {
        self.queue(Command::Edit { peer: peer.into(), id: id.into(), text: text.into() })
    }

    pub fn mark_read(&self, peer: &str, id: &str) -> bool {
        self.queue(Command::MarkRead { peer: peer.into(), id: id.into() })
    }

    pub fn retract(&self, peer: &str, id: &str) -> bool {
        self.queue(Command::Retract { peer: peer.into(), id: id.into() })
    }

    /// Pede os aparelhos OMEMO de um contato (chega como `PeerDevices`).
    pub fn load_devices(&self, peer: &str) -> bool {
        self.queue(Command::LoadDevices { peer: peer.into() })
    }

    /// Salas públicas de um servidor (vazio: o da conta).
    pub fn search_rooms(&self, server: &str) -> bool {
        self.queue(Command::SearchRooms { server: server.into() })
    }

    /// Sai da sala. `forget`: também tira da lista de salas salvas (senão ela
    /// fica salva, sem entrar sozinha).
    pub fn leave_room(&self, jid: &str, forget: bool) -> bool {
        self.queue(Command::LeaveRoom { jid: jid.into(), forget })
    }

    /// Desliga sem esperar a thread terminar (o app está saindo da tela e o
    /// Windows pode suspendê-lo a qualquer momento; a despedida segue sozinha).
    pub fn stop_detached(mut self) {
        self.ask_to_stop();
        LEAVING.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(self.thread.take());
    }

    pub fn quit(&mut self) {
        self.ask_to_stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ProseSession {
    fn drop(&mut self) {
        self.quit();
    }
}

/// Sessões rodando agora, e se a saída da tela já pediu o fim delas.
static RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LEAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Conta a sessão enquanto ela roda (também se sair por erro).
struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        LEAVING.store(false, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A saída da tela pediu o fim da conexão e ele ainda não aconteceu.
pub fn still_leaving() -> bool {
    LEAVING.load(std::sync::atomic::Ordering::SeqCst) && RUNNING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// Repassa os avisos do Prose para o laço da sessão.
struct Forward(UnboundedSender<ClientEvent>);

impl ClientDelegate for Forward {
    fn handle_event(&self, _client: Client, event: ClientEvent) {
        let _ = self.0.send(event);
    }
}

fn run(
    jid: String,
    password: String,
    dir: PathBuf,
    server: Server,
    events: mpsc::Sender<Event>,
    commands: UnboundedReceiver<Command>,
    stop: connector::Leaving,
    link: connector::Link,
) {
    // O tokio-xmpp usa o provedor padrão do processo; só o primeiro registro vale.
    let _ = rustls::crypto::CryptoProvider::install_default(rustls_rustcrypto::provider());
    // Um runtime só para o processo, reaproveitado a cada reconexão. Antes cada
    // sessão criava o seu e o derrubava ao cair; a derrubada cancelava tarefas
    // do banco (deadpool/SQLite) ainda na fila, o deadpool entrava em pânico
    // ("JoinError::Cancelled") e, com panic=abort, o app fechava (visto duas
    // vezes no Lumia, sempre logo depois de uma queda da conexão).
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    if RUNTIME.get().is_none() {
        match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(rt) => {
                let _ = RUNTIME.set(rt);
            }
            Err(e) => {
                let _ = events.send(Event::Offline { reason: format!("tokio: {e}"), auth_failed: false });
                return;
            }
        }
    }
    let Some(rt) = RUNTIME.get() else { return };
    let _running = Running::new();
    let (reason, auth_failed) = rt.block_on(session(jid, password, dir, server, &events, commands, stop, link));
    let _ = events.send(Event::Offline { reason, auth_failed });
}

/// Mensagem de status (`<status>` da presença, a que o Gajim e o Conversations
/// mostram embaixo do nome). O Prose só manda presença sem texto; esta vai
/// logo depois da dele, com o mesmo status e a mesma assinatura do cliente
/// (caps, sem ela o servidor podia parar de mandar avisos de PEP).
#[derive(Default)]
struct StatusText {
    /// Caps desta conexão (calculado uma vez, do disco#info que o Prose responde).
    caps: Option<Option<xmpp_parsers::caps::Caps>>,
    /// Já mandada para a conta (com texto) nesta conexão.
    account: bool,
    /// Salas que já receberam a mensagem nesta conexão.
    rooms: HashSet<String>,
}

impl StatusText {
    /// `all`: manda de novo para a conta e todas as salas (o status ou a
    /// mensagem mudou). Senão, só para as salas novas, e só se tem mensagem.
    async fn send(&mut self, client: &Client, all: bool) {
        let text = crate::status_text();
        if text.is_empty() && !all {
            return;
        }
        if all {
            self.account = false;
            self.rooms.clear();
        }
        if self.caps.is_none() {
            self.caps = Some(own_caps(client).await);
        }
        let caps = self.caps.clone().flatten();
        let show = match client.account.account_info().await.map(|i| i.availability) {
            Ok(Availability::Away) => Some(xmpp_parsers::presence::Show::Away),
            Ok(Availability::DoNotDisturb) => Some(xmpp_parsers::presence::Show::Dnd),
            _ => None,
        };
        let status = (!text.is_empty()).then_some(text.as_str());
        let xmpp = client.debug.xmpp_client();
        let presence = xmpp.get_mod::<prose_xmpp::mods::Status>();
        let first = !self.account;
        if first {
            if let Err(e) = presence.send_presence(None, show.clone(), status, caps.clone(), None) {
                crate::log(&format!("mensagem de status: não mandei ({e})"));
                return;
            }
            self.account = true;
        }
        // Só nas salas em que já estamos: presença para uma sala de fora é
        // pedido de entrada.
        let mut sent = 0;
        for item in client.sidebar.sidebar_items().await {
            if matches!(item.room, RoomEnvelope::DirectMessage(_)) {
                continue;
            }
            let room = item.room.to_generic_room();
            if !matches!(room.state(), prose_core_client::dtos::RoomState::Connected) {
                continue;
            }
            let id = room.jid().to_string();
            if self.rooms.contains(&id) {
                continue;
            }
            let Ok(to) = jid::Jid::new(&format!("{id}/{}", room.user_nickname())) else { continue };
            if presence.send_presence(Some(to), show.clone(), status, caps.clone(), None).is_ok() {
                self.rooms.insert(id);
                sent += 1;
            }
        }
        if first || sent > 0 {
            crate::log(&format!(
                "mensagem de status {}: {}{sent} sala(s){}",
                if text.is_empty() { "apagada" } else { "enviada" },
                if first { "conta e " } else { "" },
                if caps.is_some() { "" } else { " (sem caps)" },
            ));
        }
    }
}

/// Motivo do fim da sessão quando ela recomeça para usar o nome novo nas salas.
pub const NAME_CHANGED: &str = "nome trocado: entrando de novo nas salas";

/// Salas em que estamos agora.
async fn in_rooms(client: &Client) -> usize {
    client
        .sidebar
        .sidebar_items()
        .await
        .iter()
        .filter(|i| !matches!(i.room, RoomEnvelope::DirectMessage(_)))
        .filter(|i| matches!(i.room.to_generic_room().state(), prose_core_client::dtos::RoomState::Connected))
        .count()
}

/// Caps (XEP-0115) iguais aos do Prose: pergunta a este próprio aparelho
/// (o Prose responde o disco#info) e calcula o hash como os outros clientes.
async fn own_caps(client: &Client) -> Option<xmpp_parsers::caps::Caps> {
    let xmpp = client.debug.xmpp_client();
    let me = xmpp.connected_jid()?;
    let caps = xmpp.get_mod::<prose_xmpp::mods::Caps>();
    match tokio::time::timeout(Duration::from_secs(15), caps.query_disco_info(me, None)).await {
        Ok(Ok(disco)) => {
            let data = xmpp_parsers::caps::compute_disco(&disco);
            let hash = xmpp_parsers::caps::hash_caps(&data, xmpp_parsers::hashes::Algo::Sha_1).ok()?;
            // O mesmo nó que o Prose anuncia (PROSE_IM_NODE).
            Some(xmpp_parsers::caps::Caps::new("https://prose.org", hash))
        }
        Ok(Err(e)) => {
            crate::log(&format!("caps: {e:?}"));
            None
        }
        Err(_) => {
            crate::log("caps: sem resposta em 15 s");
            None
        }
    }
}

fn user_id(jid: &str) -> Result<UserId, String> {
    BareJid::new(jid.trim()).map(UserId::from).map_err(|e| format!("endereco invalido ({jid}): {e}"))
}

fn availability(a: &Availability) -> &'static str {
    match a {
        Availability::Available => "online",
        Availability::Away => "ausente",
        Availability::DoNotDisturb => "nao perturbe",
        Availability::Invisible => "invisivel",
        Availability::Unavailable => "offline",
    }
}

/// Fim da conexão pedido pelo app: o conector não confunde com queda.
async fn leave(client: &Client, leaving: &connector::Leaving) {
    leaving.store(true, std::sync::atomic::Ordering::SeqCst);
    client.disconnect().await;
}

/// O comando manda algo que a pessoa pediu (perder seria notado)?
fn changes_something(command: &Command) -> bool {
    !matches!(
        command,
        Command::Composing { .. } | Command::MarkRead { .. } | Command::LoadDevices { .. } | Command::SearchRooms { .. } | Command::Quit
    )
}

/// Mensagem nossa, marcada sem cifra, logo depois de um envio daqui para a
/// mesma conversa: é a cópia que o Prose grava do que este aparelho mandou.
/// Uma nossa vinda de outro aparelho chega com a marca certa (ela passa pela
/// decifração). O prazo cobre o envio de um arquivo grande no Lumia.
fn own_send(line: &Line, sent: Option<&std::time::Instant>) -> bool {
    line.mine && !line.encrypted && sent.is_some_and(|t| t.elapsed() < Duration::from_secs(120))
}

/// Fim pedido durante a carga inicial: o laço ainda não lê os comandos, e a
/// conexão ficava viva até a carga acabar (10 a 16 s). A carga para entre uma
/// etapa (ou conversa) e outra, e NUNCA fecha a conexão no meio de uma: sem
/// conta conectada o Prose não lê a cópia já decifrada das mensagens OMEMO e
/// grava o texto reserva por cima dela (visto no Lumia, pacote 1413).
fn asked_to_stop(stop: &connector::Leaving) -> bool {
    stop.load(std::sync::atomic::Ordering::SeqCst)
}

/// Devolve (motivo do fim, senha recusada).
async fn session(
    jid: String,
    password: String,
    dir: PathBuf,
    server: Server,
    events: &mpsc::Sender<Event>,
    mut commands: UnboundedReceiver<Command>,
    stop: connector::Leaving,
    link: connector::Link,
) -> (String, bool) {
    let emit = |e: Event| events.send(e).is_ok();

    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (format!("pasta {dir:?}: {e}"), false);
    }
    let store = match open_store(PlatformDriver::new(&dir.join("db.sqlite3"))).await {
        Ok(s) => s,
        Err(e) => return (format!("banco SQLite: {e:?}"), false),
    };
    let avatars = match FsAvatarRepository::new(&dir.join("Avatar")) {
        Ok(a) => a,
        Err(e) => return (format!("avatares: {e:?}"), false),
    };
    let (prose_tx, mut prose_rx) = unbounded_channel();
    let leaving: connector::Leaving = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Guardado também aqui: é dele que sai a identidade OMEMO deste aparelho.
    let db = store.clone();
    if let Ok(mut d) = PROSE_DB.write() {
        *d = Some(store.clone());
    }
    let signal = Arc::new(SignalServiceHandle::new(
        Arc::new(EncryptionKeysRepository::new(store.clone())),
        Arc::new(SessionRepository::new(store.clone())),
        Arc::new(OsRngProvider),
    ));
    let keys = crate::omemo_keys::Keys::open(dir.join("omemo-chaves.txt"));
    let signal = Arc::new(crate::omemo_keys::Keeper::new(signal, keys.clone()));
    // Nossas mensagens sem confirmação do servidor: sobrevivem ao app fechado.
    let outbox = connector::Outbox::open(dir.join("pendentes.txt"));
    let client = Client::builder()
        .set_connector_provider(connector::provider(server, leaving.clone(), keys.clone(), link.clone(), outbox))
        .set_encryption_service(signal)
        .set_store(store)
        .set_avatar_repository(avatars)
        .set_delegate(Some(Box::new(Forward(prose_tx))))
        .build();

    let me = match user_id(&jid) {
        Ok(u) => u,
        Err(e) => return (e, false),
    };
    match tokio::time::timeout(CONNECT_TIMEOUT, client.connect(&me, SecretString::from(password))).await {
        Ok(Ok(())) => {}
        Ok(Err(ConnectionError::InvalidCredentials)) => return ("usuario ou senha recusados".into(), true),
        Ok(Err(e)) => return (format!("login: {e}"), false),
        Err(_) => return (format!("login: tempo esgotado ({} s)", CONNECT_TIMEOUT.as_secs()), false),
    }
    let left = || ("saiu".to_string(), false);
    if asked_to_stop(&stop) {
        leave(&client, &leaving).await;
        return left();
    }
    if !emit(Event::Online { jid: me.to_string() }) {
        leave(&client, &leaving).await;
        return ("o app fechou".into(), false);
    }
    // Sem isso o Prose não acompanha as conversas (salas) e não avisa mensagens.
    if let Err(e) = client.rooms.start_observing_rooms().await {
        emit(Event::Notice(format!("conversas: {e:?}")));
    }
    // Este aparelho no OMEMO. A lista do Prose só traz os aparelhos com quem há
    // sessão (este nunca aparece nela): a identidade vem do repositório de chaves.
    {
        let others = client.account.load_device_infos().await.map(|d| d.iter().filter(|d| !d.is_this_device).count());
        let account = prose_core_client::dtos::AccountId::from(BareJid::from(me.clone()));
        // Registro do Prose ("omemo_local_device"), lido como JSON: os tipos dele são internos.
        let record = db.get::<_, serde_json::Value>("omemo_local_device", &account).await;
        match record {
            Ok(Some(record)) => match identity_fingerprint(&record) {
                Some(fingerprint) => {
                    emit(Event::OmemoDevice { fingerprint, devices: others.unwrap_or(0) + 1 });
                }
                None => crate::log("OMEMO: registro deste aparelho sem chave de identidade"),
            },
            Ok(None) => crate::log("OMEMO: este aparelho ainda não tem chaves"),
            Err(e) => crate::log(&format!("OMEMO: chaves deste aparelho: {e:?}")),
        }
    }
    if asked_to_stop(&stop) {
        leave(&client, &leaving).await;
        return left();
    }
    send_contacts(&client, &emit).await;
    send_requests(&client, &emit).await;
    send_blocked(&client, &emit).await;

    // Conversas já abertas, por endereço do contato.
    let mut rooms: HashMap<String, RoomEnvelope> = HashMap::new();
    // Mensagens já entregues à tela: o histórico e os avisos do Prose podem
    // trazer a mesma mensagem.
    let mut seen: HashSet<String> = HashSet::new();
    // O que a tela já tem (salas e OMEMO): só manda de novo o que mudou.
    // O que o painel da conta já mostra (só manda de novo quando muda).
    let mut last_account: Option<AccountView> = None;
    // Nossa foto, buscada no servidor: o Prose só guarda a dele na memória e,
    // ao abrir o app de novo (ex.: depois de atualizar), não pede a própria
    // foto; ela sumia do painel até ser trocada de novo.
    let own_photo = own_photo(&client, &me.to_string(), &dir.join("Conta")).await;
    send_account(&client, &emit, &mut last_account, &own_photo).await;
    // Conversas e salas que ainda vão carregar o histórico, uma por volta do
    // laço: entre uma e outra, o que a pessoa pede (enviar, reagir) é atendido.
    let mut pending: VecDeque<(String, RoomEnvelope)> = VecDeque::new();
    let mut shown = Shown { photo_dir: dir.join("Salas"), stop: stop.clone(), ..Shown::default() };
    // Avisos de sala (alguém entrou, saiu, mudou o status...) chegam aos montes;
    // marcam `dirty` e a releitura acontece no máximo a cada SIDEBAR_EVERY.
    let mut dirty = false;
    let mut tick = tokio::time::interval(SIDEBAR_EVERY);
    // Salas salvas da conta (XEP-0402, as mesmas do Gajim e do Conversations).
    let mut saved = match load_saved_rooms(&client).await {
        Ok(s) => s,
        Err(e) => {
            emit(Event::Notice(format!("salas salvas: {e}")));
            HashMap::new()
        }
    };
    sync_sidebar(&client, &mut rooms, &mut pending, &saved, &mut shown, &emit).await;
    let mut status_text = StatusText::default();
    // Envio recente feito daqui, por conversa (ver `own_send`).
    let mut sending: HashMap<String, std::time::Instant> = HashMap::new();
    if asked_to_stop(&stop) {
        leave(&client, &leaving).await;
        return left();
    }
    status_text.send(&client, false).await;
    // As marcadas para entrar sozinhas, e em que o Prose ainda não está, entram já.
    for (jid, conference) in &saved {
        if asked_to_stop(&stop) {
            break;
        }
        if matches!(conference.autojoin, Autojoin::True) && !rooms.contains_key(jid) {
            if let Ok(id) = BareJid::new(jid) {
                if let Err(e) = client.rooms.join_room(&MucId::from(id), conference.password.as_deref()).await {
                    emit(Event::Notice(format!("nao entrei em {jid}: {e}")));
                }
            }
        }
    }

    if asked_to_stop(&stop) {
        leave(&client, &leaving).await;
        return left();
    }
    // Estacionada (app fora da tela): o histórico da fila espera a volta, senão
    // cada conversa esgotaria os 15 s sem resposta.
    let mut parked = link.subscribe();
    loop {
        let is_parked = *parked.borrow_and_update();
        tokio::select! {
            // Em ordem: os avisos do Prose, a lista de salas, o que a pessoa
            // pede e, só sem nada disso, o histórico da próxima conversa da fila
            // (antes, a fila inteira vinha antes de tudo: ~80 s numa conta com
            // uma sala de servidor que não responde, e a reação esperava).
            biased;
            ev = prose_rx.recv() => {
                let Some(ev) = ev else { return ("o Prose parou".into(), false) };
                crate::log(&format!("prose: {}", format!("{ev:?}").split(['(', '{', ' ']).next().unwrap_or("?")));
                match ev {
                    ClientEvent::ConnectionStatusChanged { event: ConnectionEvent::Disconnect { error } } => {
                        leave(&client, &leaving).await;
                        return (error.map(|e| e.to_string()).unwrap_or_else(|| "desconectado".into()), false);
                    }
                    ClientEvent::ContactChanged { .. } | ClientEvent::ContactListChanged => {
                        send_contacts(&client, &emit).await;
                        // O Prose também muda o contato quando chega um pedido de
                        // presença; conferir aqui garante o painel com o app aberto.
                        send_requests(&client, &emit).await;
                    }
                    ClientEvent::PresenceSubRequestsChanged => send_requests(&client, &emit).await,
                    ClientEvent::BlockListChanged => send_blocked(&client, &emit).await,
                    ClientEvent::AccountInfoChanged => send_account(&client, &emit, &mut last_account, &own_photo).await,
                    ClientEvent::RoomChanged { r#type: ClientRoomEventType::ParticipantsChanged | ClientRoomEventType::AttributesChanged, .. }
                    | ClientEvent::SidebarChanged => dirty = true,
                    ClientEvent::RoomChanged { room, r#type: ClientRoomEventType::ComposingUsersChanged } => {
                        let generic = room.to_generic_room();
                        let names = generic.load_composing_users().await.unwrap_or_default();
                        emit(Event::Typing {
                            peer: generic.jid().to_string(),
                            names: names.into_iter().map(|p| p.name).collect(),
                        });
                    }
                    ClientEvent::RoomChanged { room, r#type: ClientRoomEventType::MessagesUpdated { message_ids } } => {
                        let generic = room.to_generic_room();
                        let peer = generic.jid().to_string();
                        let nick = own_nick(&room);
                        if let Ok(list) = generic.load_messages_with_ids(&message_ids).await {
                            let key = room_key(&room);
                            for m in list {
                                let mut line = to_line(m, &me, nick.as_deref());
                                mark_sticker(&mut line, &me, &key).await;
                                emit(Event::Updated { peer: peer.clone(), line });
                            }
                        }
                    }
                    ClientEvent::RoomChanged { room, r#type: ClientRoomEventType::MessagesDeleted { message_ids } } => {
                        let peer = room.to_generic_room().jid().to_string();
                        emit(Event::Deleted { peer, ids: message_ids.iter().map(|i| i.to_string()).collect() });
                    }
                    ClientEvent::RoomChanged { room, r#type: ClientRoomEventType::MessagesAppended { message_ids } } => {
                        let generic = room.to_generic_room();
                        let peer = generic.jid().to_string();
                        let nick = own_nick(&room);
                        rooms.insert(peer.clone(), room.clone());
                        // Conversa direta: o cadeado segue a última mensagem (de
                        // qualquer aparelho): veio cifrada, liga; veio sem cifra, desliga.
                        let mut follow: Option<bool> = None;
                        match generic.load_messages_with_ids(&message_ids).await {
                            Ok(list) => {
                                for m in list {
                                    if !seen.insert(format!("{:?}", m.id)) {
                                        continue;
                                    }
                                    let mut line = to_line(m, &me, nick.as_deref());
                                    if own_send(&line, sending.get(&peer)) {
                                        // O Prose grava o que este aparelho manda sem a marca
                                        // de cifrada, mesmo indo com OMEMO: vale o cadeado de
                                        // agora, e ele não muda (visto no log de 04/12: cada
                                        // envio com o cadeado ligado o desligava).
                                        line.encrypted = room.to_generic_room().encryption_enabled();
                                    } else if nick.is_none() && !line.body.is_empty() {
                                        follow = Some(line.encrypted);
                                    }
                                    mark_sticker(&mut line, &me, &room_key(&room)).await;
                                    let ok = if line.mine {
                                        emit(Event::Sent { to: peer.clone(), line })
                                    } else {
                                        emit(Event::Message { peer: peer.clone(), line })
                                    };
                                    if !ok {
                                        leave(&client, &leaving).await;
                                        return ("o app fechou".into(), false);
                                    }
                                }
                            }
                            Err(e) => { emit(Event::Notice(format!("mensagens: {e:?}"))); }
                        }
                        if let Some(on) = follow {
                            let now = rooms.get(&peer).is_some_and(|r| r.to_generic_room().encryption_enabled());
                            if on != now && is_direct(&peer, &rooms) {
                                match set_encryption(&client, &mut rooms, &peer, on).await {
                                    Ok(()) => {
                                        crate::omemo::decide(&peer);
                                        crate::log(&format!(
                                            "OMEMO {} na conversa com {peer}: a última mensagem veio {}",
                                            if on { "ligado" } else { "desligado" },
                                            if on { "cifrada" } else { "sem cifra" }
                                        ));
                                        emit_encryption(&rooms, [peer.as_str()], &emit);
                                    }
                                    Err(e) => crate::log(&format!("OMEMO: não acompanhei {peer}: {e}")),
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ = tick.tick(), if dirty => {
                dirty = false;
                sync_sidebar(&client, &mut rooms, &mut pending, &saved, &mut shown, &emit).await;
                // Salas em que acabamos de entrar: o Prose entrou sem a mensagem.
                status_text.send(&client, false).await;
            }
            cmd = commands.recv() => match cmd {
                None | Some(Command::Quit) => {
                    leave(&client, &leaving).await;
                    return ("saiu".into(), false);
                }
                Some(Command::Send { to, body, encrypt_new }) => {
                    sending.insert(to.clone(), std::time::Instant::now());
                    let was_new = !rooms.contains_key(&to);
                    if let Err(e) = send(&client, &mut rooms, &to, body, encrypt_new).await {
                        emit(Event::Notice(format!("nao enviei para {to}: {e}")));
                    }
                    if was_new && rooms.contains_key(&to) {
                        emit_encryption(&rooms, [to.as_str()], &emit);
                    }
                    // O "Voce: ..." aparece quando o Prose registra a mensagem (MessagesAppended).
                }
                Some(Command::SetEncryption { peer, on }) => {
                    match set_encryption(&client, &mut rooms, &peer, on).await {
                        Ok(()) => {
                            // Escolha da pessoa: o padrão não mexe mais nesta conversa.
                            crate::omemo::decide(&peer);
                            emit_encryption(&rooms, [peer.as_str()], &emit)
                        }
                        Err(e) => { emit(Event::Notice(format!("OMEMO: {e}"))); }
                    }
                }
                Some(Command::SetAvatar { path }) => {
                    match client.account.set_avatar_from_url(&path).await {
                        Ok(()) => { emit(Event::Notice("foto da conta trocada".into())); }
                        Err(e) => { emit(Event::Notice(format!("não troquei a foto: {e}"))); }
                    }
                    send_account(&client, &emit, &mut last_account, &own_photo).await;
                }
                Some(Command::SetName { name }) => {
                    // O vCard atual com só o nome trocado. O Prose (set_profile)
                    // gravava um vCard novo sem a FOTO, e o servidor (Prosody,
                    // mod_vcard_legacy) apagava a foto da conta junto: era por isso
                    // que ela sumia depois de "Salvar".
                    let r = async {
                        let profile = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Profile>();
                        let bare = BareJid::from(me.clone());
                        let mut vcard = profile.load_vcard_temp(bare).await.map_err(|e| e.to_string())?.unwrap_or_default();
                        vcard.fn_ = Some(name.clone());
                        vcard.nickname = Some(name.clone());
                        profile.publish_vcard_temp(vcard).await.map_err(|e| e.to_string())?;
                        profile.publish_nickname(Some(name.clone())).await.map_err(|e| e.to_string())
                    }.await;
                    let ok = r.is_ok();
                    emit(Event::Notice(match r {
                        Ok(()) => format!("nome trocado para {name}"),
                        Err(e) => format!("não troquei o nome: {e}"),
                    }));
                    send_account(&client, &emit, &mut last_account, &own_photo).await;
                    // Nas salas o apelido é o nome do perfil, escolhido pelo
                    // Prose ao entrar (ele não troca apelido numa sala já
                    // aberta). Com o nome novo já valendo para ele, a conexão
                    // recomeça e ele entra de novo nas salas com esse nome.
                    if ok && in_rooms(&client).await > 0 {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let now = client.account.account_info().await.map(|i| i.name).unwrap_or_default();
                        if now.trim() == name.trim() {
                            leave(&client, &leaving).await;
                            return (NAME_CHANGED.into(), false);
                        }
                        emit(Event::Notice("nas salas, o nome novo vale a partir da próxima conexão".into()));
                    }
                }
                Some(Command::SetAvailability { state }) => {
                    let availability = match state.as_str() {
                        "ausente" => Availability::Away,
                        "nao perturbe" => Availability::DoNotDisturb,
                        _ => Availability::Available,
                    };
                    if let Err(e) = client.account.set_availability(availability).await {
                        emit(Event::Notice(format!("não troquei o status: {e}")));
                    }
                    // O Prose mandou a presença sem a mensagem: vai de novo com ela.
                    if !crate::status_text().is_empty() {
                        status_text.send(&client, true).await;
                    }
                    send_account(&client, &emit, &mut last_account, &own_photo).await;
                }
                Some(Command::SetStatusText) => status_text.send(&client, true).await,
                Some(Command::ApprovePresence { jid }) => {
                    let r = async {
                        let id = user_id(&jid)?;
                        client.contact_list.approve_presence_sub_request(&PresenceSubRequestId::from(id.clone()))
                            .await.map_err(|e| format!("{e:?}"))?;
                        // Também pede para ver a presença dele (o Prose põe o contato na lista).
                        client.contact_list.add_contact(&id).await.map_err(|e| format!("{e:?}"))
                    }.await;
                    emit(Event::Notice(match r {
                        Ok(()) => format!("{jid} agora pode ver quando voce esta online; pedi para ver o dele tambem"),
                        Err(e) => format!("nao consegui aprovar {jid}: {e}"),
                    }));
                }
                Some(Command::DenyPresence { jid }) => {
                    let r = async {
                        let id = user_id(&jid)?;
                        client.contact_list.deny_presence_sub_request(&PresenceSubRequestId::from(id))
                            .await.map_err(|e| format!("{e:?}"))
                    }.await;
                    emit(Event::Notice(match r {
                        Ok(()) => format!("pedido de {jid} recusado"),
                        Err(e) => format!("nao consegui recusar {jid}: {e}"),
                    }));
                }
                Some(Command::JoinRoom { jid, password }) => {
                    let r = async {
                        let id = BareJid::new(jid.trim()).map_err(|e| format!("endereco invalido: {e}"))?;
                        client.rooms.join_room(&MucId::from(id), password.as_deref()).await.map_err(|e| {
                            let text = format!("{e}");
                            if text.contains("NotAuthorized") || text.contains("not-authorized") {
                                "a sala pede senha (escreva no campo Senha e toque em Entrar)".to_string()
                            } else {
                                text
                            }
                        })
                    }.await;
                    match r {
                        // A sala aparece pelo SidebarChanged; fica salva na conta,
                        // para entrar sozinha (aqui e nos outros clientes).
                        Ok(_) => {
                            if let Err(e) = save_room(&client, &mut saved, jid.trim(), true).await {
                                emit(Event::Notice(format!("nao salvei a sala {jid}: {e}")));
                            }
                        }
                        Err(e) => { emit(Event::RoomNotice(format!("Não entrei em {jid}: {e}"))); }
                    }
                }
                Some(Command::Composing { peer, on }) => {
                    if let Some(room) = rooms.get(&peer) {
                        let _ = room.to_generic_room().set_user_is_composing(on).await;
                    }
                }
                Some(Command::SendFile { to, path, encrypt_new, sticker }) => {
                    sending.insert(to.clone(), std::time::Instant::now());
                    match send_file(&client, &mut rooms, &to, &path, encrypt_new, sticker).await {
                        Ok(_) if sticker => { emit(Event::Notice("figurinha enviada".into())); }
                        Ok(name) => { emit(Event::Notice(format!("{name} enviado"))); }
                        Err(e) if sticker => { emit(Event::Notice(format!("não enviei a figurinha: {e}"))); }
                        Err(e) => { emit(Event::Notice(format!("não enviei o arquivo: {e}"))); }
                    }
                    if !sticker {
                        let _ = std::fs::remove_file(&path);
                    }
                }
                Some(Command::React { peer, id, emoji }) => {
                    let r = match rooms.get(&peer) {
                        Some(room) => room
                            .to_generic_room()
                            .toggle_reaction_to_message(prose_core_client::dtos::MessageId::from(id), prose_core_client::dtos::Emoji::from(emoji))
                            .await
                            .map_err(|e| format!("{e}")),
                        None => Err("conversa não encontrada".into()),
                    };
                    if let Err(e) = r {
                        emit(Event::Notice(format!("não reagi: {e}")));
                    }
                }
                Some(Command::Edit { peer, id, text }) => {
                    let r = match rooms.get(&peer) {
                        Some(room) => room
                            .to_generic_room()
                            .update_message(
                                prose_core_client::dtos::MessageId::from(id),
                                SendMessageRequest { body: Some(SendMessageRequestBody { text: text.into() }), attachments: vec![] },
                            )
                            .await
                            .map_err(|e| format!("{e}")),
                        None => Err("conversa não encontrada".into()),
                    };
                    if let Err(e) = r {
                        emit(Event::Notice(format!("não corrigi a mensagem: {e}")));
                    }
                }
                Some(Command::MarkRead { peer, id }) => {
                    if let Some(room) = rooms.get(&peer) {
                        // Leitura sincronizada entre os nossos aparelhos (o Prose cuida).
                        let _ = room.to_generic_room().mark_as_read().await;
                        if matches!(room, RoomEnvelope::DirectMessage(_)) {
                            send_displayed(&client, &me, &peer, &id).await;
                        }
                    }
                }
                Some(Command::Retract { peer, id }) => {
                    let r = match rooms.get(&peer) {
                        Some(room) => room
                            .to_generic_room()
                            .retract_message(prose_core_client::dtos::MessageId::from(id))
                            .await
                            .map_err(|e| format!("{e}")),
                        None => Err("conversa não encontrada".into()),
                    };
                    if let Err(e) = r {
                        emit(Event::Notice(format!("não retirei a mensagem: {e}")));
                    }
                }
                Some(Command::LoadDevices { peer }) => {
                    let devices = match user_id(&peer) {
                        Ok(id) => client.user_data.load_user_device_infos(&id).await.unwrap_or_default(),
                        Err(_) => Vec::new(),
                    };
                    let devices = devices
                        .iter()
                        .map(|d| {
                            let trust = match format!("{:?}", d.trust).as_str() {
                                "Verified" => "verificado",
                                "Trusted" => "confiável",
                                "Untrusted" => "não confiável",
                                _ => "ainda não decidido",
                            };
                            (d.fingerprint(), trust.to_string(), d.is_active)
                        })
                        .collect();
                    emit(Event::PeerDevices { peer, devices });
                }
                Some(Command::SearchRooms { server }) => {
                    match search_rooms(&client, &me, &server).await {
                        Ok((place, rooms)) => { emit(Event::RoomSearch { place, rooms }); }
                        Err(e) => { emit(Event::RoomNotice(format!("Busca de salas: {e}"))); }
                    }
                }
                Some(Command::LeaveRoom { jid, forget }) => {
                    let r = match rooms.get(&jid) {
                        Some(room) => {
                            let id = room.to_generic_room().jid().clone();
                            client.sidebar.remove_from_sidebar(&id).await.map_err(|e| format!("{e}"))
                        }
                        None if saved.contains_key(&jid) => Ok(()),
                        None => Err("sala desconhecida".to_string()),
                    };
                    match r {
                        Ok(()) => {
                            rooms.remove(&jid);
                            // Esquecer: sai da lista salva. Só sair: continua salva,
                            // sem entrar sozinha (nem aqui nem nos outros clientes).
                            let kept = if forget {
                                forget_room(&client, &mut saved, &jid).await
                            } else if saved.contains_key(&jid) {
                                save_room(&client, &mut saved, &jid, false).await
                            } else {
                                Ok(())
                            };
                            if let Err(e) = kept {
                                emit(Event::Notice(format!("lista de salas salvas: {e}")));
                            }
                            sync_sidebar(&client, &mut rooms, &mut pending, &saved, &mut shown, &emit).await;
                        }
                        Err(e) => { emit(Event::RoomNotice(format!("Não saí de {jid}: {e}"))); }
                    }
                }
                Some(Command::Block { jid, block }) => {
                    let r = async {
                        let id = user_id(&jid)?;
                        if block {
                            client.block_list.block_user(&id).await
                        } else {
                            client.block_list.unblock_user(&id).await
                        }
                        .map_err(|e| format!("{e:?}"))
                    }
                    .await;
                    crate::log(&format!("bloqueio: {} {jid}: {}", if block { "bloquear" } else { "desbloquear" }, if r.is_ok() { "ok" } else { "falhou" }));
                    emit(Event::Notice(match r {
                        Ok(()) if block => format!("{jid} bloqueado: nada dele chega mais"),
                        Ok(()) => format!("{jid} desbloqueado"),
                        Err(e) => format!("não {} {jid}: {e}", if block { "bloqueei" } else { "desbloqueei" }),
                    }));
                    send_blocked(&client, &emit).await;
                }
                Some(Command::RemoveContact { jid, roster }) => {
                    let r = async {
                        if roster {
                            let id = user_id(&jid)?;
                            client.contact_list.remove_contact(&id).await.map_err(|e| format!("{e:?}"))?;
                        }
                        if let Some(room) = rooms.remove(&jid) {
                            let id = room.to_generic_room().jid().clone();
                            client.sidebar.remove_from_sidebar(&id).await.map_err(|e| format!("{e}"))?;
                        }
                        Ok::<(), String>(())
                    }
                    .await;
                    emit(Event::Notice(match r {
                        Ok(()) if roster => format!("{jid} saiu da sua lista de contatos"),
                        Ok(()) => format!("conversa com {jid} fechada"),
                        Err(e) => format!("não removi {jid}: {e}"),
                    }));
                }
                Some(Command::RequestPresence { jid }) => {
                    let r = async {
                        let id = user_id(&jid)?;
                        client.contact_list.add_contact(&id).await.map_err(|e| format!("{e:?}"))
                    }.await;
                    emit(Event::Notice(match r {
                        Ok(()) => format!("pedido enviado: {jid} precisa aceitar para voce ver quando esta online"),
                        Err(e) => format!("pedido para {jid} nao foi enviado: {e}"),
                    }));
                }
            },
            _ = parked.changed(), if is_parked => {}
            _ = std::future::ready(()), if !pending.is_empty() && !is_parked => {
                if let Some((peer, room)) = pending.pop_front() {
                    load_history(&me, &peer, &room, &mut seen, &emit).await;
                }
            }
        }
    }
}

/// A conversa com `to` (começa uma, se ainda não existe). Devolve se é nova.
async fn ensure_room(client: &Client, rooms: &mut HashMap<String, RoomEnvelope>, to: &str) -> Result<bool, String> {
    if rooms.contains_key(to) {
        return Ok(false);
    }
    let id = user_id(to)?;
    let room_id = client.rooms.start_conversation(&[id]).await.map_err(|e| format!("{e:?}"))?;
    let room = client
        .sidebar
        .sidebar_items()
        .await
        .into_iter()
        .find(|item| item.room.to_generic_room().jid() == &room_id)
        .ok_or("conversa nao apareceu na lista")?
        .room;
    rooms.insert(to.to_string(), room);
    Ok(true)
}

/// Liga ou desliga o OMEMO da conversa (o Prose guarda e sincroniza a escolha).
async fn set_encryption(client: &Client, rooms: &mut HashMap<String, RoomEnvelope>, peer: &str, on: bool) -> Result<(), String> {
    ensure_room(client, rooms, peer).await?;
    let room = rooms.get(peer).ok_or("conversa sumiu")?;
    room.to_generic_room().set_encryption_enabled(on).await;
    Ok(())
}

async fn send(
    client: &Client,
    rooms: &mut HashMap<String, RoomEnvelope>,
    to: &str,
    body: String,
    encrypt_new: bool,
) -> Result<(), String> {
    if ensure_room(client, rooms, to).await? && encrypt_new {
        set_encryption(client, rooms, to, true).await?;
    }
    let room = rooms.get(to).ok_or("conversa sumiu")?;
    room.to_generic_room()
        .send_message(SendMessageRequest {
            body: Some(SendMessageRequestBody { text: body.into() }),
            attachments: vec![],
        })
        .await
        .map_err(|e| format!("{e:?}"))
}

/// Envia um arquivo (XEP-0363) e manda a mensagem com o endereço dele, como
/// o Conversations e o Gajim mostram (texto = endereço, mais o anexo OOB).
async fn send_file(
    client: &Client,
    rooms: &mut HashMap<String, RoomEnvelope>,
    to: &str,
    path: &std::path::Path,
    encrypt_new: bool,
    sticker: bool,
) -> Result<String, String> {
    use prose_core_client::dtos::{Attachment, AttachmentType};
    let data = std::fs::read(path).map_err(|e| format!("ler o arquivo: {e}"))?;
    let original = path.file_name().and_then(|n| n.to_str()).unwrap_or("arquivo");
    let original = original.strip_prefix(crate::ATTACH_PREFIX).unwrap_or(original).to_string();
    // Figurinha vai como está: reduzir viraria JPEG (sem transparência) e o
    // GIF perderia a animação.
    let (name, data) = if sticker {
        (original, data)
    } else {
        tokio::task::spawn_blocking(move || crate::upload::shrink_photo(&original, data))
            .await
            .map_err(|e| format!("{e}"))?
    };
    if ensure_room(client, rooms, to).await? && encrypt_new {
        set_encryption(client, rooms, to, true).await?;
    }
    // Conversa com OMEMO: o arquivo vai cifrado (XEP-0454), como no
    // Conversations e no Gajim; o servidor só guarda bytes sem sentido.
    let encrypted = rooms.get(to).is_some_and(|r| r.to_generic_room().encryption_enabled());
    let (data, fragment) = if encrypted {
        let (cipher, fragment) = tokio::task::spawn_blocking(move || crate::upload::encrypt(&data).map(|(c, f)| (c, Some(f))))
            .await
            .map_err(|e| format!("{e}"))??;
        (cipher, fragment)
    } else {
        (data, None)
    };
    let kind = if encrypted { "application/octet-stream" } else { crate::upload::media_type(&name) };
    let mime: mime::Mime = kind.parse().map_err(|e| format!("tipo: {e}"))?;
    let size = data.len() as u64;
    crate::log(&format!("arquivo: {name} ({size} bytes, {kind}{})", if encrypted { ", cifrado" } else { "" }));
    let slot = client
        .uploads
        .request_upload_slot(&name, size, Some(mime.clone()))
        .await
        .map_err(|e| format!("o servidor não deu lugar para o arquivo: {e}"))?;
    let url = slot.upload_url.to_string();
    let headers: Vec<(String, String)> = slot.upload_headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
    let content_type = kind.to_string();
    tokio::task::spawn_blocking(move || crate::upload::put(&url, &headers, &content_type, &data))
        .await
        .map_err(|e| format!("{e}"))??;
    let room = rooms.get(to).ok_or("conversa sumiu")?;
    if let Some(fragment) = fragment {
        // Só o endereço aesgcm:// (com a chave depois do #) na mensagem
        // cifrada; sem anexo OOB, que iria sem criptografia.
        let download = slot.download_url.to_string();
        let link = format!("aesgcm://{}#{fragment}", download.split_once("://").map(|(_, r)| r).unwrap_or(&download));
        if sticker {
            crate::sticker::expect_outgoing(to, &link, true);
        }
        room.to_generic_room()
            .send_message(SendMessageRequest { body: Some(SendMessageRequestBody { text: link.into() }), attachments: vec![] })
            .await
            .map_err(|e| format!("{e:?}"))?;
        return Ok(name);
    }
    let r#type = if kind.starts_with("image/") { AttachmentType::Image { thumbnail: None } } else { AttachmentType::File };
    if sticker {
        crate::sticker::expect_outgoing(to, &slot.download_url.to_string(), false);
    }
    room.to_generic_room()
        .send_message(SendMessageRequest {
            body: Some(SendMessageRequestBody { text: slot.download_url.to_string().into() }),
            attachments: vec![Attachment {
                r#type,
                url: slot.download_url.clone(),
                media_type: mime,
                file_name: name.clone(),
                file_size: Some(size),
            }],
        })
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(name)
}

/// Quanto esperar cada serviço responder na busca de salas.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(10);
/// Quantos serviços de um servidor consultar, no máximo.
const SEARCH_SERVICES: usize = 6;

/// Salas públicas (XEP-0045, 6.3: disco#items no serviço de salas).
/// `server` pode ser o próprio serviço ("conference.servidor.org") ou o
/// servidor ("servidor.org"): aí procura nos serviços que ele anuncia, os de
/// nome de sala primeiro. Vazio: o servidor da conta.
async fn search_rooms(client: &Client, me: &UserId, server: &str) -> Result<(String, Vec<(String, String)>), String> {
    use prose_xmpp::mods;
    let server = server.trim().trim_start_matches("xmpp:").trim_end_matches('/').to_lowercase();
    let server = if server.is_empty() { me.to_string().rsplit('@').next().unwrap_or_default().to_string() } else { server };
    let domain = BareJid::new(&server).map_err(|e| format!("endereço inválido ({server}): {e}"))?;
    let xmpp = client.debug.xmpp_client();
    let muc = xmpp.get_mod::<mods::MUC>();

    let rooms_at = |service: BareJid| {
        let muc = muc.clone();
        async move {
            match tokio::time::timeout(SEARCH_TIMEOUT, muc.load_public_rooms(&service)).await {
                Ok(Ok(list)) => list
                    .into_iter()
                    .filter(|r| r.jid.node().is_some())
                    .map(|r| {
                        let jid = r.jid.to_bare().to_string();
                        (jid.clone(), r.name.filter(|n| !n.trim().is_empty()).unwrap_or(jid))
                    })
                    .collect(),
                _ => Vec::new(),
            }
        }
    };

    // O endereço já é um serviço de salas?
    let direct: Vec<(String, String)> = rooms_at(domain.clone()).await;
    if !direct.is_empty() {
        return Ok((server, direct));
    }

    let caps = xmpp.get_mod::<mods::Caps>();
    let items = match tokio::time::timeout(SEARCH_TIMEOUT, caps.query_disco_items(domain.clone(), None)).await {
        Ok(Ok(items)) => items,
        Ok(Err(e)) => return Err(format!("{server}: {e}")),
        Err(_) => return Err(format!("{server} não respondeu")),
    };
    let mut services: Vec<BareJid> =
        items.items.into_iter().map(|i| i.jid.to_bare()).filter(|j| j.node().is_none() && *j != domain).collect();
    let likely = |j: &BareJid| {
        let s = j.to_string();
        !["conference.", "muc.", "chat.", "rooms.", "salas.", "groups.", "group."].iter().any(|p| s.starts_with(p))
    };
    services.sort_by_key(likely);
    services.dedup();

    let mut found = Vec::new();
    let mut places = Vec::new();
    for service in services.into_iter().take(SEARCH_SERVICES) {
        let rooms = rooms_at(service.clone()).await;
        if !rooms.is_empty() {
            places.push(service.to_string());
            found.extend(rooms);
        }
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    let place = if places.is_empty() { server } else { places.join(", ") };
    Ok((place, found))
}

/// Participantes por nome, o nosso primeiro.
fn participant_names(list: &[prose_core_client::dtos::ParticipantInfo]) -> Vec<String> {
    let mut names: Vec<(bool, String)> = list
        .iter()
        .map(|p| {
            let name = p.name.trim();
            let name = if name.is_empty() { p.id.to_string().rsplit('/').next().unwrap_or_default().to_string() } else { name.to_string() };
            (!p.is_self, if p.is_self { format!("{name} (você)") } else { name })
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    names.into_iter().map(|(_, n)| n).collect()
}

/// De quanto em quanto, no máximo, a lista de salas é relida quando o Prose
/// avisa mudanças (antes: a cada aviso, várias vezes por minuto, e a tela
/// redesenhava as listas inteiras).
const SIDEBAR_EVERY: Duration = Duration::from_secs(3);

/// O que já foi mandado à tela, para não repetir o que não mudou.
#[derive(Default)]
struct Shown {
    /// O app pediu o fim: a carga para na próxima conversa.
    stop: connector::Leaving,
    rooms: Option<Vec<RoomInfo>>,
    encryption: HashMap<String, bool>,
    /// Foto de cada sala (já consultada; `None`: a sala não tem foto).
    photos: HashMap<String, Option<PathBuf>>,
    /// Onde gravar as fotos das salas.
    photo_dir: PathBuf,
    /// Conversas já olhadas nesta conexão para o OMEMO por padrão.
    omemo_checked: std::collections::HashSet<String>,
}

/// Foto da sala: o vCard dela (XEP-0486, vcard-temp no endereço da sala).
/// Grava os bytes como vieram (JPEG ou PNG: o XAML abre os dois), com o nome
/// pelo conteúdo, para uma foto nova não ficar escondida atrás da antiga.
async fn room_photo(client: &Client, jid: &str, dir: &std::path::Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let room = BareJid::new(jid).ok()?;
    let profile = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Profile>();
    let vcard = match tokio::time::timeout(Duration::from_secs(8), profile.load_vcard_temp(room)).await {
        Ok(Ok(Some(v))) => v,
        _ => return None,
    };
    // Só a foto embutida; endereço externo (URI) fica de fora.
    let prose_xmpp::stanza::vcard::Image::Binary(mime, data) = vcard.photo? else { return None };
    let bytes = data.data().ok()?;
    if bytes.is_empty() {
        return None;
    }
    let ext = if mime.contains("png") { "png" } else { "jpg" };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let path = dir.join(format!("{:016x}.{ext}", hasher.finish()));
    if !path.exists() {
        std::fs::create_dir_all(dir).ok()?;
        std::fs::write(&path, &bytes[..]).ok()?;
    }
    Some(path)
}

/// Impressão digital da chave de identidade (como o Prose e o Conversations:
/// os bytes da chave pública sem o primeiro, em hexadecimal).
fn identity_fingerprint(record: &serde_json::Value) -> Option<String> {
    let key = &record["identity_key_pair"]["identity_key"];
    let bytes: Vec<u8> = key.as_array()?.iter().map(|b| b.as_u64().map(|v| v as u8)).collect::<Option<_>>()?;
    (bytes.len() > 1).then(|| bytes[1..].iter().map(|b| format!("{b:02x}")).collect())
}

/// Nosso apelido, se a conversa for uma sala de grupo.
fn own_nick(room: &RoomEnvelope) -> Option<String> {
    (!matches!(room, RoomEnvelope::DirectMessage(_))).then(|| room.to_generic_room().user_nickname().to_string())
}

/// Salas salvas da conta (XEP-0402), por endereço da sala.
async fn load_saved_rooms(client: &Client) -> Result<HashMap<String, Conference>, String> {
    let bookmarks = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Bookmark2>();
    let list = bookmarks.load_bookmarks().await.map_err(|e| e.to_string())?;
    Ok(list.into_iter().map(|b| (b.jid.to_bare().to_string(), b.conference)).collect())
}

/// Salva (ou atualiza) a sala na lista da conta, mantendo nome, apelido e
/// senha que outro cliente tenha posto.
async fn save_room(client: &Client, saved: &mut HashMap<String, Conference>, jid: &str, autojoin: bool) -> Result<(), String> {
    let id = BareJid::new(jid).map_err(|e| format!("endereco invalido: {e}"))?;
    let mut conference = saved.get(jid).cloned().unwrap_or_default();
    conference.autojoin = if autojoin { Autojoin::True } else { Autojoin::False };
    let bookmarks = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Bookmark2>();
    bookmarks.publish_bookmark(jid::Jid::from(id), conference.clone()).await.map_err(|e| e.to_string())?;
    saved.insert(jid.to_string(), conference);
    Ok(())
}

async fn forget_room(client: &Client, saved: &mut HashMap<String, Conference>, jid: &str) -> Result<(), String> {
    let id = BareJid::new(jid).map_err(|e| format!("endereco invalido: {e}"))?;
    let bookmarks = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Bookmark2>();
    bookmarks.retract_bookmark(jid::Jid::from(id)).await.map_err(|e| e.to_string())?;
    saved.remove(jid);
    Ok(())
}

/// Lista de salas para a tela (as de agora e as salvas) e as últimas
/// mensagens de cada conversa que ainda não foi carregada (no login, todas;
/// depois, só as novas, como uma sala em que acabou de entrar).
async fn sync_sidebar(
    client: &Client,
    rooms: &mut HashMap<String, RoomEnvelope>,
    pending: &mut VecDeque<(String, RoomEnvelope)>,
    saved: &HashMap<String, Conference>,
    shown: &mut Shown,
    emit: &impl Fn(Event) -> bool,
) {
    let items = client.sidebar.sidebar_items().await;
    // Fotos das salas: uma consulta por sala e por conexão (o Prose não busca).
    for item in items.iter().filter(|i| !matches!(i.room, RoomEnvelope::DirectMessage(_))) {
        let jid = item.room.to_generic_room().jid().to_string();
        if asked_to_stop(&shown.stop) {
            return;
        }
        if !shown.photos.contains_key(&jid) {
            let photo = room_photo(client, &jid, &shown.photo_dir).await;
            crate::log(&format!(
                "foto da sala {jid}: {}",
                photo.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "sem foto no vCard".into())
            ));
            shown.photos.insert(jid, photo);
        }
    }
    let mut groups: Vec<RoomInfo> = items
        .iter()
        .filter(|i| !matches!(i.room, RoomEnvelope::DirectMessage(_)))
        .map(|i| {
            let generic = i.room.to_generic_room();
            let jid = generic.jid().to_string();
            RoomInfo {
                saved: saved.contains_key(&jid),
                jid,
                name: i.name.clone(),
                nick: generic.user_nickname().to_string(),
                members: generic.participants().len(),
                joined: true,
                participants: participant_names(&generic.participants()),
                omemo: matches!(i.room, RoomEnvelope::Group(_) | RoomEnvelope::PrivateChannel(_)),
                subject: generic.subject().or_else(|| generic.description()).unwrap_or_default(),
                avatar: None,
            }
        })
        .collect();
    for (jid, conference) in saved {
        if !groups.iter().any(|g| &g.jid == jid) {
            groups.push(RoomInfo {
                jid: jid.clone(),
                name: conference.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| jid.clone()),
                nick: conference.nick.clone().unwrap_or_default(),
                members: 0,
                joined: false,
                saved: true,
                participants: Vec::new(),
                omemo: false,
                subject: String::new(),
                avatar: None,
            });
        }
    }
    for g in &mut groups {
        g.avatar = shown.photos.get(&g.jid).cloned().flatten();
    }
    if shown.rooms.as_ref() != Some(&groups) {
        shown.rooms = Some(groups.clone());
        emit(Event::Rooms(groups));
    }
    let all: Vec<String> = items.iter().map(|i| i.room.to_generic_room().jid().to_string()).collect();
    // Conversas novas vão para a fila do histórico: as particulares primeiro.
    let mut fresh: Vec<(String, RoomEnvelope)> = Vec::new();
    for item in items {
        let peer = item.room.to_generic_room().jid().to_string();
        if rooms.contains_key(&peer) {
            continue;
        }
        rooms.insert(peer.clone(), item.room.clone());
        fresh.push((peer, item.room));
    }
    fresh.sort_by_key(|(_, room)| !matches!(room, RoomEnvelope::DirectMessage(_)));
    pending.extend(fresh);
    // OMEMO por padrão, como o Conversations: conversa particular ainda não
    // decidida (nova, chegou de alguém ou já existia) e com OMEMO desligado
    // ganha o OMEMO, se o contato publica aparelhos. Mexer no cadeado decide.
    if crate::load_setting(crate::OMEMO_DEFAULT, true) {
        for peer in &all {
            let Some(room @ RoomEnvelope::DirectMessage(_)) = rooms.get(peer) else { continue };
            if crate::omemo::is_decided(peer) {
                continue;
            }
            if room.to_generic_room().encryption_enabled() {
                crate::omemo::decide(peer);
                continue;
            }
            if !shown.omemo_checked.insert(peer.clone()) {
                continue;
            }
            if crate::omemo::has_devices(client, peer).await {
                room.to_generic_room().set_encryption_enabled(true).await;
                crate::omemo::decide(peer);
                crate::log(&format!("OMEMO ligado por padrão na conversa com {peer}"));
            }
        }
    }
    // OMEMO de cada conversa (pode ter mudado por outro aparelho): só o que mudou.
    let changed: Vec<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|p| match rooms.get(*p) {
            Some(room @ RoomEnvelope::DirectMessage(_)) => {
                let on = room.to_generic_room().encryption_enabled();
                shown.encryption.insert(p.to_string(), on) != Some(on)
            }
            _ => false,
        })
        .collect();
    emit_encryption(rooms, changed, emit);
}

/// Quanto esperar o histórico de uma conversa (uma sala de servidor que não
/// responde segurava a fila inteira; visto no log de 05/12: 22 s numa só).
/// Desistir no meio não perde mensagem cifrada: a chave fica guardada no
/// momento em que abre (omemo_keys.rs).
const HISTORY_WAIT: Duration = Duration::from_secs(15);

/// Histórico de uma conversa da fila, para a tela.
async fn load_history(me: &UserId, peer: &str, room: &RoomEnvelope, seen: &mut HashSet<String>, emit: &impl Fn(Event) -> bool) {
    let nick = own_nick(room);
    let generic = room.to_generic_room();
    match tokio::time::timeout(HISTORY_WAIT, generic.load_latest_messages()).await {
        Ok(Ok(set)) => {
            let skip = set.messages.len().saturating_sub(HISTORY);
            let mut messages: Vec<Line> = set
                .messages
                .into_iter()
                .skip(skip)
                .filter(|m| seen.insert(format!("{:?}", m.id)))
                .map(|m| to_line(m, me, nick.as_deref()))
                .collect();
            let key = room_key(room);
            for line in &mut messages {
                mark_sticker(line, me, &key).await;
            }
            if !messages.is_empty() {
                emit(Event::History { peer: peer.to_string(), messages });
            }
        }
        Ok(Err(e)) => {
            emit(Event::Notice(format!("historico de {peer}: {e:?}")));
        }
        Err(_) => crate::log(&format!("histórico de {peer}: sem resposta em {} s, segue sem ele", HISTORY_WAIT.as_secs())),
    }
}

/// Avisa a tela do OMEMO (ligado ou não) das conversas particulares indicadas.
fn emit_encryption<'a>(
    rooms: &HashMap<String, RoomEnvelope>,
    peers: impl IntoIterator<Item = &'a str>,
    emit: &impl Fn(Event) -> bool,
) {
    let states: HashMap<String, bool> = peers
        .into_iter()
        .filter_map(|p| match rooms.get(p) {
            Some(room @ (RoomEnvelope::DirectMessage(_) | RoomEnvelope::Group(_) | RoomEnvelope::PrivateChannel(_))) => {
                Some((p.to_string(), room.to_generic_room().encryption_enabled()))
            }
            _ => None,
        })
        .collect();
    if !states.is_empty() {
        emit(Event::Encryption(states));
    }
}

/// Texto reserva que os clientes mandam junto de uma mensagem OMEMO; se é o
/// que sobrou, a mensagem não foi aberta (não veio cifrada para este aparelho).
fn is_omemo_fallback(body: &str) -> bool {
    let b = body.trim().to_lowercase();
    [
        "i sent you an omemo encrypted message",
        "this message is omemo encrypted",
        "you received a message encrypted with omemo",
        "message failed to decrypt",
        "omemo encrypted message",
    ]
    .iter()
    .any(|p| b.contains(p))
        && b.len() < 400
}

/// `nick`: nosso apelido, em salas (lá o autor pode vir como "sala/apelido").
fn is_direct(peer: &str, rooms: &HashMap<String, RoomEnvelope>) -> bool {
    rooms.get(peer).is_some_and(|r| matches!(r, RoomEnvelope::DirectMessage(_)))
}

/// Corpo de uma mensagem cifrada que não veio para este aparelho. A tela troca
/// por uma linha curta.
pub const OMEMO_UNREADABLE: &str = "\u{1F512}\u{2060}omemo-nao-abriu";

fn to_line(m: prose_core_client::dtos::Message, me: &UserId, nick: Option<&str>) -> Line {
    let mine = match &m.from.id {
        ParticipantId::User(u) => u == me,
        ParticipantId::Occupant(o) => nick.is_some_and(|n| o.to_string().rsplit_once('/').is_some_and(|(_, r)| r == n)),
    };
    let author = (nick.is_some() && !mine).then(|| {
        let name = m.from.name.trim();
        if name.is_empty() {
            m.from.id.to_string().rsplit('/').next().unwrap_or_default().to_string()
        } else {
            name.to_string()
        }
    });
    let is_me = |id: &ParticipantId| match id {
        ParticipantId::User(u) => u == me,
        ParticipantId::Occupant(o) => nick.is_some_and(|n| o.to_string().rsplit_once('/').is_some_and(|(_, r)| r == n)),
    };
    let reactions = m
        .reactions
        .iter()
        .filter(|r| !r.from.is_empty())
        .map(|r| (r.emoji.to_string(), r.from.len(), r.from.iter().any(|f| is_me(&f.id))))
        .collect();
    let reply = m.reply_to.as_ref().map(|r| {
        let who = if r.sender.name.trim().is_empty() { r.sender.id.to_string() } else { r.sender.name.clone() };
        (who, r.body.clone().unwrap_or_default())
    });
    let body = if m.flags.is_encrypted && is_omemo_fallback(&m.body.raw) {
        // O histórico relido traz as mesmas mensagens: uma linha por mensagem.
        if crate::omemo::first_time(&m.id.to_string()) {
            crate::log(&format!("OMEMO: mensagem {} não abriu neste aparelho (veio só o texto reserva), de {} em {}", m.id, m.from.id.to_string(), m.timestamp.format("%d/%m %H:%M UTC")));
        }
        OMEMO_UNREADABLE.to_string()
    } else {
        m.body.raw
    };
    let sticker = crate::sticker::is_sticker_url(&body);
    Line {
        mine,
        encrypted: m.flags.is_encrypted,
        sticker,
        delivered: m.flags.is_delivered,
        read: m.flags.is_read,
        edited: m.flags.is_edited,
        pending: false,
        body,
        stamp: m.timestamp.timestamp(),
        author,
        id: m.id.to_string(),
        reactions,
        reply,
    }
}

/// Dados da nossa conta para o painel (só quando mudam).
/// Nossa foto (XEP-0084) baixada do servidor para `dir`, com o arquivo
/// guardado de uma vez para a outra (sem rede, fica a última que baixou).
async fn own_photo(client: &Client, jid: &str, dir: &std::path::Path) -> Option<PathBuf> {
    let saved = || -> Option<PathBuf> {
        std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.is_file())
    };
    let me = BareJid::new(jid).ok()?;
    let profile = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::Profile>();
    let info = match tokio::time::timeout(Duration::from_secs(8), profile.load_latest_avatar_metadata(&me)).await {
        Ok(Ok(Some(info))) => info,
        Ok(Ok(None)) => {
            crate::log("foto da conta: o servidor diz que a conta não tem foto");
            return None;
        }
        Ok(Err(e)) => {
            crate::log(&format!("foto da conta: {e:?}"));
            return saved();
        }
        Err(_) => {
            crate::log("foto da conta: o servidor não respondeu");
            return saved();
        }
    };
    let id = info.id.to_string();
    let hex: xmpp_parsers::hashes::Sha1HexAttribute = id.parse().ok()?;
    let path = dir.join(format!("{id}.jpg"));
    crate::log(&format!("foto da conta no servidor: {id}"));
    if path.exists() {
        return Some(path);
    }
    let data = match tokio::time::timeout(Duration::from_secs(15), profile.load_avatar_image(me, &hex)).await {
        Ok(Ok(Some(d))) => d,
        _ => return saved(),
    };
    let bytes = data.data().ok()?;
    if bytes.is_empty() {
        return saved();
    }
    // Uma foto só: apaga a anterior.
    if let Ok(entries) = std::fs::read_dir(dir) {
        entries.filter_map(|e| e.ok()).for_each(|e| {
            let _ = std::fs::remove_file(e.path());
        });
    }
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, &bytes[..]).ok()?;
    crate::log(&format!("foto da conta baixada do servidor ({} bytes)", bytes.len()));
    Some(path)
}

async fn send_account(
    client: &Client,
    emit: &impl Fn(Event) -> bool,
    last: &mut Option<AccountView>,
    own_photo: &Option<PathBuf>,
) {
    let info = match client.account.account_info().await {
        Ok(i) => i,
        Err(e) => {
            crate::log(&format!("conta: {e:?}"));
            return;
        }
    };
    let avatar = match &info.avatar {
        Some(a) => client.user_data.load_avatar(a).await.ok().flatten(),
        None => None,
    }
    .or_else(|| own_photo.clone());
    let view = AccountView {
        jid: info.id.to_string(),
        name: info.name.clone(),
        availability: availability(&info.availability).to_string(),
        avatar,
    };
    if last.as_ref() != Some(&view) {
        *last = Some(view.clone());
        emit(Event::Account(view));
    }
}

async fn send_contacts(client: &Client, emit: &impl Fn(Event) -> bool) {
    match client.contact_list.load_contacts().await {
        Ok(list) => {
            let mut contacts = Vec::with_capacity(list.len());
            for c in &list {
                // O Prose baixa a foto (XEP-0084) e guarda; aqui só pede o arquivo.
                let avatar = match &c.avatar_bundle.avatar {
                    Some(a) => client.user_data.load_avatar(a).await.ok().flatten(),
                    None => None,
                };
                contacts.push(ContactInfo {
                    jid: c.id.to_string(),
                    name: c.name.clone(),
                    state: availability(&c.availability).to_string(),
                    avatar,
                });
            }
            // Diagnóstico das fotos: quem anuncia, quem tem arquivo (só quando muda).
            let summary: Vec<String> = list
                .iter()
                .zip(&contacts)
                .map(|(c, info)| {
                    let file = info.avatar.as_ref().map(|p| format!("{} (existe: {})", p.display(), p.exists()));
                    format!("{}: anuncia={} arquivo={}", c.id, c.avatar_bundle.avatar.is_some(), file.unwrap_or_else(|| "nenhum".into()))
                })
                .collect();
            static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
            let joined = summary.join(" | ");
            if let Ok(mut last) = LAST.lock() {
                if *last != joined {
                    crate::log(&format!("fotos: {joined}"));
                    *last = joined;
                }
            }
            emit(Event::Contacts(contacts));
        }
        Err(e) => {
            emit(Event::Notice(format!("contatos: {e:?}")));
        }
    }
}

/// Lista de bloqueados do servidor (XEP-0191), para a tela.
async fn send_blocked(client: &Client, emit: &impl Fn(Event) -> bool) {
    match client.block_list.load_block_list().await {
        Ok(list) => {
            crate::log(&format!("bloqueados: {}", list.len()));
            emit(Event::Blocked(list.into_iter().map(|u| u.id.to_string().to_lowercase()).collect()));
        }
        Err(e) => crate::log(&format!("bloqueados: {e:?}")),
    }
}

async fn send_requests(client: &Client, emit: &impl Fn(Event) -> bool) {
    match client.contact_list.load_presence_sub_requests().await {
        Ok(list) => {
            crate::log(&format!("pedidos de presenca pendentes: {}", list.len()));
            for r in list {
                emit(Event::SubscriptionRequest { from: r.user_id.to_string() });
            }
        }
        Err(e) => {
            emit(Event::Notice(format!("pedidos de presenca: {e:?}")));
        }
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;

    fn session() -> (ProseSession, UnboundedReceiver<Command>) {
        let (_, events) = mpsc::channel();
        let (commands, rx) = unbounded_channel();
        let stop = connector::Leaving::default();
        let link = connector::LinkState::new();
        (ProseSession { events, commands, thread: None, stop, queued: std::cell::Cell::new(false), link }, rx)
    }

    #[tokio::test]
    async fn fila_do_fim() {
        // Nada a enviar ("digitando" não conta): a carga para.
        let (s, _rx) = session();
        s.queue(Command::Composing { peer: "a@b".into(), on: true });
        s.ask_to_stop();
        assert!(asked_to_stop(&s.stop));
        // Mensagem na fila: ela vai antes do Quit, e a conexão não fecha antes.
        let (s, mut rx) = session();
        s.queue(Command::Send { to: "a@b".into(), body: "oi".into(), encrypt_new: false });
        s.ask_to_stop();
        assert!(!asked_to_stop(&s.stop));
        assert!(matches!(rx.recv().await, Some(Command::Send { .. })));
        assert!(matches!(rx.recv().await, Some(Command::Quit)));
    }
}

#[cfg(test)]
mod own_send_tests {
    use super::*;

    fn line(mine: bool, encrypted: bool) -> Line {
        Line {
            mine,
            body: "oi".into(),
            stamp: 0,
            author: None,
            encrypted,
            id: "1".into(),
            reactions: Vec::new(),
            reply: None,
            sticker: false,
            delivered: false,
            read: false,
            edited: false,
            pending: false,
        }
    }

    #[test]
    fn envio_daqui_nao_desliga_o_cadeado() {
        let now = std::time::Instant::now();
        assert!(own_send(&line(true, false), Some(&now)));
        // Sem envio daqui: é de outro aparelho nosso, sem cifra (o cadeado segue).
        assert!(!own_send(&line(true, false), None));
        // Do contato, ou já marcada como cifrada: nada muda.
        assert!(!own_send(&line(false, false), Some(&now)));
        assert!(!own_send(&line(true, true), Some(&now)));
        let old = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        assert!(old == now || !own_send(&line(true, false), Some(&old)));
    }
}

