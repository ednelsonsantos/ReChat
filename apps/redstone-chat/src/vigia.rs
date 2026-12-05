// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A vigia do RedstoneChat: mensagens com o app fechado.
//!
//! Uma segunda conexão da conta (recurso `RedstoneChat-vigia`), feita com o
//! socket e o TLS do Windows e entregue ao socket broker
//! (`lumia_app::watcher::Service`; testes em experiments/socket-broker). O
//! Windows acorda o app quando chega algo, mesmo com ele fechado; aqui viram
//! notificação e live tile. O Prose continua sendo a conexão principal com o
//! app aberto, e o histórico (MAM) traz tudo ao abrir.
//!
//! - liga depois do login do Prose (se "Notificações e Live Tile" estiver
//!   ligada), numa thread, para não travar a tela;
//! - com o app na tela e conectado, não notifica (o Prose já mostra);
//! - "sair da conta" ou desligar as notificações desligam a vigia.

use std::sync::Mutex;

use lumia_app::background::Activation;
use lumia_app::watcher::Service;
use lumia_app::winrt::{self, Ptr};
use lumia_app::notify;

/// A vigia da conta que vale nesta thread (`accounts::current`).
fn service() -> Service {
    service_for(crate::accounts::current())
}

fn service_for(slot: u32) -> Service {
    Service {
        dir: crate::accounts::slot_dir(slot),
        shared_dir: crate::accounts::root_dir(),
        socket_id: crate::accounts::socket_id(slot),
        task_name: "redstone-vigia",
        vault_resource: crate::accounts::vault_resource(slot),
        resource: "RedstoneChat-vigia",
        // Retomada de sessão (XEP-0198) nas duas contas (validada na primeira
        // no log de 05/12, inclusive com mensagens chegando com a rede fora).
        resume: true,
    }
}

/// Vagas cuja vigia já tentou ligar nesta abertura do app.
static STARTED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Liga a vigia da conta na tela (uma vez por abertura do app), numa thread.
/// `server`: host e porta manuais da tela de login, ou `None` (SRV/domínio).
pub fn start(jid: String, password: String, server: Option<(String, u16)>) {
    start_slot(crate::accounts::current(), jid, password, server);
}

fn start_slot(slot: u32, jid: String, password: String, server: Option<(String, u16)>) {
    {
        let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
        if started.contains(&slot) {
            return;
        }
        started.push(slot);
    }
    let _ = std::thread::Builder::new().name("vigia".into()).spawn(move || {
        if let Err(e) = winrt::init_apartment() {
            return crate::log(&format!("vigia: {e}"));
        }
        let domain = jid.split('@').nth(1).unwrap_or_default().to_string();
        let (host, port) = server.or_else(|| resolve_srv(&domain)).unwrap_or((domain, 5222));
        crate::log(&format!("vigia {slot}: ligando via {host}:{port}"));
        match service_for(slot).start(&jid, &password, &host, port) {
            Ok(notes) => {
                notes.iter().for_each(|n| crate::log(&format!("vigia {slot}: {n}")));
                // Uma vez por conta: o que o servidor oferece para retomar a sessão
                // (a vigia ainda não usa; é para decidir se vale implementar).
                if let Some(note) = service_for(slot).probe_resume_once(&jid, &password, &host, port) {
                    crate::log(&format!("vigia {slot}: {note}"));
                }
            }
            Err(e) => {
                crate::log(&format!("vigia {slot}: não liguei ({e})"));
                // Tenta de novo no próximo login.
                STARTED.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| *s != slot);
            }
        }
    });
}

/// Liga a vigia das outras contas (as que não estão na tela), com a senha do
/// cofre e o servidor salvo de cada uma; as que têm as notificações ligadas.
pub fn start_others() {
    // Menos de 1 GB de memória: só a vigia da conta na tela.
    if !crate::multi_account_allowed() {
        return;
    }
    let active = crate::accounts::active();
    for (slot, jid) in crate::accounts::list().into_iter().filter(|(n, _)| *n != active) {
        let (notify, server) = crate::accounts::with_slot(slot, || (crate::load_setting("notify", true), crate::load_server()));
        if !notify {
            continue;
        }
        let vault = crate::accounts::vault_resource(slot);
        match winrt::PasswordVault::open().and_then(|v| v.load(&vault)) {
            Ok(Some((user, password))) if user.eq_ignore_ascii_case(&jid) => start_slot(slot, user, password, server),
            Ok(_) => crate::log(&format!("vigia {slot}: sem senha no cofre")),
            Err(e) => crate::log(&format!("vigia {slot}: cofre: {e}")),
        }
    }
}

