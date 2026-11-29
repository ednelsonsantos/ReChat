// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Chaves das APIs de GIF (GIPHY e KLIPY), embutidas no app na compilação.
//!
//! Vêm de `apis-key.txt` na raiz do projeto (fora do git, no .gitignore) ou
//! das variáveis de ambiente GIPHY_API_KEY e KLIPY_API_KEY. Uma linha por
//! chave, com o nome do provedor na mesma linha. Sem arquivo, o provedor não
//! aparece no app. As chaves nunca são impressas.
//!
//! REDSTONE_PUBLICO=1 (package-uwp.ps1 -Publico) ignora as duas fontes: o
//! pacote publicado não pode levar chave, porque dá para extrair do binário.

/// Resumo do CHANGELOG para ler dentro do app (o Edge do Windows 10 Mobile não
/// abre o GitHub): só o título de cada item, por data.
fn summary(changelog: &str) -> String {
    let mut out = String::new();
    // Nada antes da seção "Em teste" (legenda e prints) entra.
    let mut started = false;
    for line in changelog.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            started = started || title.trim() == "Em teste";
            if started {
                out.push_str(&format!("\n{}\n", title.trim()));
            }
            continue;
        }
        let Some(item) = line.strip_prefix("- ").filter(|_| started) else { continue };
        // O que já saiu do app e as notas internas não entram.
        if item.contains("(retirado em") || item.contains("CLAUDE.md") {
            continue;
        }
        let (mark, text) = ["✅", "🧪", "⚠️"]
            .iter()
            .find_map(|m| item.strip_prefix(m).map(|t| (*m, t.trim_start())))
            .unwrap_or(("•", item));
        // O 🧪 é do Unicode 11: o Lumia desenha dois quadrados.
        let mark = if mark == "🧪" { "🔸" } else { mark };
        let title = match text.strip_prefix("**").and_then(|t| t.split_once("**")) {
            Some((bold, _)) => bold.to_string(),
            None => text.split(" (`").next().unwrap_or(text).chars().take(140).collect(),
        };
        // [texto](endereço) vira texto; crases e asteriscos saem.
        let mut plain = String::new();
        let mut rest = title.as_str();
        while let Some((before, tail)) = rest.split_once("](") {
            plain.push_str(&before.replacen('[', "", 1));
            rest = tail.split_once(')').map_or("", |(_, after)| after);
        }
        plain.push_str(rest);
        let plain = plain.replace(['`', '*'], "");
        out.push_str(&format!("{mark} {}\n", plain.trim().trim_end_matches(':')));
    }
    out.trim().to_string()
}

fn main() {
    let changelog = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md");
    println!("cargo:rerun-if-changed={}", changelog.display());
    let text = summary(&std::fs::read_to_string(&changelog).unwrap_or_default());
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap_or_default()).join("changelog.txt");
    std::fs::write(&out, text).expect("changelog.txt");
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apis-key.txt");
    println!("cargo:rerun-if-changed={}", file.display());
    println!("cargo:rerun-if-env-changed=GIPHY_API_KEY");
    println!("cargo:rerun-if-env-changed=KLIPY_API_KEY");
    println!("cargo:rerun-if-env-changed=REDSTONE_PUBLICO");
    // O tipo do pacote aparece no log e em Configurações > Sobre.
    let public = std::env::var("REDSTONE_PUBLICO").is_ok_and(|v| v == "1");
    println!("cargo:rustc-env=REDSTONE_PACOTE={}", if public { "publico" } else { "interno" });
    if public {
        println!("cargo:rustc-env=GIPHY_API_KEY=");
        println!("cargo:rustc-env=KLIPY_API_KEY=");
        return;
    }
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    for (name, var) in [("giphy", "GIPHY_API_KEY"), ("klipy", "KLIPY_API_KEY")] {
        let key = std::env::var(var).ok().filter(|k| !k.trim().is_empty()).or_else(|| {
            text.lines()
                .find(|l| l.to_lowercase().contains(name))
                .and_then(|l| l.split_whitespace().next())
                .filter(|k| k.len() >= 16 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map(str::to_string)
        });
        println!("cargo:rustc-env={var}={}", key.unwrap_or_default());
    }
}
