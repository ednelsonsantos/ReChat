// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Várias contas no aparelho. Uma fica na tela (a conexão do Prose); todas
//! têm a vigia ligada, para avisar com o app fechado.
//!
//! Cada conta ocupa uma vaga (1, 2, 3...):
//! - pasta: a vaga 1 é a pasta de sempre (`LocalState\prose`, a conta que já
//!   estava no aparelho continua onde estava); as outras, `conta-N` dentro dela;
//! - cofre do Windows: `redstone-chat` na vaga 1, `redstone-chat-N` nas outras;
//! - socket da vigia: `redstone-vigia` na vaga 1, `redstone-vigia-N` nas outras
//!   (a tarefa de fundo é uma só, registrada na pasta da vaga 1).
//!
//! `contas.txt` (na pasta da vaga 1) guarda "N<TAB>endereço" por linha e a
//! vaga na tela ("ativa=N").

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// Até quantas contas dá para ter: cada uma mantém um socket da vigia, com os
/// seus despertares e a sua rajada de salas, num aparelho de 1 GB.
pub const LIMIT: usize = 2;

/// Última vaga reconhecida. Já foram 5 contas: quem salvou mais que `LIMIT`
/// continua com elas na lista, para trocar ou sair.
const MAX: u32 = 5;

/// Ainda cabe outra conta com `count` já salvas?
pub fn has_room(count: usize) -> bool {
    count < LIMIT
}

/// Pasta permanente do app (a da vaga 1).
///
/// No UWP a pasta temporária do app é `...\Packages\<app>\AC\Temp`, que o
/// Windows pode limpar; os dados vão para `...\Packages\<app>\LocalState`, a
/// pasta permanente do app. Fora do pacote (testes no PC), fica na temporária.
pub fn root_dir() -> PathBuf {
    let temp = std::env::temp_dir();
    temp.parent()
        .and_then(|ac| ac.parent())
        .map(|package| package.join("LocalState"))
        .filter(|local| local.is_dir())
        .unwrap_or(temp)
        .join("prose")
}

pub fn slot_dir(slot: u32) -> PathBuf {
    if slot <= 1 {
        root_dir()
    } else {
        root_dir().join(format!("conta-{slot}"))
    }
}

pub fn vault_resource(slot: u32) -> String {
    if slot <= 1 {
        crate::VAULT_RESOURCE.to_string()
    } else {
        format!("{}-{slot}", crate::VAULT_RESOURCE)
    }
}

pub fn socket_id(slot: u32) -> String {
    if slot <= 1 {
        "redstone-vigia".to_string()
    } else {
        format!("redstone-vigia-{slot}")
    }
}

/// Vaga do socket da vigia (o despertar diz qual socket acordou).
pub fn slot_of_socket(id: &str) -> Option<u32> {
    if id == "redstone-vigia" {
        return Some(1);
    }
    id.strip_prefix("redstone-vigia-")?.parse().ok().filter(|n| (2..=MAX).contains(n))
}

fn file() -> PathBuf {
    root_dir().join("contas.txt")
}

/// Contas guardadas: (vaga, endereço), na ordem das vagas.
pub fn list() -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = std::fs::read_to_string(file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(n, jid)| Some((n.trim().parse().ok()?, jid.trim().to_lowercase())))
        .filter(|(n, jid): &(u32, String)| (1..=MAX).contains(n) && jid.contains('@'))
        .collect();
    out.sort();
    out.dedup_by_key(|(n, _)| *n);
    out
}

fn write(accounts: &[(u32, String)], active: u32) {
    let mut text = format!("ativa={active}\n");
    for (n, jid) in accounts {
        text.push_str(&format!("{n}\t{jid}\n"));
    }
    let result = std::fs::create_dir_all(root_dir()).and_then(|()| std::fs::write(file(), text));
    if let Err(e) = result {
        crate::log(&format!("contas.txt: {e}"));
    }
}

/// Endereço da conta na vaga, se houver.
pub fn jid_of(slot: u32) -> Option<String> {
    list().into_iter().find(|(n, _)| *n == slot).map(|(_, j)| j)
}

/// Vaga de uma conta já guardada.
pub fn slot_of(jid: &str) -> Option<u32> {
    let jid = jid.trim().to_lowercase();
    list().into_iter().find(|(_, j)| *j == jid).map(|(n, _)| n)
}

/// Guarda (ou atualiza) a conta da vaga.
pub fn save(slot: u32, jid: &str) {
    let mut all = list();
    all.retain(|(n, _)| *n != slot);
    all.push((slot, jid.trim().to_lowercase()));
    all.sort();
    write(&all, active());
}

/// Tira a conta da lista (a pasta e o cofre ficam com quem chama).
pub fn remove(slot: u32) {
    let mut all = list();
    all.retain(|(n, _)| *n != slot);
    write(&all, active());
}

/// Primeira vaga livre para uma conta nova (`None` no limite de contas).
pub fn free_slot() -> Option<u32> {
    let used: Vec<u32> = list().into_iter().map(|(n, _)| n).collect();
    has_room(used.len()).then(|| (1..=MAX).find(|n| !used.contains(n))).flatten()
}

/// 0 = ainda não lida do arquivo.
static ACTIVE: AtomicU32 = AtomicU32::new(0);

/// A vaga da conta na tela.
pub fn active() -> u32 {
    let n = ACTIVE.load(Ordering::SeqCst);
    if n != 0 {
        return n;
    }
    let saved = std::fs::read_to_string(file())
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("ativa=").and_then(|v| v.trim().parse::<u32>().ok()))
        .filter(|n| (1..=MAX).contains(n))
        .unwrap_or(1);
    ACTIVE.store(saved, Ordering::SeqCst);
    saved
}

/// Troca a conta na tela (e guarda para a próxima abertura).
pub fn set_active(slot: u32) {
    ACTIVE.store(slot, Ordering::SeqCst);
    write(&list(), slot);
}

thread_local! {
    /// Vaga de quem está rodando nesta thread, quando não é a da tela (o
    /// despertar da vigia de outra conta).
    static OVERRIDE: Cell<u32> = const { Cell::new(0) };
}

/// A vaga que vale nesta thread: a da vigia que acordou ou a da tela.
pub fn current() -> u32 {
    match OVERRIDE.with(Cell::get) {
        0 => active(),
        n => n,
    }
}

/// Roda `f` com as pastas e configurações da vaga `slot` (só nesta thread).
pub fn with_slot<R>(slot: u32, f: impl FnOnce() -> R) -> R {
    let old = OVERRIDE.with(|o| o.replace(slot));
    let r = f();
    OVERRIDE.with(|o| o.set(old));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limite_de_contas() {
        assert!(has_room(0) && has_room(1));
        assert!(!has_room(2) && !has_room(5));
        // As vagas de antes do limite de 2 continuam valendo.
        assert_eq!(slot_of_socket(&socket_id(5)), Some(5));
    }

    #[test]
    fn socket_ids() {
        assert_eq!(slot_of_socket(&socket_id(1)), Some(1));
        assert_eq!(slot_of_socket(&socket_id(3)), Some(3));
        assert_eq!(slot_of_socket("redstone-vigia-9"), None);
        assert_eq!(slot_of_socket("outro"), None);
    }
}
