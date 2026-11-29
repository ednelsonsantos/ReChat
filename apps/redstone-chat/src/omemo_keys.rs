// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! OMEMO: o que já abriu uma vez continua abrindo.
//!
//! O Conversations, o Gajim e o Monal não decifram de novo uma mensagem que já
//! têm. O Prose decifra o histórico inteiro a cada abertura; como a chave de
//! cada mensagem só serve uma vez, a tentativa falha ("old counter") e ele usa
//! a cópia do texto no banco. Se essa cópia não puder ser lida, ele grava o
//! texto reserva por cima e a mensagem se perde (pacote 1413).
//!
//! Este serviço fica entre o Prose e a libsignal e guarda a chave de cada
//! mensagem que abriu (16 bytes da chave e 16 do código de autenticação), logo
//! depois que ela abre. Da próxima vez a chave vem daqui e a mensagem abre
//! sempre, mesmo que o app tenha sido fechado antes de o texto ser gravado. O
//! arquivo fica na pasta privada da conta, junto do banco, que já guarda o
//! texto das mensagens.
//!
//! Só vale para a MESMA mensagem: mesmo remetente, mesmo aparelho e mesmo id no
//! servidor. Uma cópia reenviada com outro id segue para a libsignal, que a
//! recusa como repetida, como antes.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use async_trait::async_trait;
use base64::Engine;
use minidom::Element;
use prose_core_client::dtos::{
    AccountId, DecryptionContext, DeviceId, EncryptionKey, LocalEncryptionBundle, PreKey, PreKeyBundle, PreKeyId, UserId,
};
use prose_core_client::EncryptionService;
use sha2::{Digest, Sha256};

const AXOLOTL: &str = "eu.siacs.conversations.axolotl";
/// Quantas chaves guardar (cerca de 250 bytes cada no arquivo).
const KEEP: usize = 8000;
/// Uma chave com o código de autenticação: sempre 32 bytes.
const KEY_LEN: usize = 32;

#[derive(Clone)]
struct Saved {
    /// De quem e de qual aparelho.
    sender: String,
    /// Ids da mensagem (do servidor e do remetente) quando ela abriu.
    ids: Vec<String>,
    key: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    saved: HashMap<String, Saved>,
    order: Vec<String>,
    /// Ids da mensagem que o conector viu por último com cada chave cifrada.
    seen: HashMap<String, Vec<String>>,
    /// Chaves guardadas que podem ser usadas: a mensagem é a mesma.
    allowed: HashSet<String>,
}

