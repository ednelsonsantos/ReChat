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

fn main() {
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
