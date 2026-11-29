// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Mecanismos SASL do lado do cliente: SCRAM-SHA-256 (RFC 7677), SCRAM-SHA-1
//! (RFC 5802) e PLAIN (RFC 4616).
//!
//! Limitações conhecidas (aceitáveis no spike):
//! - Sem SASLprep: usuário e senha são usados como bytes UTF-8. Senhas ASCII
//!   funcionam; senhas com caracteres que o SASLprep normaliza podem falhar.
//! - Sem channel binding (variantes -PLUS).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::crypto::{
    base64_decode, base64_encode, hmac_sha1, hmac_sha256, pbkdf2_hmac_sha1, pbkdf2_hmac_sha256, sha1,
    sha256,
};

/// Cabeçalho GS2 sem channel binding: "n,," ("biws" em base64).
const GS2_HEADER: &str = "n,,";

/// Mecanismo escolhido para autenticar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mechanism {
    ScramSha256,
    ScramSha1,
    Plain,
}

impl Mechanism {
    pub fn name(self) -> &'static str {
        match self {
            Mechanism::ScramSha256 => "SCRAM-SHA-256",
            Mechanism::ScramSha1 => "SCRAM-SHA-1",
            Mechanism::Plain => "PLAIN",
        }
    }

    /// Ordem de preferência quando o usuário não escolhe: o SCRAM mais forte
    /// primeiro (a senha nunca vai para o servidor), PLAIN só em último caso.
    pub const PREFERENCE: [Mechanism; 3] = [Mechanism::ScramSha256, Mechanism::ScramSha1, Mechanism::Plain];
}

/// Payload do PLAIN, já em base64: "\0usuario\0senha".
pub fn plain_payload(username: &str, password: &str) -> String {
    let mut raw = Vec::with_capacity(username.len() + password.len() + 2);
    raw.push(0);
    raw.extend_from_slice(username.as_bytes());
    raw.push(0);
    raw.extend_from_slice(password.as_bytes());
    base64_encode(&raw)
}

/// No SCRAM, '=' e ',' no nome de usuário viram "=3D" e "=2C".
pub fn escape_username(username: &str) -> String {
    username.replace('=', "=3D").replace(',', "=2C")
}

/// Nonce do cliente: 24 bytes em base64.
///
/// Usa o `RandomState` da std, que é semeado pelo gerador aleatório do sistema
/// (no Windows, ProcessPrng/BCryptGenRandom). Cada `RandomState::new()` na
/// mesma thread usa chaves diferentes, então os três blocos não se repetem.
pub fn random_nonce() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let mut bytes = Vec::with_capacity(24);
    for i in 0..3u8 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u8(i);
        bytes.extend_from_slice(&h.finish().to_le_bytes());
    }
    base64_encode(&bytes)
}

/// Função de hash do SCRAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScramHash {
    Sha1,
    Sha256,
}

impl ScramHash {
    fn h(self, data: &[u8]) -> Vec<u8> {
        match self {
            ScramHash::Sha1 => sha1(data).to_vec(),
            ScramHash::Sha256 => sha256(data).to_vec(),
        }
    }
    fn hmac(self, key: &[u8], msg: &[u8]) -> Vec<u8> {
        match self {
            ScramHash::Sha1 => hmac_sha1(key, msg).to_vec(),
            ScramHash::Sha256 => hmac_sha256(key, msg).to_vec(),
        }
    }
    fn hi(self, password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
        match self {
            ScramHash::Sha1 => pbkdf2_hmac_sha1(password, salt, iterations).to_vec(),
            ScramHash::Sha256 => pbkdf2_hmac_sha256(password, salt, iterations).to_vec(),
        }
    }
}

/// Estado do cliente SCRAM durante uma autenticação.
pub struct Scram {
    hash: ScramHash,
    password: String,
    client_nonce: String,
    client_first_bare: String,
    server_signature: Option<Vec<u8>>,
}

impl Scram {
    pub fn new(hash: ScramHash, username: &str, password: &str) -> Self {
        Self::with_nonce(hash, username, password, &random_nonce())
    }

    /// Nonce fixo, para reproduzir os vetores das RFCs nos testes.
    pub fn with_nonce(hash: ScramHash, username: &str, password: &str, nonce: &str) -> Self {
        Self {
            hash,
            password: password.to_string(),
            client_nonce: nonce.to_string(),
            client_first_bare: format!("n={},r={}", escape_username(username), nonce),
            server_signature: None,
        }
    }

    /// client-first-message (vai em base64 dentro de `<auth>`).
    pub fn client_first(&self) -> String {
        format!("{GS2_HEADER}{}", self.client_first_bare)
    }