pub struct Keys {
    path: PathBuf,
    inner: Mutex<Inner>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn sender_tag(sender: &UserId, device: &DeviceId) -> String {
    digest(format!("{sender}/{}", device.as_ref()).as_bytes())[..16].to_string()
}

/// Os ids não vão em claro para o arquivo, só o resumo deles.
fn id_tag(id: &str) -> String {
    digest(id.as_bytes())[..16].to_string()
}

fn parse(line: &str) -> Option<(String, Saved)> {
    let mut parts = line.split(' ');
    let hash = parts.next().filter(|h| h.len() == 64)?.to_string();
    let sender = parts.next()?.to_string();
    let ids = parts.next()?.split(',').filter(|i| !i.is_empty()).map(str::to_string).collect();
    let key = unhex(parts.next()?).filter(|k| k.len() == KEY_LEN)?;
    Some((hash, Saved { sender, ids, key }))
}

fn format_line(hash: &str, s: &Saved) -> String {
    format!("{hash} {} {} {}\n", s.sender, s.ids.join(","), hex(&s.key))
}

impl Keys {
    pub fn open(path: PathBuf) -> Arc<Self> {
        let mut inner = Inner::default();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        for (hash, saved) in text.lines().filter_map(parse) {
            if inner.saved.insert(hash.clone(), saved).is_none() {
                inner.order.push(hash);
            }
        }
        if inner.order.len() > KEEP {
            for hash in inner.order.drain(..inner.order.len() - KEEP) {
                inner.saved.remove(&hash);
            }
            // Arquivo novo ao lado e troca: uma queda no meio não perde o antigo.
            let kept: String = inner.order.iter().filter_map(|h| inner.saved.get(h).map(|s| format_line(h, s))).collect();
            let new = path.with_extension("novo");
            if let Err(e) = std::fs::write(&new, kept).and_then(|()| std::fs::rename(&new, &path)) {
                crate::log(&format!("OMEMO: não reduzi o arquivo de chaves: {e}"));
            }
        }
        crate::log(&format!("OMEMO: {} mensagem(ns) com a chave guardada", inner.order.len()));
        Arc::new(Self { path, inner: Mutex::new(inner) })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Chamado pelo conector com cada stanza, antes do Prose.
    pub fn note(&self, stanza: &mut Element) {
        self.walk(stanza, &mut Vec::new());
    }

    fn walk(&self, elem: &mut Element, ids: &mut Vec<String>) {
        let before = ids.len();
        // Id do arquivo do servidor (MAM), o que o servidor deu e o do remetente.
        if elem.is("result", "urn:xmpp:mam:2") || elem.name() == "message" {
            ids.extend(elem.attr("id").map(id_tag));
        }
        if elem.name() == "message" {
            let given: Vec<String> =
                elem.children().filter(|c| c.is("stanza-id", "urn:xmpp:sid:0")).filter_map(|c| c.attr("id").map(id_tag)).collect();
            ids.extend(given);
        }
        if elem.is("key", AXOLOTL) {
            self.note_key(elem, ids);
        }
        for child in elem.children_mut() {
            self.walk(child, ids);
        }
        ids.truncate(before);
    }

    fn note_key(&self, elem: &mut Element, ids: &[String]) {
        let text: String = elem.text().chars().filter(|c| !c.is_whitespace()).collect();
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(text) else { return };
        let hash = digest(&bytes);
        let mut inner = self.lock();
        // Com id do servidor nos dois lados, basta um em comum.
        let same = inner.saved.get(&hash).map(|s| s.ids.iter().any(|i| ids.contains(i)));
        match same {
            Some(true) => {
                inner.allowed.insert(hash);
                // Já aberta: não é sessão nova. Sem isto o Prose mandaria a
                // resposta de "sessão completa" a cada histórico relido.
                if elem.attr("prekey").is_some() {
                    elem.set_attr("prekey", "false");
                }
            }
            Some(false) => {
                inner.allowed.remove(&hash);
            }
            None => {
                // Também passam por aqui as chaves dos outros aparelhos: o teto
                // evita que a lista cresça sem fim.
                if inner.seen.len() > 20_000 {
                    inner.seen.clear();
                }
                inner.seen.insert(hash, ids.to_vec());
            }
        }
    }

    fn get(&self, sender: &UserId, device: &DeviceId, message: &[u8]) -> Option<Box<[u8]>> {
        let hash = digest(message);
        let inner = self.lock();
        let saved = inner.saved.get(&hash)?;
        (inner.allowed.contains(&hash) && saved.sender == sender_tag(sender, device)).then(|| saved.key.clone().into_boxed_slice())
    }

    fn put(&self, sender: &UserId, device: &DeviceId, message: &[u8], key: &[u8]) {
        let hash = digest(message);
        let mut inner = self.lock();
        let Some(ids) = inner.seen.remove(&hash).filter(|i| !i.is_empty()) else { return };
        if key.len() != KEY_LEN {
            return;
        }
        let saved = Saved { sender: sender_tag(sender, device), ids, key: key.to_vec() };
        let line = format_line(&hash, &saved);
        let written = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).and_then(|mut f| f.write_all(line.as_bytes()));
        if let Err(e) = written {
            crate::log(&format!("OMEMO: não guardei a chave de uma mensagem: {e}"));
        }
        // Na mesma sessão o histórico pode trazer a mensagem que acabou de
        // chegar ao vivo; o conector confere o id antes de liberar.
        inner.saved.insert(hash.clone(), saved);
        inner.order.push(hash);
    }
}

/// O serviço de criptografia que o Prose recebe.
pub struct Keeper {
    inner: Arc<dyn EncryptionService>,
    keys: Arc<Keys>,
}

impl Keeper {
    pub fn new(inner: Arc<dyn EncryptionService>, keys: Arc<Keys>) -> Self {
        Self { inner, keys }
    }
}

#[async_trait]
impl EncryptionService for Keeper {
    async fn generate_local_encryption_bundle(&self, account: &AccountId, device_id: DeviceId) -> anyhow::Result<LocalEncryptionBundle> {
        self.inner.generate_local_encryption_bundle(account, device_id).await
    }

    async fn generate_pre_keys_with_ids(&self, account: &AccountId, ids: Vec<PreKeyId>) -> anyhow::Result<Vec<PreKey>> {
        self.inner.generate_pre_keys_with_ids(account, ids).await
    }

    async fn process_pre_key_bundle(&self, account: &AccountId, user_id: &UserId, bundle: PreKeyBundle) -> anyhow::Result<()> {
        self.inner.process_pre_key_bundle(account, user_id, bundle).await
    }

    async fn encrypt_key(
        &self,
        account: &AccountId,
        recipient_id: &UserId,
        device_id: &DeviceId,
        message: &[u8],
        now: &SystemTime,
    ) -> anyhow::Result<EncryptionKey> {
        self.inner.encrypt_key(account, recipient_id, device_id, message, now).await
    }

