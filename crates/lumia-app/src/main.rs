// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! App UWP mínimo para rodar o xmpp-probe no Lumia.
//!
//! Ao abrir:
//! 1. ativa a janela;
//! 2. pega usuário e senha: do cofre de senhas do Windows (PasswordVault); se não
//!    houver, abre a caixa de login do Windows (CredentialPicker) e guarda no
//!    cofre; se a caixa não existir no aparelho, lê `conta.txt` da pasta
//!    LocalState do app (enviado pelo Portal de Dispositivos);
//! 3. numa thread separada (a interface continua respondendo): faz o login
//!    completo com TLS (STARTTLS, SCRAM, bind, ping), manda uma mensagem para o
//!    teste2 e fica online por `LISTEN` recebendo mensagens e presenças;
//! 4. mostra o resultado numa caixa de mensagem e grava em `xmpp-probe.log`
//!    (pasta temporária do app, AC\Temp).
//!
//! Nenhuma senha vai para o pacote nem para o log.

#![windows_subsystem = "windows"]

use lumia_app::winrt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use xmpp_probe::{login, LoginConfig, ProbeConfig, ProbeError};

/// Servidor de teste (Prosody num servidor Linux da rede de casa).
const HOST: &str = "10.0.0.21";
const DOMAIN: &str = "lumia.test";
/// Para quem vai a mensagem de teste.
const SEND_TO: &str = "teste2@lumia.test";
const MESSAGE: &str = "Oi! Mensagem enviada do Lumia 640 XL, em Rust, com TLS.";
/// Nome do recurso no cofre de senhas.
const VAULT_RESOURCE: &str = "xmpp-lumia-probe";
/// Quanto tempo o app fica online depois do login, recebendo mensagens.
const LISTEN: Duration = Duration::from_secs(60);

/// Certificado PÚBLICO da CA de teste (nunca a chave). Cópia de
/// server/certs/lumia-test-ca.crt; trocar os dois juntos.
static CA_PEM: &[u8] = include_bytes!("../assets/lumia-test-ca.crt");

fn main() {
    std::panic::set_hook(Box::new(|info| {
        // Com panic = "abort" o app some sem aviso; ao menos o log fica.
        log(&format!("PANIC: {info}"));
    }));
    log("app iniciado");

    let result = winrt::init_apartment()
        .and_then(|()| winrt::core_application_run(winrt::view_source(run_view)));
    if let Err(e) = result {
        log(&format!("ERRO fatal: {e}"));
        std::process::exit(1);
    }
}

struct Account {
    user: String,
    password: String,
    /// De onde veio: "cofre", "digitada" ou "conta.txt".
    source: &'static str,
    /// Como a caixa de login devolveu (usuário, domínio), para diagnóstico. Sem senha.
    picker_raw: Option<(String, String)>,
}

/// Senha protegida pelo Windows (CredProtect) começa com "@@". Só o formato é
/// verificado; nada da senha aparece na tela ou no log.
fn password_format(password: &str) -> &'static str {
    if password.starts_with("@@") {
        "PROTEGIDA pelo Windows (nao e a senha digitada)"
    } else {
        "texto, como digitada"
    }
}

/// Usuário como o XMPP espera: sem espaços nas pontas (o corretor do teclado
/// costuma acrescentar um) e sem prefixo "dominio\" que a caixa do Windows
/// pode colocar.
fn normalize_user(raw: &str) -> String {
    let t = raw.trim();
    t.rsplit('\\').next().unwrap_or(t).trim().to_string()
}

/// Chamado pelo IFrameworkView::Run, na thread da interface.
fn run_view() -> winrt::Result<()> {
    let window = winrt::CoreWindow::for_current_thread()?;
    window.activate()?;

    let text = match get_account(&window) {
        Ok(account) => {
            let user = account.user.clone();
            let _ = winrt::show_message(
                "XMPP no Lumia",
                &format!(
                    "Entrando como {user} e ficando online por {} s.\n\n\
                     Mande mensagens para essa conta agora (ex.: do Converse). \
                     O resultado aparece no fim.",
                    LISTEN.as_secs()
                ),
            );
            // A rede vai para outra thread; esta continua processando os eventos
            // da janela (senão o app congela durante a escuta).
            let worker = std::thread::spawn(move || run_login(&account));
            while !worker.is_finished() {
                window.pump()?;
                std::thread::sleep(Duration::from_millis(30));
            }
            let (text, auth_failed) = worker
                .join()
                .unwrap_or_else(|_| ("FALHOU: a thread de rede terminou com erro".into(), false));
            if auth_failed {
                // Senha errada: apaga do cofre para pedir de novo na próxima abertura.
                match winrt::PasswordVault::open().and_then(|v| v.remove_all(VAULT_RESOURCE)) {
                    Ok(()) => format!("{text}\n\nA conta foi apagada do cofre. Abra o app de novo para digitar."),
                    Err(err) => {
                        log(&format!("não consegui limpar o cofre: {err}"));
                        text
                    }
                }
            } else {
                text
            }
        }
        Err(msg) => msg,
    };
    log(&text);
    // Se a caixa "entrando..." ainda estiver aberta, espera ela ser fechada.
    if let Err(e) = window.show_message_when_possible("XMPP no Lumia", &text, Duration::from_secs(300)) {
        log(&format!("não consegui mostrar a mensagem: {e}"));
    }
    window.run_event_loop()
}

