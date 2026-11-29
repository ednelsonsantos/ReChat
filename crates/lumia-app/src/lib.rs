// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Camada mínima de WinRT compartilhada pelos executáveis do Lumia:
//! - `lumia-app` (src/main.rs): o probe com CoreWindow e caixas de mensagem;
//! - `xaml-check` (src/bin/xaml-check.rs): teste de viabilidade de uma tela XAML.

pub mod background;
pub mod emoji;
pub mod notify;
pub mod watcher;
pub mod winrt;
pub mod xaml;
