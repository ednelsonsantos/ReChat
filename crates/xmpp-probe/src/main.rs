// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
use std::io::{self, BufRead, Write};
use std::process::ExitCode;
use std::time::Duration;

use xmpp_probe::{check_tls, login, probe, LoginConfig, Mechanism, ProbeConfig, ProbeError};

const USAGE: &str = "\
Uso:
  Sondagem: xmpp-probe <host> [--port N] [--domain DOMINIO] [--starttls] [--timeout S] [--raw]
  TLS:      xmpp-probe <host> --domain DOMINIO --check-tls [--ca ARQUIVO.pem]
            (STARTTLS + handshake + features dentro do TLS, sem login)
  Login:    xmpp-probe <host> --user USUARIO [--domain DOMINIO] [--ca ARQUIVO.pem | --no-tls]
                       [--mech scram|plain] [--resource NOME] [--send-to JID --message TEXTO]
                       [--listen SEGUNDOS] [--raw]

Exemplos:
  xmpp-probe 10.0.0.21 --domain lumia.test --starttls
  xmpp-probe 10.0.0.21 --user teste1@lumia.test --ca server/certs/lumia-test-ca.crt
  xmpp-probe 10.0.0.21 --user teste1@lumia.test --ca server/certs/lumia-test-ca.crt \\
             --send-to teste2@lumia.test --message \"oi do probe\"

Sem --domain, usa o dominio do --user (teste1@lumia.test) ou o proprio host.

--listen SEGUNDOS: depois do login fica online (manda presenca) e mostra as
mensagens e presencas que chegarem nesse tempo; responde aos pings do servidor.

TLS: o login faz STARTTLS por padrao e verifica o certificado pelo dominio XMPP.
  --ca ARQUIVO  confia so nas CAs desse PEM (servidor de teste com CA propria)
  sem --ca      confia nas raizes publicas (servidores da internet)
  --no-tls      login sem cifrar (so para depurar; o servidor precisa aceitar)

Senha do login: vem da variavel de ambiente XMPP_PASSWORD (a tarefa 7 do VS Code
preenche sem mostrar). Sem ela, o programa pergunta, e o que voce digitar APARECE
na tela (a std do Rust nao tem leitura de senha escondida). Nunca passe a senha
como argumento: ela ficaria no historico do terminal.";

/// Variável de ambiente lida para a senha.
const PASSWORD_ENV: &str = "XMPP_PASSWORD";

struct Args {
    server: ProbeConfig,
    show_raw: bool,
    login: Option<LoginArgs>,
    /// --check-tls: só STARTTLS e handshake; o valor é o --ca, se houver.
    check_tls: Option<Option<String>>,
}

struct LoginArgs {
    user: String,
    mechanism: Option<Mechanism>,
    resource: Option<String>,
    send_to: Option<String>,
    message: Option<String>,
    no_tls: bool,
    ca: Option<String>,
    listen: Option<u64>,
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&raw_args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            eprintln!("{msg}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    if let Some(ca) = args.check_tls {
        return run_check_tls(args.server, ca, args.show_raw);
    }
    match args.login {
        Some(l) => run_login(args.server, l, args.show_raw),
        None => run_probe(args.server, args.show_raw),
    }
}

fn run_check_tls(server: ProbeConfig, ca: Option<String>, show_raw: bool) -> ExitCode {
    println!(
        "STARTTLS em {}:{} (dominio XMPP: {}, sem login)...\n",
        server.host, server.port, server.domain
    );
    let mut cfg = LoginConfig::new(server, "", "");
    cfg.ca_file = ca.map(Into::into);
    match check_tls(&cfg) {
        Ok(report) => {
            print!("{report}");
            if show_raw {
                println!("\n--- resposta bruta do servidor ---\n{}", report.features.raw);
            }
            ExitCode::SUCCESS
        }
        Err(err) => report_error(&err),
    }
}

fn run_probe(cfg: ProbeConfig, show_raw: bool) -> ExitCode {
    println!(
        "Sondando {}:{} (dominio XMPP: {})...\n",
        cfg.host, cfg.port, cfg.domain
    );
    match probe(&cfg) {
        Ok(report) => {
            print!("{report}");
            if show_raw {
                println!("\n--- resposta bruta do servidor ---\n{}", report.raw);
            }
            ExitCode::SUCCESS
        }
        Err(err) => report_error(&err),
    }
}