    async fn decrypt_key(
        &self,
        account: &AccountId,
        sender_id: &UserId,
        device_id: &DeviceId,
        message: &[u8],
        is_pre_key: bool,
        context: DecryptionContext,
    ) -> anyhow::Result<Box<[u8]>> {
        if let Some(key) = self.keys.get(sender_id, device_id, message) {
            return Ok(key);
        }
        let key = self.inner.decrypt_key(account, sender_id, device_id, message, is_pre_key, context).await?;
        self.keys.put(sender_id, device_id, message, &key);
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Como a libsignal: a mesma chave cifrada só abre uma vez.
    struct Once(AtomicUsize);

    #[async_trait]
    impl EncryptionService for Once {
        async fn generate_local_encryption_bundle(&self, _: &AccountId, _: DeviceId) -> anyhow::Result<LocalEncryptionBundle> {
            unreachable!()
        }
        async fn generate_pre_keys_with_ids(&self, _: &AccountId, _: Vec<PreKeyId>) -> anyhow::Result<Vec<PreKey>> {
            unreachable!()
        }
        async fn process_pre_key_bundle(&self, _: &AccountId, _: &UserId, _: PreKeyBundle) -> anyhow::Result<()> {
            unreachable!()
        }
        async fn encrypt_key(&self, _: &AccountId, _: &UserId, _: &DeviceId, _: &[u8], _: &SystemTime) -> anyhow::Result<EncryptionKey> {
            unreachable!()
        }
        async fn decrypt_key(
            &self,
            _: &AccountId,
            _: &UserId,
            _: &DeviceId,
            _: &[u8],
            _: bool,
            _: DecryptionContext,
        ) -> anyhow::Result<Box<[u8]>> {
            anyhow::ensure!(self.0.fetch_add(1, Ordering::SeqCst) == 0, "message with old counter 1 / 0");
            Ok(Box::new([7u8; KEY_LEN]))
        }
    }

    /// `key` cifrada = bytes "abc" (YWJj).
    fn live(stanza_id: &str) -> Element {
        format!("<message xmlns='jabber:client' from='a@b/c' id='m1' type='chat'><encrypted xmlns='{AXOLOTL}'><header sid='5'><key prekey='true' rid='9'>YWJj</key><iv>AA==</iv></header></encrypted><stanza-id xmlns='urn:xmpp:sid:0' by='eu@b' id='{stanza_id}'/></message>").parse().unwrap()
    }

    fn archived(result_id: &str, id: &str) -> Element {
        format!("<message xmlns='jabber:client'><result xmlns='urn:xmpp:mam:2' id='{result_id}'><forwarded xmlns='urn:xmpp:forward:0'><message xmlns='jabber:client' from='a@b/c' id='{id}' type='chat'><encrypted xmlns='{AXOLOTL}'><header sid='5'><key prekey='true' rid='9'>YWJj</key><iv>AA==</iv></header></encrypted></message></forwarded></result></message>").parse().unwrap()
    }

    fn who(jid: &str) -> UserId {
        UserId::from(jid::BareJid::new(jid).unwrap())
    }

    fn prekey(elem: &Element) -> String {
        let mut e = elem;
        loop {
            if let Some(k) = e.children().find(|c| c.name() == "key") {
                return k.attr("prekey").unwrap_or_default().to_string();
            }
            e = e.children().find(|c| ["result", "forwarded", "message", "encrypted", "header"].contains(&c.name())).unwrap();
        }
    }

    async fn open(k: &Keeper, from: &str, device: u32) -> bool {
        let me = AccountId::from(jid::BareJid::new("eu@b").unwrap());
        k.decrypt_key(&me, &who(from), &DeviceId::from(device), b"abc", true, DecryptionContext::default()).await.is_ok()
    }

    #[tokio::test]
    async fn o_que_abriu_continua_abrindo() {
        let path = std::env::temp_dir().join(format!("redstone-chaves-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let once: Arc<dyn EncryptionService> = Arc::new(Once(AtomicUsize::new(0)));

        // Chega ao vivo e abre; o prekey da primeira vez fica como veio.
        let keys = Keys::open(path.clone());
        let keeper = Keeper::new(once.clone(), keys.clone());
        let mut first = live("s1");
        keys.note(&mut first);
        assert_eq!(prekey(&first), "true");
        assert!(open(&keeper, "a@b", 5).await);

        // App aberto de novo, a mesma mensagem no histórico: abre, sem prekey.
        let keys = Keys::open(path.clone());
        let keeper = Keeper::new(once.clone(), keys.clone());
        assert!(!open(&keeper, "a@b", 5).await, "sem o conector ver a mensagem, não libera");
        let mut again = archived("s1", "outro");
        keys.note(&mut again);
        assert_eq!(prekey(&again), "false");
        assert!(open(&keeper, "a@b", 5).await);

        // Outro remetente ou outro aparelho com a mesma chave: recusado.
        assert!(!open(&keeper, "x@b", 5).await);
        assert!(!open(&keeper, "a@b", 6).await);

        // Cópia reenviada com outros ids: volta a ser recusada, como repetida.
        let mut replay = archived("s2", "m2");
        keys.note(&mut replay);
        assert_eq!(prekey(&replay), "true");
        assert!(!open(&keeper, "a@b", 5).await);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn linha_estragada_nao_derruba_o_resto() {
        let good = format!("{} aaaa bbbb,cccc {}", digest(b"x"), hex(&[1; KEY_LEN]));
        assert!(parse(&good).is_some());
        for bad in ["", "abc", &good[..80], &good[..good.len() - 1], &format!("{} é", digest(b"x"))] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