/// Estado da vigia para a tela de configurações.
pub fn status() -> &'static str {
    if service().is_running() {
        "Vigia ligada: mensagens chegam com o app fechado (aparece como RedstoneChat-vigia)."
    } else if crate::load_setting("notify", true) {
        "Vigia desligada no momento; liga sozinha depois de entrar ou quando a internet voltar."
    } else {
        "Vigia desligada (notificações desligadas)."
    }
}

/// Desliga (sair da conta, notificações desligadas).
/// Pedido de presença respondido: a vigia pode avisar de novo se a pessoa pedir outra vez.
pub fn forget_request(jid: &str) {
    service().forget_request(jid);
}

/// Desliga a vigia da conta que vale nesta thread. As das outras contas
/// continuam (a tarefa de fundo só sai com a última).
pub fn stop() {
    let slot = crate::accounts::current();
    let others = crate::accounts::list()
        .into_iter()
        .any(|(n, _)| n != slot && service_for(n).is_on());
    service().stop(!others);
    STARTED.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| *s != slot);
    let _ = std::fs::remove_file(unread_file());
}

/// Servidor da conta pelo DNS (`_xmpp-client._tcp`), como o Prose faz.
/// Ex.: isacloud.im -> im.isacloud.cc:5222.
fn resolve_srv(domain: &str) -> Option<(String, u16)> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    rt.block_on(async {
        let resolver = hickory_resolver::TokioAsyncResolver::tokio_from_system_conf().ok()?;
        let lookup = resolver.srv_lookup(format!("_xmpp-client._tcp.{domain}.")).await.ok()?;
        let best = lookup.iter().min_by_key(|r| r.priority())?;
        let host = best.target().to_utf8().trim_end_matches('.').to_string();
        (!host.is_empty()).then_some((host, best.port()))
    })
}

/// O Windows acordou o app (talvez sem janela, num processo novo).
pub fn on_background(args: Ptr) {
    let activation = match Activation::from_args(args) {
        Ok(a) => a,
        Err(e) => return crate::log(&format!("segundo plano: {e}")),
    };
    let (reason, id, socket) = match activation.socket() {
        Ok(Some(s)) => s,
        Ok(None) => {
            // Internet de volta, 15 minutos ou app atualizado: nova chance à vigia.
            crate::log(&format!("segundo plano: gatilho {}", activation.task_name()));
            if activation.task_name().starts_with("redstone-vigia") {
                // A tarefa é uma só: dá a nova chance à vigia de cada conta.
                let mut slots: Vec<u32> = crate::accounts::list().into_iter().map(|(n, _)| n).collect();
                if slots.is_empty() {
                    slots.push(1); // conta de antes da lista de contas
                }
                for slot in slots {
                    crate::accounts::with_slot(slot, || {
                        if crate::load_setting("notify", true) {
                            let wake = service().retry();
                            wake.notes.iter().for_each(|n| crate::log(&format!("[{slot}] {n}")));
                            // A sessão retomada traz o que chegou com a rede fora.
                            alert(slot, wake);
                        }
                    });
                }
            }
            return;
        }
        Err(e) => return crate::log(&format!("segundo plano: {e}")),
    };
    let Some(slot) = crate::accounts::slot_of_socket(&id) else { return };
    // Tudo daqui em diante (pastas, configurações, silenciadas) é dessa conta.
    crate::accounts::with_slot(slot, || on_wake(slot, reason, socket));
    // `activation` sai daqui: o Windows é avisado que acabou.
}

fn on_wake(slot: u32, reason: lumia_app::background::Reason, socket: Option<lumia_app::background::StreamSocket>) {
    let wake = service().handle(reason, socket);
    let tag = if slot == 1 { String::new() } else { format!("[{slot}] ") };
    wake.notes.iter().for_each(|n| crate::log(&format!("{tag}{n}")));
    alert(slot, wake);
}