fn get_account(window: &winrt::CoreWindow) -> Result<Account, String> {
    let vault = winrt::PasswordVault::open()
        .map_err(|e| log(&format!("cofre indisponível: {e}")))
        .ok();

    if let Some(v) = &vault {
        match v.load(VAULT_RESOURCE) {
            Ok(Some((user, password))) => {
                log(&format!("conta {user} lida do cofre"));
                return Ok(Account { user, password, source: "cofre", picker_raw: None });
            }
            Ok(None) => {}
            Err(e) => log(&format!("erro lendo o cofre: {e}")),
        }
    }

    match window.pick_credentials(
        DOMAIN,
        "Conta XMPP para o teste (ex.: teste1@lumia.test). A senha fica guardada no cofre do Windows.",
        "XMPP Lumia Probe",
    ) {
        Ok(Some((raw_user, password, raw_domain))) if !normalize_user(&raw_user).is_empty() && !password.is_empty() => {
            let user = normalize_user(&raw_user);
            log(&format!("caixa de login devolveu usuario={raw_user:?} dominio={raw_domain:?}"));
            if let Some(v) = &vault {
                match v.save(VAULT_RESOURCE, &user, &password) {
                    Ok(()) => log(&format!("conta {user} guardada no cofre")),
                    Err(e) => log(&format!("não consegui guardar no cofre: {e}")),
                }
            }
            Ok(Account { user, password, source: "digitada", picker_raw: Some((raw_user, raw_domain)) })
        }
        Ok(_) => Err("Login cancelado.\n\nAbra o app de novo para digitar a conta.".into()),
        Err(e) => {
            log(&format!("caixa de login indisponível: {e}"));
            read_account_file().map_err(|why| {
                format!(
                    "Nao consegui pedir a conta.\n\nCaixa de login do Windows: {e}\n\n\
                     Alternativa: envie conta.txt (linha 1: usuario, linha 2: senha) \
                     para a pasta LocalState do app pelo Portal de Dispositivos.\n\n({why})"
                )
            })
        }
    }
}

/// `conta.txt` na pasta LocalState do app: usuário na primeira linha, senha na segunda.
fn read_account_file() -> Result<Account, String> {
    // temp_dir() no UWP é ...\Packages\<app>\AC\Temp; LocalState fica em ...\Packages\<app>\LocalState.
    let path: PathBuf = std::env::temp_dir()
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.join("LocalState").join("conta.txt"))
        .ok_or("não achei a pasta do app")?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    match (lines.next(), lines.next()) {
        (Some(user), Some(password)) => Ok(Account {
            user: user.to_string(),
            password: password.to_string(),
            source: "conta.txt",
            picker_raw: None,
        }),
        _ => Err(format!("{} precisa de 2 linhas: usuario e senha", path.display())),
    }
}

/// Roda na thread de rede. Devolve o texto do resultado e se o servidor recusou
/// a senha (quem limpa o cofre é a thread da interface).
fn run_login(account: &Account) -> (String, bool) {
    // "teste1@lumia.test" ou só "teste1".
    let (user, domain) = match account.user.split_once('@') {
        Some((u, d)) => (u.to_string(), d.to_string()),
        None => (account.user.clone(), DOMAIN.to_string()),
    };
    let mut server = ProbeConfig::new(HOST, domain);
    server.timeout = Duration::from_secs(20);
    let mut cfg = LoginConfig::new(server, user, account.password.clone());
    cfg.ca_pem = Some(CA_PEM.to_vec());
    cfg.resource = "lumia".into();
    cfg.send_message = Some((SEND_TO.into(), MESSAGE.into()));
    cfg.listen = Some(LISTEN);

    match login(&cfg) {
        Ok(report) => (format!("LOGIN OK (conta {})\n\n{report}", account.source), false),
        Err(e) => {
            let mut s = format!("FALHOU (conta {})\n\n{e}", account.source);
            s.push_str(&format!("\n\nUsuario usado: {}@{}", cfg.username, cfg.server.domain));
            if let Some((raw_user, raw_domain)) = &account.picker_raw {
                s.push_str(&format!(
                    "\nA caixa devolveu: usuario \"{raw_user}\", dominio \"{raw_domain}\""
                ));
                s.push_str(&format!(
                    "\nSenha recebida: {}",
                    password_format(&account.password)
                ));
            }
            let auth_failed =
                matches!(e, ProbeError::AuthFailed { .. }) && account.source != "conta.txt";
            (s, auth_failed)
        }
    }
}

/// Acrescenta uma linha com horário (UTC, segundos desde 1970) ao log.
fn log(text: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let path = std::env::temp_dir().join("xmpp-probe.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_user;

    #[test]
    fn detects_protected_password() {
        assert!(super::password_format("@@D\u{7}\u{8}abc").starts_with("PROTEGIDA"));
        assert!(super::password_format("123456").starts_with("texto"));
    }

    #[test]
    fn normalizes_picker_user() {
        assert_eq!(normalize_user("teste1@lumia.test "), "teste1@lumia.test");
        assert_eq!(normalize_user(" lumia.test\\teste1"), "teste1");
        assert_eq!(normalize_user("teste1"), "teste1");
        assert_eq!(normalize_user("  "), "");
    }
}