fn run_login(mut server: ProbeConfig, l: LoginArgs, show_raw: bool) -> ExitCode {
    // "teste1@lumia.test" vira usuario "teste1"; o dominio vem dele se --domain nao foi dado.
    let (username, user_domain) = match l.user.split_once('@') {
        Some((u, d)) => (u.to_string(), Some(d.to_string())),
        None => (l.user.clone(), None),
    };
    if let Some(d) = user_domain {
        if server.domain == server.host {
            server.domain = d;
        } else if server.domain != d {
            eprintln!("O dominio do --user ({d}) e diferente do --domain ({}).", server.domain);
            return ExitCode::from(2);
        }
    }

    let password = match read_password(&username, &server.domain) {
        Ok(p) if !p.is_empty() => p,
        Ok(_) => {
            eprintln!("Senha vazia.");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("Nao consegui ler a senha: {e}");
            return ExitCode::from(2);
        }
    };

    let mut cfg = LoginConfig::new(server, username, password);
    cfg.mechanism = l.mechanism;
    if let Some(r) = l.resource {
        cfg.resource = r;
    }
    cfg.send_message = l.send_to.zip(l.message);
    if l.no_tls {
        cfg.use_tls = false;
    }
    cfg.ca_file = l.ca.map(Into::into);
    cfg.listen = l.listen.map(Duration::from_secs);
    if let Some(s) = l.listen {
        println!("(vai ficar online por {s} s depois do login; mande mensagens para a conta agora)");
    }

    println!(
        "Login em {}:{} como {}@{} ({})...\n",
        cfg.server.host,
        cfg.server.port,
        cfg.username,
        cfg.server.domain,
        if cfg.use_tls { "com STARTTLS" } else { "SEM TLS" }
    );
    match login(&cfg) {
        Ok(report) => {
            print!("{report}");
            if show_raw {
                println!("\n--- resposta bruta do servidor ---\n{}", report.raw);
            }
            ExitCode::SUCCESS
        }
        Err(err) => report_error(&err),
    }
}

fn read_password(user: &str, domain: &str) -> io::Result<String> {
    if let Ok(p) = std::env::var(PASSWORD_ENV) {
        return Ok(p);
    }
    print!("Senha de {user}@{domain} (vai aparecer na tela): ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn report_error(err: &ProbeError) -> ExitCode {
    eprintln!("ERRO: {err}");
    if let Some(raw) = err.raw().filter(|r| !r.is_empty()) {
        eprintln!("\n--- o que chegou antes do erro ---\n{raw}");
    }
    ExitCode::FAILURE
}

fn parse_args(args: &[String]) -> Result<Option<Args>, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(None);
    }
    let host = args[0].clone();
    if host.starts_with('-') {
        return Err("o primeiro argumento precisa ser o host".into());
    }
    let mut server = ProbeConfig::new(host.clone(), host);
    let mut show_raw = false;
    let mut user = None;
    let mut mechanism = None;
    let mut resource = None;
    let mut send_to = None;
    let mut message = None;
    let mut no_tls = false;
    let mut ca = None;
    let mut listen = None;
    let mut check_tls = false;

    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} precisa de um valor"))
        };
        match a.as_str() {
            "--port" => {
                let v = value("--port")?;
                server.port = v.parse().map_err(|_| format!("porta invalida: {v}"))?;
            }
            "--domain" => server.domain = value("--domain")?,
            "--timeout" => {
                let v = value("--timeout")?;
                let secs: u64 = v.parse().map_err(|_| format!("timeout invalido: {v}"))?;
                server.timeout = Duration::from_secs(secs.max(1));
            }
            "--starttls" => server.request_starttls = true,
            "--raw" => show_raw = true,
            "--user" => user = Some(value("--user")?),
            "--mech" => {
                mechanism = Some(match value("--mech")?.to_ascii_lowercase().as_str() {
                    "scram-sha-256" | "scram256" => Mechanism::ScramSha256,
                    "scram" | "scram-sha-1" => Mechanism::ScramSha1,
                    "plain" => Mechanism::Plain,
                    other => return Err(format!("mecanismo desconhecido: {other} (use scram ou plain)")),
                })
            }
            "--resource" => resource = Some(value("--resource")?),
            "--send-to" => send_to = Some(value("--send-to")?),
            "--message" => message = Some(value("--message")?),
            "--no-tls" => no_tls = true,
            "--check-tls" => check_tls = true,
            "--ca" => ca = Some(value("--ca")?),
            "--listen" => {
                let v = value("--listen")?;
                let secs: u64 = v.parse().map_err(|_| format!("--listen invalido: {v}"))?;
                listen = Some(secs.clamp(1, 3600));
            }
            "--password" => {
                return Err(format!(
                    "--password nao existe de proposito: use a variavel {PASSWORD_ENV} ou digite quando o programa pedir"
                ))
            }
            other => return Err(format!("argumento desconhecido: {other}")),
        }
    }

    if send_to.is_some() != message.is_some() {
        return Err("--send-to e --message precisam ser usados juntos".into());
    }
    if no_tls && ca.is_some() {
        return Err("--ca e --no-tls nao combinam".into());
    }
    if check_tls {
        if user.is_some() || no_tls || listen.is_some() || send_to.is_some() {
            return Err("--check-tls nao faz login: use so com --domain e, se quiser, --ca".into());
        }
        return Ok(Some(Args { server, show_raw, login: None, check_tls: Some(ca) }));
    }
    let login = match user {
        Some(user) => Some(LoginArgs {
            user,
            mechanism,
            resource,
            send_to,
            message,
            no_tls,
            ca,
            listen,
        }),
        None if mechanism.is_some()
            || resource.is_some()
            || send_to.is_some()
            || no_tls
            || ca.is_some()
            || listen.is_some() =>
        {
            return Err(
                "--mech, --resource, --send-to, --ca, --no-tls e --listen so valem junto com --user".into(),
            )
        }
        None => None,
    };
    Ok(Some(Args {
        server,
        show_raw,
        login,
        check_tls: None,
    }))
}