/// Avisa (bloco e notificação) as mensagens que a vigia trouxe.
fn alert(slot: u32, wake: lumia_app::watcher::Wake) {
    let on_screen = slot == crate::accounts::active();
    // Só quando chegou mensagem: o Lumia acorda a vigia a cada ~60 s, e
    // antecipar a reconexão em todo despertar fazia a conexão principal tentar
    // (e esgotar os 40 s do login) a cada minuto com a tela bloqueada,
    // anulando a espera crescente (visto no log de 21/11).
    if !wake.messages.is_empty() && on_screen {
        crate::note_network_window();
    }
    if wake.messages.is_empty() || !crate::load_setting("notify", true) {
        return;
    }
    // App na tela com esta conta: o Prose já mostra e avisa.
    if on_screen && crate::app_handles_alerts() {
        crate::log("vigia: app na tela e conectado, o aviso fica com o app");
        return;
    }
    let names = load_names();
    let known: Option<std::collections::HashSet<String>> =
        std::fs::read_to_string(known_file()).ok().map(|t| t.lines().map(str::to_string).collect());
    let messages: Vec<&lumia_app::watcher::Message> = wake.messages.iter().filter(|m| may_alert(&known, &names, m)).collect();
    if messages.len() < wake.messages.len() {
        crate::log(&format!("vigia: {} mensagem(ns) de desconhecido sem aviso (ficam em CONVITES)", wake.messages.len() - messages.len()));
    }
    // Um aviso por remetente neste despertar (rajada: "3 mensagens: ...").
    let mut order: Vec<String> = Vec::new();
    let mut last: std::collections::HashMap<String, (String, u32)> = std::collections::HashMap::new();
    for m in messages {
        let unread = bump_unread(&m.from);
        if !last.contains_key(&m.from) {
            order.push(m.from.clone());
        }
        let entry = last.entry(m.from.clone()).or_insert((String::new(), 0));
        entry.0 = crate::summary(&m.body);
        entry.1 += 1;
        let name = names.get(&m.from).cloned().unwrap_or_else(|| m.from.clone());
        match notify::update_tile_for(&name, &entry.0, unread, Some(&launch_arg(&m.from))) {
            Ok(()) => crate::log(&format!("vigia: bloco atualizado ({unread} não lida(s))")),
            Err(e) => crate::log(&format!("vigia: bloco não atualizou: {e}")),
        }
    }
    for from in order {
        let (text, count) = &last[&from];
        let name = names.get(&from).cloned().unwrap_or_else(|| from.clone());
        let text = if *count > 1 { format!("{count} mensagens: {text}") } else { text.clone() };
        toast(&name, &text, &from);
    }
}

/// O que o toque no aviso ou no bloco abre: a conversa e, com várias contas,
/// a conta ("N>endereço"; a vaga 1 só com o endereço, como antes).
pub fn launch_arg(peer: &str) -> String {
    match crate::accounts::current() {
        slot if slot <= 1 => peer.to_string(),
        slot => format!("{slot}>{peer}"),
    }
}

/// Aviso de mensagem com etiqueta por conversa (a central de ações guarda
/// só o mais novo de cada uma). Outro do mesmo remetente em menos de 10 s
/// atualiza em silêncio: o Windows Phone mostra um banner por vez, devagar,
/// e uma rajada virava uma fila (visto no Lumia).
pub fn toast(title: &str, body: &str, peer: &str) {
    // Conversa silenciada: o bloco conta, mas não aparece aviso.
    if crate::is_muted(peer) {
        return;
    }
    use std::hash::{Hash, Hasher};
    // Com várias contas, o toque abre a conta certa ("N>endereço") e o
    // título diz de qual conta é.
    let slot = crate::accounts::current();
    let launch = launch_arg(peer);
    let accounts = crate::accounts::list();
    let title = match accounts.iter().find(|(n, _)| *n == slot) {
        Some((_, jid)) if accounts.len() > 1 => format!("{title} → {}", jid.split('@').next().unwrap_or(jid)),
        _ => title.to_string(),
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    peer.to_lowercase().hash(&mut hasher);
    slot.hash(&mut hasher);
    let tag = format!("{:016x}", hasher.finish());
    let path = crate::data_dir().join("avisos-recentes.txt");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut recent: Vec<(String, u64)> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(SEP).and_then(|(t, s)| Some((t.to_string(), s.parse().ok()?))))
        .filter(|(_, s)| now.saturating_sub(*s) < 60)
        .collect();
    let quiet = recent.iter().any(|(t, s)| t == &tag && now.saturating_sub(*s) < 10);
    if let Err(e) = notify::show_toast_tagged(&title, body, Some(&launch), Some(&tag), quiet) {
        crate::log(&format!("toast: {e}"));
    }
    if !quiet {
        recent.retain(|(t, _)| t != &tag);
        recent.push((tag, now));
    }
    let text: String = recent.iter().map(|(t, s)| format!("{t}{SEP}{s}\n")).collect();
    let _ = std::fs::write(&path, text);
}

/// Nomes dos contatos para as notificações da vigia (o processo da vigia
/// pode ser novo, sem a lista do Prose): "endereço<TAB>nome" por linha.
const SEP: char = '\t';

fn names_file() -> std::path::PathBuf {
    crate::data_dir().join("vigia-nomes.txt")
}

pub fn save_names(contacts: &[crate::session::ContactInfo]) {
    let text: String = contacts
        .iter()
        .filter(|c| !c.name.trim().is_empty() && c.name != c.jid)
        .map(|c| format!("{}{SEP}{}\n", c.jid, c.name.replace([SEP, '\n'], " ")))
        .collect();
    let _ = std::fs::create_dir_all(crate::data_dir());
    let _ = std::fs::write(names_file(), text);
}