    /// Recebe o server-first-message (já decodificado) e devolve o client-final-message.
    pub fn client_final(&mut self, server_first: &str) -> Result<String, String> {
        let mut nonce = None;
        let mut salt = None;
        let mut iterations = None;
        for part in server_first.split(',') {
            let (key, value) = part.split_once('=').ok_or("server-first malformado")?;
            match key {
                "r" => nonce = Some(value),
                "s" => salt = Some(value),
                "i" => iterations = Some(value),
                "m" => return Err("o servidor exige uma extensão SCRAM não suportada".into()),
                _ => {}
            }
        }
        let nonce = nonce.ok_or("server-first sem nonce (r=)")?;
        let salt = salt.ok_or("server-first sem salt (s=)")?;
        let iterations: u32 = iterations
            .ok_or("server-first sem iterações (i=)")?
            .parse()
            .map_err(|_| "número de iterações inválido")?;

        // O nonce do servidor tem que começar com o nosso; senão é resposta para outra sessão.
        if !nonce.starts_with(&self.client_nonce) || nonce.len() == self.client_nonce.len() {
            return Err("o nonce do servidor não continua o nonce do cliente".into());
        }
        if iterations == 0 {
            return Err("número de iterações inválido (0)".into());
        }
        let salt = base64_decode(salt).ok_or("salt não é base64 válido")?;

        let hash = self.hash;
        let salted = hash.hi(self.password.as_bytes(), &salt, iterations);
        let client_key = hash.hmac(&salted, b"Client Key");
        let stored_key = hash.h(&client_key);
        let server_key = hash.hmac(&salted, b"Server Key");

        let without_proof = format!("c={},r={nonce}", base64_encode(GS2_HEADER.as_bytes()));
        let auth_message = format!("{},{server_first},{without_proof}", self.client_first_bare);

        let client_signature = hash.hmac(&stored_key, auth_message.as_bytes());
        let proof: Vec<u8> = client_key.iter().zip(&client_signature).map(|(k, s)| k ^ s).collect();
        self.server_signature = Some(hash.hmac(&server_key, auth_message.as_bytes()));

        Ok(format!("{without_proof},p={}", base64_encode(&proof)))
    }

    /// Confere o "v=" do server-final-message: prova que o servidor também conhece a senha.
    pub fn verify_server_final(&self, server_final: &str) -> Result<(), String> {
        let expected = self.server_signature.as_ref().ok_or("client_final ainda não foi chamado")?;
        for part in server_final.split(',') {
            if let Some(v) = part.strip_prefix("v=") {
                let got = base64_decode(v).ok_or("assinatura do servidor não é base64")?;
                return if &got == expected {
                    Ok(())
                } else {
                    Err("assinatura do servidor não confere (servidor falso ou senha diferente)".into())
                };
            }
            if let Some(e) = part.strip_prefix("e=") {
                return Err(format!("o servidor recusou: {e}"));
            }
        }
        Err("server-final sem assinatura (v=)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exemplo completo da RFC 5802, seção 5.
    #[test]
    fn scram_sha1_rfc5802_example() {
        let mut c = Scram::with_nonce(ScramHash::Sha1, "user", "pencil", "fyko+d2lbbFgONRv9qkxdawL");
        assert_eq!(c.client_first(), "n,,n=user,r=fyko+d2lbbFgONRv9qkxdawL");

        let server_first = "r=fyko+d2lbbFgONRv9qkxdawL3rfcNHYJY1ZVvWVs7j,s=QSXCR+Q6sek8bf92,i=4096";
        assert_eq!(
            c.client_final(server_first).unwrap(),
            "c=biws,r=fyko+d2lbbFgONRv9qkxdawL3rfcNHYJY1ZVvWVs7j,p=v0X8v3Bz2T0CJGbJQyF0X+HI4Ts="
        );
        assert!(c.verify_server_final("v=rmF9pqV8S7suAoZWja4dJRkFsKQ=").is_ok());
        assert!(c.verify_server_final("v=AAAAAAAAAAAAAAAAAAAAAAAAAAA=").is_err());
    }

    /// Exemplo completo da RFC 7677, seção 3.
    #[test]
    fn scram_sha256_rfc7677_example() {
        let mut c = Scram::with_nonce(ScramHash::Sha256, "user", "pencil", "rOprNGfwEbeRWgbNEkqO");
        assert_eq!(c.client_first(), "n,,n=user,r=rOprNGfwEbeRWgbNEkqO");

        let server_first =
            "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";
        assert_eq!(
            c.client_final(server_first).unwrap(),
            "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,\
             p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="
        );
        assert!(c.verify_server_final("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=").is_ok());
        assert!(c.verify_server_final("v=rmF9pqV8S7suAoZWja4dJRkFsKQ=").is_err());
    }

    #[test]
    fn scram_rejects_foreign_nonce() {
        let mut c = Scram::with_nonce(ScramHash::Sha1, "user", "pencil", "abc");
        assert!(c.client_final("r=xyz123,s=QSXCR+Q6sek8bf92,i=4096").is_err());
        // Nonce igual ao do cliente, sem a parte do servidor, também é inválido.
        assert!(c.client_final("r=abc,s=QSXCR+Q6sek8bf92,i=4096").is_err());
    }

    #[test]
    fn plain_and_escaping() {
        assert_eq!(plain_payload("teste1", "x"), base64_encode(b"\0teste1\0x"));
        assert_eq!(escape_username("a=b,c"), "a=3Db=2Cc");
    }

    #[test]
    fn nonces_differ() {
        let a = random_nonce();
        let b = random_nonce();
        assert_ne!(a, b);
        assert!(!a.contains(','));
        assert_eq!(base64_decode(&a).unwrap().len(), 24);
    }
}
