// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! O tokio funciona dentro do sandbox (AppContainer) do UWP no Lumia?
//!
//! O Prose roda inteiro sobre o tokio. No Windows o tokio (via mio) espera os
//! sockets pelo dispositivo `\Device\Afd`, um caminho interno que o sandbox pode
//! bloquear. Este app testa cada peça em separado e mostra o resultado:
//!
//! 1. criar o runtime (é aqui que o mio abre o AFD);
//! 2. um timer;
//! 3. DNS (`lookup_host`, que usa a thread de bloqueio do tokio);
//! 4. TCP até o Prosody de casa: manda o cabeçalho XMPP e lê a resposta;
//! 5. o mesmo TCP até um servidor público;
//! 6. o runtime com várias threads (o que o Prose usa no desktop).
//!
//! O resultado também vai para `tokio-check.log` (pasta temporária do app).

#![windows_subsystem = "windows"]

use std::fs::OpenOptions;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumia_app::winrt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::{Builder, Runtime};

const HOME: (&str, &str) = ("10.0.0.21:5222", "lumia.test");
const PUBLIC: (&str, &str) = ("xmpp.social.br:5222", "xmpp.social.br");
const TIMEOUT: Duration = Duration::from_secs(10);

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

    // Os testes vão para outra thread; esta mantém a janela respondendo.
    let worker = std::thread::spawn(run_all);
    while !worker.is_finished() {
        window.pump()?;
        std::thread::sleep(Duration::from_millis(30));
    }
    let text = worker
        .join()
        .unwrap_or_else(|_| "a thread dos testes terminou com erro (veja o log)".into());
    log(&text);
    if let Err(e) = window.show_message_when_possible("tokio no Lumia", &text, Duration::from_secs(60)) {
        log(&format!("não consegui mostrar a mensagem: {e}"));
    }
    window.run_event_loop()
}

/// Roda todos os testes e devolve o relatório, uma linha por teste.
fn run_all() -> String {
    let mut lines = Vec::new();
    let mut step = |name: &str, r: Result<String, String>| {
        let line = match r {
            Ok(s) => format!("OK  {name}: {s}"),
            Err(e) => format!("ERRO {name}: {e}"),
        };
        log(&line);
        lines.push(line);
    };

    let rt = timed(|| {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|rt| (rt, "current_thread".to_string()))
            .map_err(|e| describe(&e))
    });
    let rt: Option<Runtime> = match rt {
        Ok(((rt, s), ms)) => {
            step("1 runtime", Ok(format!("{s} ({ms} ms)")));
            Some(rt)
        }
        Err(e) => {
            step("1 runtime", Err(e));
            None
        }
    };

    if let Some(rt) = &rt {
        step("2 timer", rt.block_on(async {
            let t = Instant::now();
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok(format!("100 ms dormidos em {} ms", t.elapsed().as_millis()))
        }));
        step("3 DNS", rt.block_on(async {
            let t = Instant::now();
            match tokio::time::timeout(TIMEOUT, tokio::net::lookup_host(PUBLIC.0)).await {
                Ok(Ok(addrs)) => {
                    let v: Vec<String> = addrs.map(|a| a.ip().to_string()).collect();
                    Ok(format!("{} -> {} ({} ms)", PUBLIC.0, v.join(", "), t.elapsed().as_millis()))
                }
                Ok(Err(e)) => Err(describe(&e)),
                Err(_) => Err("tempo esgotado".into()),
            }
        }));
        step("4 TCP casa", rt.block_on(xmpp_hello(HOME)));
        step("5 TCP publico", rt.block_on(xmpp_hello(PUBLIC)));
    }

    match Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(mt) => step("6 multi_thread", mt.block_on(xmpp_hello(HOME))),
        Err(e) => step("6 multi_thread", Err(describe(&e))),
    }

    let ok = lines.iter().filter(|l| l.starts_with("OK")).count();
    format!("{ok} de {} testes ok\n\n{}", lines.len(), lines.join("\n"))
}

/// Conecta, manda o cabeçalho do stream XMPP e espera o servidor responder.
async fn xmpp_hello((addr, domain): (&str, &str)) -> Result<String, String> {
    let t = Instant::now();
    let work = async {
        let mut s = TcpStream::connect(addr).await.map_err(|e| format!("connect: {}", describe(&e)))?;
        let connect_ms = t.elapsed().as_millis();
        let header = format!(
            "<?xml version='1.0'?><stream:stream to='{domain}' version='1.0' \
             xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>"
        );
        s.write_all(header.as_bytes()).await.map_err(|e| format!("write: {}", describe(&e)))?;
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        while !String::from_utf8_lossy(&got).contains("</stream:features>") {
            let n = s.read(&mut buf).await.map_err(|e| format!("read: {}", describe(&e)))?;
            if n == 0 {
                return Err(format!("o servidor fechou após {} bytes", got.len()));
            }
            got.extend_from_slice(&buf[..n]);
        }
        let starttls = String::from_utf8_lossy(&got).contains("starttls");
        Ok(format!(
            "conectou em {connect_ms} ms, {} bytes de resposta em {} ms{}",
            got.len(),
            t.elapsed().as_millis(),
            if starttls { ", oferece STARTTLS" } else { "" }
        ))
    };
    match tokio::time::timeout(TIMEOUT, work).await {
        Ok(r) => r,
        Err(_) => Err(format!("tempo esgotado ({} s)", TIMEOUT.as_secs())),
    }
}

fn timed<T, E>(f: impl FnOnce() -> Result<T, E>) -> Result<(T, u128), E> {
    let t = Instant::now();
    f().map(|v| (v, t.elapsed().as_millis()))
}

/// Erro com o código do Windows, que é o que importa para diagnosticar o sandbox.
fn describe(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => format!("{e} (código {code})"),
        None => format!("{e} ({:?})", e.kind()),
    }
}

fn log(text: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let path = std::env::temp_dir().join("tokio-check.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}
