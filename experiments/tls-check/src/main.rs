// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Monta um cliente TLS completo (config + conexao) para forcar o link de todo o backend.
use std::sync::Arc;

#[cfg(any(feature = "ring", feature = "aws", feature = "rustcrypto"))]
fn make() {
    #[cfg(feature = "ring")]
    let provider = rustls::crypto::ring::default_provider();
    #[cfg(feature = "aws")]
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    #[cfg(feature = "rustcrypto")]
    let provider = rustls_rustcrypto::provider();

    let roots = rustls::RootCertStore::empty();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versoes")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from("lumia.test").unwrap();
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).expect("conexao");
    let mut out = Vec::new();
    conn.write_tls(&mut out).expect("client hello");
    println!("ClientHello com {} bytes", out.len());
}

#[cfg(feature = "native")]
fn make() {
    let c = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .expect("connector");
    let _ = c;
    println!("TlsConnector criado");
}

fn main() {
    make();
}
