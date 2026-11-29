// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! O Prose roda no Lumia?
//!
//! Faz o que um app de verdade faria com o `prose-core-client`:
//! 1. abre o banco SQLite do Prose (na pasta temporária do app);
//! 2. monta o cliente com criptografia (libsignal/OMEMO) e cache de avatares;
//! 3. faz login (STARTTLS com rustls-rustcrypto e as CAs públicas);
//! 4. carrega a lista de contatos;
//! 5. fica 20 s online contando os eventos que o Prose entrega.
//!
//! Só servidores com certificado público (ex.: xmpp.social.br). A conta vem do
//! cofre do Windows ou da caixa de login; a senha não vai para o log.

#![windows_subsystem = "windows"]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jid::BareJid;
use lumia_app::winrt;
use prose_core_client::dtos::UserId;
use prose_core_client::infra::encryption::{EncryptionKeysRepository, SessionRepository};
use prose_core_client::infra::general::OsRngProvider;
use prose_core_client::{
    open_store, Client, ClientDelegate, ClientEvent, FsAvatarRepository, PlatformDriver, SecretString,
    SignalServiceHandle,
};
use prose_xmpp::connector;

const VAULT_RESOURCE: &str = "xmpp-prose-login";
const ONLINE_FOR: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(40);

static EVENTS: AtomicUsize = AtomicUsize::new(0);

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC: {info}"))));
    log("app iniciado");
    let result = winrt::init_apartment()
        .and_then(|()| winrt::core_application_run(winrt::view_source(run_view)));
    if let Err(e) = result {
        log(&format!("ERRO fatal: {e}"));
        std::process::exit(1);
    }
}

fn run_view() -> winrt::Result<()> {
    let window = winrt::CoreWindow::for_current_thread()?;
    window.activate()?;

    let vault = winrt::PasswordVault::open().map_err(|e| log(&format!("cofre: {e}"))).ok();
    let saved = vault.as_ref().and_then(|v| v.load(VAULT_RESOURCE).ok().flatten());
    let account = match saved {
        Some(a) => Some((a, true)),
        None => window
            .pick_credentials(
                "xmpp.social.br",
                "Conta XMPP com servidor público (ex.: voce@xmpp.social.br). Fica no cofre do Windows.",
                "Prose no Lumia",
            )?
            .map(|(user, pass, _domain)| ((normalize_user(&user), pass), false)),
    };

    let text = match account {
        None => "Cancelado.".to_string(),
        Some(((user, password), from_vault)) => {
            let jid = user.clone();
            let worker = std::thread::spawn(move || run_prose(&jid, password));
            while !worker.is_finished() {
                window.pump()?;
                std::thread::sleep(Duration::from_millis(30));
            }
            let (text, connected, password) = worker
                .join()
                .unwrap_or_else(|_| ("a thread do Prose terminou com erro (veja o log)".into(), false, String::new()));
            if let Some(v) = &vault {
                if connected && !from_vault {
                    let _ = v.save(VAULT_RESOURCE, &user, &password);
                } else if !connected && from_vault {
                    let _ = v.remove_all(VAULT_RESOURCE);
                }
            }
            format!("{user}\n\n{text}")
        }
    };
    log(&text);
    if let Err(e) = window.show_message_when_possible("Prose no Lumia", &text, Duration::from_secs(60)) {
        log(&format!("não consegui mostrar a mensagem: {e}"));
    }
    window.run_event_loop()
}

