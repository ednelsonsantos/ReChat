// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Teste de viabilidade: uma tela XAML de verdade no Lumia, montada em Rust.
//!
//! Título, área de mensagens, caixa de texto e botão Enviar. Tocar em Enviar
//! copia o texto digitado para a área de mensagens e limpa a caixa. Sem rede:
//! o objetivo é só provar que XAML + teclado + eventos funcionam pela ABI.

#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use lumia_app::winrt::{self, ComPtr};
use lumia_app::xaml;

const PAGE: &str = r#"
<Grid xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
      xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
      Background="{ThemeResource ApplicationPageBackgroundThemeBrush}"
      Padding="12,8,12,8">
  <Grid.RowDefinitions>
    <RowDefinition Height="Auto"/>
    <RowDefinition Height="*"/>
    <RowDefinition Height="Auto"/>
  </Grid.RowDefinitions>
  <TextBlock Text="XMPP Lumia" Style="{StaticResource TitleTextBlockStyle}" Margin="0,0,0,12"/>
  <ScrollViewer x:Name="Scroll" Grid.Row="1" VerticalScrollBarVisibility="Auto">
    <TextBlock x:Name="Log" TextWrapping="Wrap" Style="{StaticResource BodyTextBlockStyle}"/>
  </ScrollViewer>
  <Grid Grid.Row="2" Margin="0,12,0,0">
    <Grid.ColumnDefinitions>
      <ColumnDefinition Width="*"/>
      <ColumnDefinition Width="Auto"/>
    </Grid.ColumnDefinitions>
    <TextBox x:Name="Input" PlaceholderText="Mensagem" Margin="0,0,8,0"/>
    <!-- AllowFocusOnInteraction=False: tocar em Enviar não tira o foco da caixa.
         Senão o teclado fecha no meio do toque, a tela se reorganiza, o botão
         sai de baixo do dedo e o clique se perde (visto no Lumia deitado). -->
    <Button x:Name="Send" Grid.Column="1" Content="Enviar" AllowFocusOnInteraction="False"/>
  </Grid>
</Grid>
"#;

struct Ui {
    log: ComPtr,
    input: ComPtr,
    scroll: ComPtr,
}

thread_local! {
    // Controles XAML só podem ser usados na thread da interface.
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC: {info}"))));
    log("xaml-check iniciado");
    if let Err(e) = winrt::init_apartment().and_then(|()| xaml::start(on_launched)) {
        log(&format!("ERRO fatal: {e}"));
        std::process::exit(1);
    }
}

fn on_launched() -> winrt::Result<()> {
    let result = build_page();
    if let Err(e) = &result {
        log(&format!("erro montando a tela: {e}"));
    }
    result
}

fn build_page() -> winrt::Result<()> {
    // Antes de pôr o conteúdo: não desenhar por baixo dos botões de navegação.
    let bounds = match xaml::use_visible_bounds() {
        Ok(b) => {
            let s = format!(
                "Janela: {}\nArea visivel: {}\nModo antes: {} | pedido aceito: {}\n",
                b.window,
                b.visible,
                if b.mode_before == 0 { "UseVisible" } else { "UseCoreWindow" },
                if b.applied { "sim" } else { "nao" }
            );
            log(&s);
            s
        }
        Err(e) => {
            log(&format!("use_visible_bounds: {e}"));
            format!("Medidas indisponiveis: {e}\n")
        }
    };

    let root = xaml::load(PAGE)?;
    xaml::show(&root)?;
    // Margens calculadas pela área visível e pelo teclado (o UseVisible sozinho
    // não bastou no Lumia 640 XL: o rodapé ficava sob os botões de navegação).
    let layout = match xaml::keep_in_visible_area(&root) {
        Ok(()) => xaml::last_layout_error().map(|e| format!("Ajuste da tela: {e}\n")).unwrap_or_default(),
        Err(e) => format!("Ajuste da tela falhou: {e}\n"),
    };
    let log_block = xaml::find(&root, "Log")?;
    let input = xaml::find(&root, "Input")?;
    let send = xaml::find(&root, "Send")?;
    let scroll = xaml::find(&root, "Scroll")?;
    xaml::set_text_block_text(
        &log_block,
        &format!("Ola do Rust + XAML no Lumia!\nDigite algo e toque em Enviar.\n\n{bounds}{layout}\n"),
    )?;
    xaml::on_click(&send, on_send)?;
    UI.with(|ui| *ui.borrow_mut() = Some(Ui { log: log_block, input, scroll }));
    log("tela montada");
    Ok(())
}

fn on_send() {
    let result = UI.with(|ui| -> winrt::Result<()> {
        let ui = ui.borrow();
        let Some(ui) = ui.as_ref() else { return Ok(()) };
        let text = xaml::text_box_text(&ui.input)?;
        if text.trim().is_empty() {
            return Ok(());
        }
        let current = xaml::text_block_text(&ui.log)?;
        xaml::set_text_block_text(&ui.log, &format!("{current}Voce: {}\n", text.trim()))?;
        xaml::set_text_box_text(&ui.input, "")?;
        xaml::scroll_to_end(&ui.scroll)
    });
    if let Err(e) = result {
        log(&format!("erro no Enviar: {e}"));
    }
}

fn log(text: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let path = std::env::temp_dir().join("xaml-check.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}