/// Quem pode avisar com o app fechado (contatos, conversas aceitas e quem já
/// respondemos): "endereço" por linha. Sem o arquivo, todos avisam.
fn known_file() -> std::path::PathBuf {
    crate::data_dir().join("vigia-conhecidos.txt")
}

pub fn save_known(text: &str) {
    let _ = std::fs::create_dir_all(crate::data_dir());
    let _ = std::fs::write(known_file(), text);
}

/// Pode avisar de `from`? Contatos, salas e pedidos de presença, sim;
/// mensagem de desconhecido fica para a guia CONVITES, sem aviso.
fn may_alert(known: &Option<std::collections::HashSet<String>>, names: &std::collections::HashMap<String, String>, m: &lumia_app::watcher::Message) -> bool {
    let Some(known) = known else { return true };
    known.contains(&m.from) || names.contains_key(&m.from) || lumia_app::watcher::is_subscribe_notice(&m.body)
}

fn room_names_file() -> std::path::PathBuf {
    crate::data_dir().join("vigia-salas-nomes.txt")
}

/// Salas em que a vigia entra (com o apelido e os avisos) e o nome de cada
/// sala para o aviso. A vigia acerta as salas no próximo despertar com rede.
pub fn save_rooms(rooms: &[lumia_app::watcher::WatchedRoom], names: &[(String, String)]) {
    let _ = std::fs::create_dir_all(crate::data_dir());
    let text: String = names.iter().map(|(j, n)| format!("{j}{SEP}{}\n", n.replace([SEP, '\n'], " "))).collect();
    let _ = std::fs::write(room_names_file(), text);
    if let Err(e) = service().set_rooms(rooms) {
        crate::log(&format!("vigia: salas: {e}"));
    }
}

/// O status escolhido no app ("online", "ausente", "nao perturbe"), para a
/// vigia anunciar o mesmo (ela também aparece para os contatos e nas salas).
pub fn set_status(state: &str) {
    let show = match state {
        "ausente" => "away",
        "nao perturbe" => "dnd",
        _ => "",
    };
    if let Err(e) = service().set_show(show) {
        crate::log(&format!("vigia: status: {e}"));
    }
}

/// A mensagem de status escolhida no app, para a vigia anunciar a mesma.
pub fn set_status_text(text: &str) {
    if let Err(e) = service().set_status_text(text) {
        crate::log(&format!("vigia: mensagem de status: {e}"));
    }
}

fn load_names() -> std::collections::HashMap<String, String> {
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    (read(names_file()) + &read(room_names_file()))
        .lines()
        .filter_map(|l| l.split_once(SEP).map(|(j, n)| (j.to_string(), n.to_string())))
        .collect()
}

/// Não lidas que chegaram pela vigia, por contato ("endereço<TAB>n" por
/// linha; cada despertar pode ser um processo novo). Ao voltar para a tela, o
/// app soma isso às conversas: o número some só ao abrir a conversa, não ao
/// tocar no bloco (visto no Lumia: abrir o app zerava tudo).
fn unread_file() -> std::path::PathBuf {
    crate::data_dir().join("vigia-unread.txt")
}

fn load_unread() -> std::collections::HashMap<String, u32> {
    std::fs::read_to_string(unread_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(SEP))
        .filter_map(|(j, n)| Some((j.to_string(), n.trim().parse().ok()?)))
        .collect()
}

/// Mais uma não lida de `from`; devolve o total (para o bloco).
fn bump_unread(from: &str) -> u32 {
    let mut map = load_unread();
    *map.entry(from.to_lowercase()).or_insert(0) += 1;
    let text: String = map.iter().map(|(j, n)| format!("{j}{SEP}{n}
")).collect();
    let _ = std::fs::create_dir_all(crate::data_dir());
    let _ = std::fs::write(unread_file(), text);
    // O bloco mostra o total de todas as contas.
    map.values().sum::<u32>() + others_unread()
}

/// Não lidas que a vigia contou nas outras contas (fora a que vale nesta thread).
pub fn others_unread() -> u32 {
    let here = crate::accounts::current();
    crate::accounts::list()
        .into_iter()
        .filter(|(n, _)| *n != here)
        .map(|(n, _)| crate::accounts::with_slot(n, || load_unread().values().sum::<u32>()))
        .sum()
}

/// Não lidas que a vigia contou na conta que vale nesta thread.
pub fn unread_total() -> u32 {
    load_unread().values().sum()
}

/// Entrega ao app as não lidas da vigia (e esvazia o arquivo).
pub fn take_unread() -> std::collections::HashMap<String, u32> {
    let map = load_unread();
    let _ = std::fs::remove_file(unread_file());
    map
}