/// Devolve (relatório, conectou, senha para guardar no cofre).
fn run_prose(jid: &str, password: String) -> (String, bool, String) {
    let mut lines = Vec::new();
    let mut connected = false;
    let mut step = |name: &str, r: Result<String, String>| {
        let ok = r.is_ok();
        let line = match r {
            Ok(s) => format!("OK  {name}: {s}"),
            Err(e) => format!("ERRO {name}: {e}"),
        };
        log(&line);
        lines.push(line);
        ok
    };

    let provider = rustls::crypto::CryptoProvider::install_default(rustls_rustcrypto::provider());
    step("1 TLS", provider.map(|()| "rustls-rustcrypto registrado".into()).map_err(|_| "já havia um provedor".into()));

    let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            step("2 tokio", Err(e.to_string()));
            return (lines.join("\n"), false, password);
        }
    };

    let secret = SecretString::from(password.clone());
    rt.block_on(async {
        let dir = std::env::temp_dir().join("prose");
        let t = Instant::now();
        let store = match open_store_at(&dir).await {
            Ok(s) => s,
            Err(e) => {
                step("2 banco SQLite", Err(e));
                return;
            }
        };
        step("2 banco SQLite", Ok(format!("aberto em {} ms", t.elapsed().as_millis())));

        let avatars = match FsAvatarRepository::new(&dir.join("Avatar")) {
            Ok(a) => a,
            Err(e) => {
                step("3 cliente", Err(format!("avatares: {e:?}")));
                return;
            }
        };
        let client = Client::builder()
            .set_connector_provider(connector::xmpp_rs::Connector::provider())
            .set_encryption_service(Arc::new(SignalServiceHandle::new(
                Arc::new(EncryptionKeysRepository::new(store.clone())),
                Arc::new(SessionRepository::new(store.clone())),
                Arc::new(OsRngProvider),
            )))
            .set_store(store)
            .set_avatar_repository(avatars)
            .set_delegate(Some(Box::new(Logger)))
            .build();
        step("3 cliente", Ok("montado (com OMEMO)".into()));

        let bare = match BareJid::new(jid) {
            Ok(b) => b,
            Err(e) => {
                step("4 login", Err(format!("endereço inválido: {e}")));
                return;
            }
        };
        let t = Instant::now();
        match tokio::time::timeout(CONNECT_TIMEOUT, client.connect(&UserId::from(bare), secret)).await {
            Ok(Ok(())) => {
                connected = true;
                step("4 login", Ok(format!("conectado em {} ms", t.elapsed().as_millis())));
            }
            Ok(Err(e)) => {
                step("4 login", Err(format!("{e:?}")));
                return;
            }
            Err(_) => {
                step("4 login", Err(format!("tempo esgotado ({} s)", CONNECT_TIMEOUT.as_secs())));
                return;
            }
        }

        let t = Instant::now();
        let contacts = client.contact_list.load_contacts().await;
        step("5 contatos", contacts.map_err(|e| format!("{e:?}")).map(|list| {
            let names: Vec<String> = list
                .iter()
                .take(5)
                .map(|c| format!("{} ({:?})", c.id, c.availability))
                .collect();
            format!("{} em {} ms\n    {}", list.len(), t.elapsed().as_millis(), names.join("\n    "))
        }));

        tokio::time::sleep(ONLINE_FOR).await;
        step("6 online", Ok(format!(
            "{} s, {} eventos do Prose",
            ONLINE_FOR.as_secs(),
            EVENTS.load(Ordering::Relaxed)
        )));
        client.disconnect().await;
    });

    (lines.join("\n"), connected, password)
}

async fn open_store_at(dir: &PathBuf) -> Result<prose_core_client::Store<PlatformDriver>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("pasta {dir:?}: {e}"))?;
    open_store(PlatformDriver::new(&dir.join("db.sqlite3")))
        .await
        .map_err(|e| format!("{e:?}"))
}

/// Registra no log tudo o que o Prose avisa (sem conteúdo de mensagens).
struct Logger;

impl ClientDelegate for Logger {
    fn handle_event(&self, _client: Client, event: ClientEvent) {
        let n = EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
        let kind = format!("{event:?}");
        log(&format!("evento {n}: {}", kind.split(['(', '{', ' ']).next().unwrap_or("?")));
    }
}

/// Usuário como o XMPP espera: sem espaços e sem "dominio\" da caixa do Windows.
fn normalize_user(raw: &str) -> String {
    let t = raw.trim();
    t.rsplit('\\').next().unwrap_or(t).trim().to_string()
}

fn log(text: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let path = std::env::temp_dir().join("prose-login.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}
