// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! OMEMO: o que o app decide por conta própria (o resto é do Prose).
//!
//! O app não manda mais nada para apresentar este aparelho. O Conversations e
//! o Gajim também não mandam quando uma mensagem não veio para eles, e o Prose
//! já responde a uma sessão nova, refaz uma sessão quebrada e volta para a
//! lista de aparelhos se alguém o tirar dela.

use std::sync::Mutex;

use jid::BareJid;
use prose_core_client::Client;

/// Mensagens que não abriram e já estão no log (desde que o app abriu).
static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Primeira vez que esta mensagem aparece como não aberta?
pub fn first_time(id: &str) -> bool {
    let mut seen = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if seen.iter().any(|s| s == id) {
        return false;
    }
    // Teto para não crescer sem fim num app aberto por dias.
    if seen.len() >= 500 {
        seen.clear();
    }
    seen.push(id.to_string());
    true
}

/// Conversas cujo OMEMO já foi decidido (ligado pelo padrão ou mexido no
/// cadeado): o padrão não mexe de novo nelas. Fica em `omemo-escolhido.txt`.
static DECIDED: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn decided_path() -> std::path::PathBuf {
    crate::data_dir().join("omemo-escolhido.txt")
}

fn with_decided<R>(f: impl FnOnce(&mut Vec<String>) -> R) -> R {
    let mut guard = DECIDED.lock().unwrap_or_else(|e| e.into_inner());
    let list = guard.get_or_insert_with(|| {
        std::fs::read_to_string(decided_path())
            .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
            .unwrap_or_default()
    });
    f(list)
}

/// O OMEMO desta conversa já foi decidido?
pub fn is_decided(peer: &str) -> bool {
    let peer = peer.to_lowercase();
    with_decided(|l| l.contains(&peer))
}

/// Marca a conversa como decidida (o padrão não mexe mais nela).
pub fn decide(peer: &str) {
    let peer = peer.to_lowercase();
    with_decided(|l| {
        if !l.contains(&peer) {
            l.push(peer);
            let _ = std::fs::write(decided_path(), l.join("\n"));
        }
    });
}

/// O contato publicou aparelhos OMEMO? (sem aparelhos, ligar o OMEMO
/// impediria o envio.)
pub async fn has_devices(client: &Client, peer: &str) -> bool {
    let Ok(bare) = BareJid::new(peer) else { return false };
    let omemo = client.debug.xmpp_client().get_mod::<prose_xmpp::mods::OMEMO>();
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(8), omemo.load_device_list(&bare)).await,
        Ok(Ok(list)) if !list.devices.is_empty()
    )
}
