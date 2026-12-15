// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! RedstoneChat: cliente XMPP para Windows 10 Mobile (Lumia), com tela XAML
//! feita direto pela ABI do WinRT e o Prose (prose-core-client) como motor.
//! O nome homenageia o "Redstone", codinome das versões do Windows 10 Mobile.
//!
//! Visual a partir dos modelos em `Layout/` (fundo preto, vermelho Redstone):
//! - **Login**: endereço XMPP, senha e, em "Opções avançadas de servidor",
//!   host e porta manuais; a conta só vai para o cofre do Windows depois que o
//!   servidor aceita a senha;
//! - **Listas** (Pivot CONVERSAS | CONTATOS | SALAS): avatar com iniciais e
//!   bolinha de presença, nome, última mensagem, horário e mensagens novas;
//!   barra de comandos com "nova conversa" e "sair da conta";
//! - **Conversa**: cabeçalho vermelho (voltar, avatar, nome, estado), balões
//!   (recebidas à esquerda, enviadas em vermelho à direita, com horário) e a
//!   caixa "Digite uma mensagem..." com o botão de enviar.
//!
//! Pedidos de presença aparecem num painel com "Aceitar" e "Recusar". O botão
//! voltar do aparelho fecha a conversa. Só servidores com certificado público.
//! A sessão (`session::ProseSession`) roda numa thread com o tokio; a cada
//! 200 ms um DispatcherTimer traz os eventos para a tela.
//! Comandos na conversa: /aceitar, /pedir, /conta.

#![windows_subsystem = "windows"]

mod connector;
mod omemo;
mod omemo_keys;
mod outqueue;
mod gif;
mod session;
mod accounts;
mod sticker;
mod upload;
mod vigia;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, FixedOffset, Local, TimeZone, Utc};
use lumia_app::winrt::{self, ComPtr, PasswordVault, Ptr};
use lumia_app::notify;
use lumia_app::watcher::{RoomAlerts as Alerts, WatchedRoom};
use lumia_app::xaml::{self, escape};
use session::{AccountView, ContactInfo, Event, Line, ProseSession, RoomInfo};

/// Nome da entrada no cofre de senhas (o cofre é separado por app/pacote).
pub(crate) const VAULT_RESOURCE: &str = "redstone-chat";
/// Começo do nome da cópia de um anexo em LocalState (o resto é o nome original).
pub(crate) const ATTACH_PREFIX: &str = "anexo-";
const RECONNECT_AFTER: Duration = Duration::from_secs(5);
/// Teto da espera entre tentativas seguidas que falham (a espera dobra a cada
/// falha: 5 s, 10 s, 20 s... até 10 min).
const RECONNECT_MAX: Duration = Duration::from_secs(600);

/// Tentativas seguidas de entrar que falharam (zera ao conectar).
static RECONNECT_FAILS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// A vigia acabou de ser acordada pelo Windows: a rede está liberada agora.
static NETWORK_WINDOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A vigia foi acordada (dados no socket ou keepalive): boa hora para a
/// conexão principal tentar de novo, se estiver esperando.
pub(crate) fn note_network_window() {
    NETWORK_WINDOW.store(true, std::sync::atomic::Ordering::SeqCst);
}
const APP_NAME: &str = "RedstoneChat";

/// Vermelho "Redstone": a cor de destaque do app (botões, logo, mensagens enviadas).
const RED: &str = "#A4122C";
/// Configuração "OMEMO por padrão" (nome novo: quem tinha a antiga desligada
/// por nunca ter mexido passa a ter o padrão ligado).
pub(crate) const OMEMO_DEFAULT: &str = "omemo_padrao";
const XMLNS: &str = r#"xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation""#;

/// Pasta dos dados do Prose (banco SQLite, chaves do OMEMO, avatares).
///
/// No UWP a pasta temporária do app é `...\Packages\<app>\AC\Temp`, que o
/// Windows pode limpar; os dados vão para `...\Packages\<app>\LocalState`, a
/// pasta permanente do app. Fora do pacote (testes no PC), fica na temporária.
///
/// Com várias contas, é a pasta da conta na tela (ou, no despertar da vigia
/// de outra conta, a dessa conta): ver `accounts`.
pub(crate) fn data_dir() -> std::path::PathBuf {
    accounts::slot_dir(accounts::current())
}

/// Página inteira. `{RED}` é trocado por [`RED`] antes de carregar.
/// Sem `Spacing`/`ColumnSpacing`: só existem a partir do Windows 10 1709, e o
/// Lumia está no 1703.
const PAGE: &str = r##"
<Grid xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
      xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
      x:Name="Root" RequestedTheme="Dark" Background="#000000">
<!-- O vermelho Redstone no lugar da cor de destaque do sistema (chaves, abas,
     progresso). Os controles pegam essas cores por ThemeResource, então elas
     precisam estar nos dicionários de tema (visto no Lumia: fora deles, a
     chave ligada continuava azul). -->
<Grid.Resources>
  <ResourceDictionary>
    <ResourceDictionary.ThemeDictionaries>
      <ResourceDictionary x:Key="Dark">
        <Color x:Key="SystemAccentColor">{RED}</Color>
        <SolidColorBrush x:Key="SystemControlHighlightAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlHighlightAltAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlForegroundAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlBackgroundAccentBrush" Color="{RED}"/>
      </ResourceDictionary>
      <ResourceDictionary x:Key="Default">
        <Color x:Key="SystemAccentColor">{RED}</Color>
        <SolidColorBrush x:Key="SystemControlHighlightAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlHighlightAltAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlForegroundAccentBrush" Color="{RED}"/>
        <SolidColorBrush x:Key="SystemControlBackgroundAccentBrush" Color="{RED}"/>
      </ResourceDictionary>
    </ResourceDictionary.ThemeDictionaries>
  </ResourceDictionary>
</Grid.Resources>

<!-- Tela de login (modelo: Layout/, "Entrar no RedstoneChat"). -->
<ScrollViewer x:Name="LoginView" VerticalScrollBarVisibility="Auto">
  <StackPanel Padding="24,36,24,24" MaxWidth="420">
    <!-- Logo: balão vermelho com "Re". -->
    <Grid Width="96" Height="84" HorizontalAlignment="Center" Margin="0,0,0,16">
      <Path Data="M0,0 L96,0 L96,64 L44,64 L22,84 L22,64 L0,64 Z" Fill="{RED}"/>
      <TextBlock Text="Re" FontSize="38" FontWeight="SemiLight" Foreground="White"
                 HorizontalAlignment="Center" VerticalAlignment="Top" Margin="0,6,0,0"/>
    </Grid>
    <TextBlock Text="Entrar no RedstoneChat" FontSize="26" FontWeight="Light" Foreground="White"
               HorizontalAlignment="Center" Margin="0,0,0,20"/>

    <TextBlock Text="JID (Jabber ID)" FontSize="14" Foreground="#CCCCCC" Margin="0,0,0,6"/>
    <TextBox x:Name="LoginJid" PlaceholderText="usuario@servidor.com" InputScope="EmailSmtpAddress"
             IsSpellCheckEnabled="False" IsTextPredictionEnabled="False" BorderThickness="2"/>
    <TextBlock Text="Senha" FontSize="14" Foreground="#CCCCCC" Margin="0,14,0,6"/>
    <PasswordBox x:Name="LoginPassword" PlaceholderText="Senha" BorderThickness="2"/>

    <HyperlinkButton x:Name="LoginAdvancedToggle" Content="Opções avançadas de servidor &#x2304;"
                     Foreground="#E8566E" HorizontalAlignment="Center" Margin="0,12,0,0"
                     AllowFocusOnInteraction="False"/>
    <Grid x:Name="LoginAdvanced" Visibility="Collapsed" Margin="0,8,0,0">
      <Grid.ColumnDefinitions>
        <ColumnDefinition Width="2*"/>
        <ColumnDefinition Width="*"/>
      </Grid.ColumnDefinitions>
      <StackPanel Margin="0,0,12,0">
        <TextBlock Text="Servidor (Host)" FontSize="13" Foreground="#A0A0A0" Margin="0,0,0,6"/>
        <TextBox x:Name="LoginHost" PlaceholderText="automático" InputScope="Url"
                 IsSpellCheckEnabled="False" IsTextPredictionEnabled="False" BorderThickness="2"/>
      </StackPanel>
      <StackPanel Grid.Column="1">
        <TextBlock Text="Porta (5222)" FontSize="13" Foreground="#A0A0A0" Margin="0,0,0,6"/>
        <TextBox x:Name="LoginPort" Text="5222" InputScope="Number" BorderThickness="2"/>
      </StackPanel>
    </Grid>

    <TextBlock x:Name="LoginError" Foreground="#FF6B6B" TextWrapping="Wrap" Visibility="Collapsed"
               Margin="0,14,0,0"/>
    <ProgressBar x:Name="LoginProgress" IsIndeterminate="True" Visibility="Collapsed"
                 Foreground="{RED}" Margin="0,16,0,0"/>
    <Button x:Name="LoginConnect" Content="Conectar" HorizontalAlignment="Stretch" Height="44"
            FontSize="16" FontWeight="SemiBold" Background="{RED}" Foreground="White"
            Margin="0,16,0,0" AllowFocusOnInteraction="False"/>
    <HyperlinkButton x:Name="LoginCancel" Content="Voltar para a conta de antes" Foreground="#E8566E"
                     HorizontalAlignment="Center" Margin="0,12,0,0" Visibility="Collapsed"/>
    <TextBlock Text="A senha fica guardada no cofre do Windows deste aparelho." FontSize="12"
               Foreground="#808080" TextWrapping="Wrap" HorizontalAlignment="Center"
               TextAlignment="Center" Margin="0,12,0,0"/>
  </StackPanel>
</ScrollViewer>

<!-- Depois de entrar. -->
<Grid x:Name="MainView" Visibility="Collapsed">
  <Grid.RowDefinitions>
    <RowDefinition Height="Auto"/>
    <RowDefinition Height="*"/>
  </Grid.RowDefinitions>

  <!-- Pedido de presença: escondido até alguém pedir. -->
  <StackPanel x:Name="Request" Visibility="Collapsed" Padding="12,10" Background="#1A1A1A">
    <TextBlock x:Name="RequestText" TextWrapping="Wrap" Foreground="White"/>
    <StackPanel Orientation="Horizontal" Margin="0,8,0,0">
      <Button x:Name="Accept" Content="Aceitar" Background="{RED}" Foreground="White"
              AllowFocusOnInteraction="False"/>
      <Button x:Name="Deny" Content="Recusar" Margin="8,0,0,0" AllowFocusOnInteraction="False"/>
    </StackPanel>
  </StackPanel>

  <!-- Listas (modelo: Pivot CONVERSAS | CONTATOS | SALAS). -->
  <Grid x:Name="ListsView" Grid.Row="1">
    <Grid.RowDefinitions>
      <RowDefinition Height="*"/>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="Auto"/>
    </Grid.RowDefinitions>
    <Pivot x:Name="ListsPivot">
      <PivotItem Header="CONVERSAS">
        <Grid>
          <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
          </Grid.RowDefinitions>
          <TextBlock x:Name="Status" FontSize="12" Foreground="#A0A0A0" TextWrapping="Wrap"
                     Margin="0,0,0,6"/>
          <!-- Tipo de conversa: blocos quadrados, como os do Windows Phone. -->
          <StackPanel Grid.Row="1" Orientation="Horizontal" Margin="0,0,0,6">
            <Button x:Name="KindAll" Padding="0" Margin="0,0,6,0" Background="Transparent" BorderThickness="0"
                    AllowFocusOnInteraction="False">
              <Grid x:Name="KindAllBg" Background="{RED}" Padding="14,5">
                <TextBlock Text="todas" FontSize="14" Foreground="White"/>
              </Grid>
            </Button>
            <Button x:Name="KindPeople" Padding="0" Margin="0,0,6,0" Background="Transparent" BorderThickness="0"
                    AllowFocusOnInteraction="False">
              <Grid x:Name="KindPeopleBg" Background="#1E1E1E" Padding="14,5">
                <TextBlock Text="contatos" FontSize="14" Foreground="White"/>
              </Grid>
            </Button>
            <Button x:Name="KindRooms" Padding="0" Background="Transparent" BorderThickness="0"
                    AllowFocusOnInteraction="False">
              <Grid x:Name="KindRoomsBg" Background="#1E1E1E" Padding="14,5">
                <TextBlock Text="salas" FontSize="14" Foreground="White"/>
              </Grid>
            </Button>
          </StackPanel>
          <ListView x:Name="Chats" Grid.Row="2" SelectionMode="Single">
            <ListView.ItemContainerStyle>
              <Style TargetType="ListViewItem">
                <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
              </Style>
            </ListView.ItemContainerStyle>
          </ListView>
          <TextBlock x:Name="ChatsEmpty" Grid.Row="2" Foreground="#808080" TextWrapping="Wrap"
                     Text="Nenhuma conversa ainda. Toque num contato ou em + para começar."/>
        </Grid>
      </PivotItem>
      <PivotItem Header="CONTATOS">
        <ListView x:Name="Contacts" SelectionMode="Single">
          <ListView.ItemContainerStyle>
            <Style TargetType="ListViewItem">
              <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
            </Style>
          </ListView.ItemContainerStyle>
        </ListView>
      </PivotItem>
      <PivotItem Header="SALAS">
        <Grid>
          <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
          </Grid.RowDefinitions>
          <StackPanel Margin="0,0,0,8">
            <TextBox x:Name="RoomJid" PlaceholderText="sala@conference.servidor.org ou servidor.org"
                     BorderThickness="2" InputScope="EmailSmtpAddress" IsSpellCheckEnabled="False"
                     IsTextPredictionEnabled="False"/>
            <PasswordBox x:Name="RoomPassword" PlaceholderText="Senha (só se a sala pedir)" BorderThickness="2"
                         Margin="0,8,0,0"/>
            <Grid Margin="0,8,0,0">
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="*"/>
              </Grid.ColumnDefinitions>
              <Button x:Name="SearchRooms" Content="Procurar" HorizontalAlignment="Stretch" Margin="0,0,4,0"
                      AllowFocusOnInteraction="False"/>
              <Button x:Name="JoinRoom" Grid.Column="1" Content="Entrar" HorizontalAlignment="Stretch" Margin="4,0,0,0"
                      Background="{RED}" Foreground="White" AllowFocusOnInteraction="False"/>
            </Grid>
          </StackPanel>
          <!-- Resultado da busca: escondido até procurar. -->
          <StackPanel x:Name="RoomResultsPanel" Grid.Row="1" Visibility="Collapsed" Margin="0,0,0,8">
            <Grid>
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="Auto"/>
              </Grid.ColumnDefinitions>
              <TextBlock x:Name="RoomResultsTitle" FontSize="13" Foreground="#CCCCCC" TextWrapping="Wrap"
                         VerticalAlignment="Center"/>
              <HyperlinkButton x:Name="CloseResults" Grid.Column="1" Content="fechar" Foreground="#E8566E"
                               AllowFocusOnInteraction="False"/>
            </Grid>
            <ListView x:Name="RoomResults" SelectionMode="Single" MaxHeight="260">
              <ListView.ItemContainerStyle>
                <Style TargetType="ListViewItem">
                  <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
                </Style>
              </ListView.ItemContainerStyle>
            </ListView>
          </StackPanel>
          <ListView x:Name="Rooms" Grid.Row="2" SelectionMode="Single">
            <ListView.ItemContainerStyle>
              <Style TargetType="ListViewItem">
                <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
              </Style>
            </ListView.ItemContainerStyle>
          </ListView>
          <TextBlock x:Name="RoomsEmpty" Grid.Row="2" Foreground="#808080" TextWrapping="Wrap"
                     Text="Nenhuma sala ainda. Digite o endereço de uma sala e toque em Entrar, ou um servidor (vazio: o seu) e toque em Procurar. Dentro da sala: /sair (continua salva), /esquecer (tira da lista). Os avisos de cada sala ficam nos dados dela: toque no nome da sala."/>
        </Grid>
      </PivotItem>
      <!-- Só entra no Pivot quando há pedido de presença pendente. -->
      <PivotItem x:Name="InvitesTab" Header="CONVITES">
        <Grid>
          <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
            <RowDefinition Height="Auto"/>
          </Grid.RowDefinitions>
          <TextBlock Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,0,0,8"
                     Text="Pessoas que querem adicionar você, e mensagens de quem não está nos seus contatos (sem aviso até você aceitar). Toque num item e escolha. Aceitar um pedido: a pessoa passa a ver quando você está online e você pede para ver o dela. Aceitar uma mensagem: a conversa vai para CONVERSAS. Recusar uma mensagem bloqueia quem mandou."/>
          <ListView x:Name="Invites" Grid.Row="1" SelectionMode="Single">
            <ListView.ItemContainerStyle>
              <Style TargetType="ListViewItem">
                <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
              </Style>
            </ListView.ItemContainerStyle>
          </ListView>
          <StackPanel Grid.Row="2" Orientation="Horizontal" Margin="0,8,0,8">
            <Button x:Name="InviteAccept" Content="Aceitar" Background="{RED}" Foreground="White"
                    AllowFocusOnInteraction="False"/>
            <Button x:Name="InviteDeny" Content="Recusar" Margin="8,0,0,0" AllowFocusOnInteraction="False"/>
          </StackPanel>
        </Grid>
      </PivotItem>
    </Pivot>

    <!-- Filtro das listas: aberto pela lupa da barra. -->
    <StackPanel x:Name="FilterPanel" Grid.Row="1" Visibility="Collapsed" Padding="12,10" Background="#121212">
      <TextBox x:Name="Filter" PlaceholderText="Procurar nas conversas, contatos e salas" BorderThickness="2"
               IsSpellCheckEnabled="False" IsTextPredictionEnabled="False"/>
    </StackPanel>

    <!-- Nova conversa: aberta pelo botão + da barra. -->
    <StackPanel x:Name="NewChat" Grid.Row="1" Visibility="Collapsed" Padding="12,10" Background="#121212">
      <TextBlock Text="Nova conversa" FontSize="14" Foreground="#CCCCCC" Margin="0,0,0,6"/>
      <Grid>
        <Grid.ColumnDefinitions>
          <ColumnDefinition Width="*"/>
          <ColumnDefinition Width="Auto"/>
        </Grid.ColumnDefinitions>
        <TextBox x:Name="NewPeer" PlaceholderText="amigo@servidor.org" Margin="0,0,8,0" BorderThickness="2"
                 InputScope="EmailSmtpAddress" IsSpellCheckEnabled="False" IsTextPredictionEnabled="False"/>
        <Button x:Name="Open" Grid.Column="1" Content="Abrir" Background="{RED}" Foreground="White"
                AllowFocusOnInteraction="False"/>
      </Grid>
    </StackPanel>

    <CommandBar Grid.Row="2" Background="#121212">
      <AppBarButton x:Name="NewChatButton" Icon="Add" Label="nova conversa"/>
      <AppBarButton x:Name="FilterButton" Icon="Find" Label="procurar"/>
      <AppBarButton x:Name="AccountButton" Icon="Contact" Label="minha conta"/>
      <CommandBar.SecondaryCommands>
        <AppBarButton x:Name="SettingsButton" Label="configurações"/>
        <AppBarButton x:Name="LogoutButton" Label="sair da conta"/>
      </CommandBar.SecondaryCommands>
    </CommandBar>
  </Grid>

  <!-- Configurações (modelo: Layout/, "CONFIGURAÇÕES"). -->
  <Grid x:Name="SettingsView" Grid.Row="1" Visibility="Collapsed">
    <Grid.RowDefinitions>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="*"/>
    </Grid.RowDefinitions>
    <Grid Padding="0,6,12,6">
      <Grid.ColumnDefinitions>
        <ColumnDefinition Width="Auto"/>
        <ColumnDefinition Width="*"/>
      </Grid.ColumnDefinitions>
      <Button x:Name="SettingsBack" Width="44" Height="44" Background="Transparent" BorderThickness="0"
              Foreground="White" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE72B;" FontSize="16"/>
      </Button>
      <TextBlock Grid.Column="1" Text="CONFIGURAÇÕES" FontSize="26" FontWeight="Light" Foreground="#E0E0E0"
                 VerticalAlignment="Center"/>
    </Grid>
    <ScrollViewer Grid.Row="1" VerticalScrollBarVisibility="Auto">
      <StackPanel Padding="16,8,16,24">
        <TextBlock Text="Conta XMPP" FontSize="20" Foreground="White"/>
        <TextBlock x:Name="SettingsAccount" FontSize="14" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"/>
        <Button x:Name="SettingsLogout" Content="Sair da conta" Margin="0,10,0,0" AllowFocusOnInteraction="False"/>

        <TextBlock Text="Tema escuro OLED puro" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Fundo totalmente preto, que economiza bateria em telas AMOLED como a dos Lumia. Desligado, o fundo fica cinza-escuro."/>
        <ToggleSwitch x:Name="SettingsOled" OnContent="Ligado" OffContent="Desligado" IsOn="True"/>

        <TextBlock Text="Notificações e Live Tile" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Aviso de mensagem nova numa conversa fechada, e o bloco do RedstoneChat com a última mensagem e o número de não lidas. Com o app fechado, uma segunda conexão (RedstoneChat-vigia) fica com o Windows e acorda o app quando chega mensagem."/>
        <ToggleSwitch x:Name="SettingsNotify" OnContent="Ligado" OffContent="Desligado" IsOn="True"/>
        <TextBlock x:Name="SettingsVigia" FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap"/>

        <TextBlock Text="Criptografia OMEMO" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Ponta a ponta, compatível com Gajim e Conversations. Ligado (padrão): toda conversa com quem usa OMEMO fica cifrada, inclusive as que chegam e as que já existiam. Em cada conversa, o cadeado ao lado do enviar liga ou desliga. Numa conversa particular, o cadeado também segue a última mensagem: veio cifrada (do contato ou de outro aparelho seu), liga; veio sem cifra, desliga."/>
        <ToggleSwitch x:Name="SettingsOmemo" OnContent="Ligado" OffContent="Desligado"/>
        <TextBlock x:Name="SettingsOmemoInfo" FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap"
                   IsTextSelectionEnabled="True"/>

        <TextBlock Text="Conversas" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Aviso de leitura: quem mandou vê ✓✓ azul quando você lê (conversas particulares, como no Conversations e no Gajim). Prévia de links: o app abre a página para mostrar título e foto; o site vê o seu endereço de internet."/>
        <ToggleSwitch x:Name="SettingsReadReceipts" Header="Avisar quando eu ler" OnContent="Ligado" OffContent="Desligado"/>
        <ToggleSwitch x:Name="SettingsLinkPreviews" Header="Prévia de links" OnContent="Ligado" OffContent="Desligado"/>

        <TextBlock Text="Conexão com o app fechado" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Desligado (recomendado): ao sair da tela o app desconecta e só a vigia fica ligada para avisar; ao voltar, ele reconecta em alguns segundos. Ligado: o app continua conectado e as mensagens já estão lá ao abrir, mas gasta mais bateria e dados."/>
        <ToggleSwitch x:Name="SettingsKeepOnline" OnContent="Ligado" OffContent="Desligado"/>

        <TextBlock Text="Avisos das salas com o app fechado" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Cada sala acompanhada faz a vigia baixar a lista de participantes a cada reconexão (umas 50 por dia): em salas grandes, Nenhum economiza dados e bateria."/>
        <TextBlock Text="Padrão das salas" FontSize="15" Foreground="White" Margin="0,12,0,0"/>
        <ComboBox x:Name="SettingsRoomAlerts" HorizontalAlignment="Stretch" Margin="0,6,0,0">
          <ComboBoxItem Content="Só quando citam meu apelido"/>
          <ComboBoxItem Content="Todas as mensagens"/>
          <ComboBoxItem Content="Nenhum (a vigia não entra nas salas)"/>
        </ComboBox>
        <Grid Margin="0,10,0,0">
          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
          <Button x:Name="RoomAlertsOff" Content="Desligar em todas" HorizontalAlignment="Stretch" Margin="0,0,4,0"
                  AllowFocusOnInteraction="False"/>
          <Button x:Name="RoomAlertsOn" Grid.Column="1" Content="Ligar em todas" HorizontalAlignment="Stretch" Margin="4,0,0,0"
                  AllowFocusOnInteraction="False"/>
        </Grid>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,6,0,0"
                   Text="Desligar em todas: padrão Nenhum. Ligar em todas: padrão só quando citam meu apelido. Os dois apagam as escolhas de cada sala."/>
        <TextBlock Text="Cada sala (toque para trocar)" FontSize="15" Foreground="White" Margin="0,14,0,0"/>
        <ListView x:Name="SettingsRoomList" SelectionMode="Single" Margin="0,4,0,0"
                  ScrollViewer.VerticalScrollMode="Disabled" ScrollViewer.VerticalScrollBarVisibility="Disabled"/>

        <TextBlock Text="Bloqueados" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"
                   Text="Quem está bloqueado não consegue mandar mensagem nem ver quando você está online (o bloqueio fica no servidor e vale também no Gajim e no Conversations). Para bloquear ou desbloquear: toque no nome no topo da conversa. Mensagens de quem não está nos seus contatos ficam na guia CONVITES até você aceitar."/>
        <TextBlock x:Name="SettingsBlocked" FontSize="13" Foreground="White" TextWrapping="Wrap" Margin="0,6,0,0"
                   IsTextSelectionEnabled="True"/>

        <TextBlock Text="Sobre o RedstoneChat" FontSize="20" Foreground="White" Margin="0,28,0,0"/>
        <TextBlock x:Name="SettingsAbout" FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"/>
        <TextBlock Text="Novidades desta versão" FontSize="15" Foreground="White" Margin="0,14,0,0"/>
        <TextBlock x:Name="SettingsNews" FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,2,0,0"/>
        <HyperlinkButton x:Name="ChangelogToggle" Content="Ver o changelog" Foreground="#E8566E" Margin="0,6,0,0"
                         AllowFocusOnInteraction="False"/>
        <StackPanel x:Name="ChangelogBox" Visibility="Collapsed">
          <TextBlock FontSize="13" Foreground="#A0A0A0" TextWrapping="Wrap" IsTextSelectionEnabled="True"
                     Text="&#x2705; validado no Lumia  &#x1F538; em teste  &#x26A0; problema conhecido&#10;Com os detalhes, no computador: github.com/ednelsonsantos/ReChat"/>
          <TextBlock x:Name="ChangelogText" FontSize="13" Foreground="#E0E0E0" TextWrapping="Wrap" Margin="0,10,0,0"/>
        </StackPanel>
      </StackPanel>
    </ScrollViewer>
  </Grid>

  <!-- Minha conta (modelo: a tela de conta do Gajim). -->
  <Grid x:Name="AccountView" Grid.Row="1" Visibility="Collapsed">
    <Grid.RowDefinitions>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="*"/>
    </Grid.RowDefinitions>
    <Grid Padding="0,6,12,6">
      <Grid.ColumnDefinitions>
        <ColumnDefinition Width="Auto"/>
        <ColumnDefinition Width="*"/>
      </Grid.ColumnDefinitions>
      <Button x:Name="AccountBack" Width="44" Height="44" Background="Transparent" BorderThickness="0"
              Foreground="White" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE72B;" FontSize="16"/>
      </Button>
      <TextBlock Grid.Column="1" Text="MINHA CONTA" FontSize="26" FontWeight="Light" Foreground="#E0E0E0"
                 VerticalAlignment="Center"/>
    </Grid>
    <ScrollViewer Grid.Row="1" VerticalScrollBarVisibility="Auto">
      <StackPanel Padding="16,8,16,24">
        <ItemsControl x:Name="AccountAvatar" Width="128" Height="128" HorizontalAlignment="Center" IsHitTestVisible="False"/>
        <HyperlinkButton x:Name="AccountPhoto" Content="Trocar foto" Foreground="#E8566E" HorizontalAlignment="Center"
                         AllowFocusOnInteraction="False"/>
        <TextBlock x:Name="AccountName" FontSize="26" FontWeight="SemiBold" Foreground="White" HorizontalAlignment="Center"
                   TextTrimming="CharacterEllipsis"/>
        <TextBlock x:Name="AccountUser" FontSize="16" Foreground="#A0A0A0" HorizontalAlignment="Center"/>

        <TextBlock Text="Conta" FontSize="20" Foreground="White" Margin="0,24,0,6"/>
        <Border Background="#1A1A1A" Padding="12,10">
          <StackPanel>
            <TextBlock Text="Endereço XMPP" FontSize="12" Foreground="#A0A0A0"/>
            <TextBlock x:Name="AccountJid" FontSize="15" Foreground="White" IsTextSelectionEnabled="True" TextWrapping="Wrap"/>
            <TextBlock Text="Status" FontSize="12" Foreground="#A0A0A0" Margin="0,12,0,4"/>
            <ComboBox x:Name="AccountStatus" HorizontalAlignment="Stretch">
              <ComboBoxItem Content="&#x25CF; Disponível"/>
              <ComboBoxItem Content="&#x25CF; Ausente"/>
              <ComboBoxItem Content="&#x25CF; Ocupado"/>
            </ComboBox>
            <TextBlock Text="Mensagem de status" FontSize="12" Foreground="#A0A0A0" Margin="0,12,0,4"/>
            <Grid>
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="Auto"/>
              </Grid.ColumnDefinitions>
              <TextBox x:Name="AccountStatusText" BorderThickness="2" Margin="0,0,8,0" MaxLength="200"
                       PlaceholderText="Ex.: no trabalho até as 18 h"/>
              <Button x:Name="AccountStatusSave" Grid.Column="1" Content="Salvar" Background="{RED}" Foreground="White"
                      AllowFocusOnInteraction="False"/>
            </Grid>
            <TextBlock Text="Aparece embaixo do seu nome no Gajim, no Conversations e em outros apps. Deixe vazio para apagar."
                       FontSize="12" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,4,0,0"/>
          </StackPanel>
        </Border>

        <TextBlock Text="Perfil" FontSize="20" Foreground="White" Margin="0,24,0,6"/>
        <Border Background="#1A1A1A" Padding="12,10">
          <StackPanel>
            <TextBlock Text="Nome" FontSize="12" Foreground="#A0A0A0" Margin="0,0,0,4"/>
            <Grid>
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="Auto"/>
              </Grid.ColumnDefinitions>
              <TextBox x:Name="AccountNameEdit" BorderThickness="2" Margin="0,0,8,0"/>
              <Button x:Name="AccountNameSave" Grid.Column="1" Content="Salvar" Background="{RED}" Foreground="White"
                      AllowFocusOnInteraction="False"/>
            </Grid>
            <TextBlock Text="Também é o seu apelido nas salas: ao salvar, o app entra de novo nelas com o nome novo."
                       FontSize="12" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,4,0,0"/>
            <TextBlock Text="Fuso horário" FontSize="12" Foreground="#A0A0A0" Margin="0,12,0,0"/>
            <TextBlock x:Name="AccountTime" FontSize="15" Foreground="White"/>
          </StackPanel>
        </Border>

        <TextBlock Text="Segurança (OMEMO)" FontSize="20" Foreground="White" Margin="0,24,0,6"/>
        <Border Background="#1A1A1A" Padding="12,10">
          <TextBlock x:Name="AccountOmemo" FontSize="13" Foreground="#E0E0E0" TextWrapping="Wrap" IsTextSelectionEnabled="True"/>
        </Border>

        <StackPanel x:Name="AccountsSection">
        <TextBlock Text="Contas neste aparelho" FontSize="20" Foreground="White" Margin="0,24,0,6"/>
        <StackPanel>
          <Button x:Name="AccountSlot0" Visibility="Collapsed" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left"
                  Background="#262626" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="AccountSlot1" Visibility="Collapsed" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left"
                  Background="#262626" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="AccountSlot2" Visibility="Collapsed" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left"
                  Background="#262626" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="AccountSlot3" Visibility="Collapsed" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left"
                  Background="#262626" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="AccountSlot4" Visibility="Collapsed" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left"
                  Background="#262626" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="AccountAdd" Content="+ Adicionar outra conta" HorizontalAlignment="Stretch"
                  HorizontalContentAlignment="Left" Background="#262626" AllowFocusOnInteraction="False"/>
        </StackPanel>
        <TextBlock x:Name="AccountsHint" FontSize="12" Foreground="#A0A0A0" TextWrapping="Wrap" Margin="0,4,0,0"
                   Text="Uma conta fica na tela por vez; as outras continuam avisando de mensagens novas (com as notificações ligadas)."/>
        </StackPanel>

        <Button x:Name="AccountLogout" Content="Sair desta conta" Margin="0,24,0,0" AllowFocusOnInteraction="False"/>
      </StackPanel>
    </ScrollViewer>
  </Grid>

  <!-- Conversa. -->
  <Grid x:Name="ChatView" Grid.Row="1" Visibility="Collapsed">
    <Grid.RowDefinitions>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="*"/>
      <RowDefinition Height="Auto"/>
    </Grid.RowDefinitions>
    <Grid Background="{RED}" Padding="0,6,4,6">
      <Grid.ColumnDefinitions>
        <ColumnDefinition Width="Auto"/>
        <ColumnDefinition Width="Auto"/>
        <ColumnDefinition Width="*"/>
        <ColumnDefinition Width="Auto"/>
      </Grid.ColumnDefinitions>
      <!-- Procurar nesta conversa. -->
      <Button x:Name="ChatSearch" Grid.Column="3" Width="44" Height="44" Background="Transparent" BorderThickness="0"
              Foreground="White" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE721;" FontSize="16"/>
      </Button>
      <Button x:Name="Back" Width="44" Height="44" Background="Transparent" BorderThickness="0"
              Foreground="White" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE72B;" FontSize="16"/>
      </Button>
      <!-- Avatar do contato ou da sala (montado pelo código: foto ou iniciais). -->
      <!-- Tocar na foto mostra os dados do contato ou da sala. -->
      <Button x:Name="ChatAvatarButton" Grid.Column="1" Padding="0" Margin="0,0,8,0" Background="Transparent"
              BorderThickness="0" VerticalAlignment="Center" AllowFocusOnInteraction="False">
        <ItemsControl x:Name="ChatAvatar" Width="48" Height="48" IsHitTestVisible="False"/>
      </Button>
      <!-- Tocável: nas salas, mostra quem está nela. -->
      <Button x:Name="ChatTitle" Grid.Column="2" Background="Transparent" BorderThickness="0" Padding="0"
              HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" AllowFocusOnInteraction="False">
        <StackPanel>
          <TextBlock x:Name="ChatName" FontSize="18" FontWeight="SemiBold" Foreground="White"
                     TextTrimming="CharacterEllipsis"/>
          <TextBlock x:Name="ChatStatus" FontSize="12" Foreground="#F2C4CC" TextTrimming="CharacterEllipsis"/>
        </StackPanel>
      </Button>
    </Grid>
    <Grid x:Name="SearchBar" Grid.Row="1" Visibility="Collapsed" Background="#1A1A1A" Padding="12,6,4,6">
      <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
      <TextBox x:Name="ChatSearchBox" PlaceholderText="Procurar nesta conversa" BorderThickness="2"/>
      <Button x:Name="SearchClose" Grid.Column="1" Width="40" Height="36" Padding="0" Background="Transparent"
              BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE711;" FontSize="14"/>
      </Button>
    </Grid>
    <ScrollViewer x:Name="Participants" Grid.Row="1" Visibility="Collapsed" MaxHeight="220"
                  Background="#1A1A1A" Padding="16,10" VerticalScrollBarVisibility="Auto">
      <StackPanel>
        <TextBlock x:Name="ParticipantsText" FontSize="14" Foreground="#E0E0E0" TextWrapping="Wrap"
                   IsTextSelectionEnabled="True"/>
        <!-- Dados do contato ou da sala: remover contato, sair da sala. -->
        <StackPanel x:Name="InfoActions" Visibility="Collapsed" Margin="0,12,0,0">
          <Button x:Name="InfoPrimary" HorizontalAlignment="Stretch" Background="#3A1A1E" Foreground="White"
                  BorderThickness="0" Padding="12,8" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="InfoSecondary" HorizontalAlignment="Stretch" Background="#3A1A1E" Foreground="White"
                  BorderThickness="0" Padding="12,8" Margin="0,0,0,6" AllowFocusOnInteraction="False"/>
          <Button x:Name="InfoAlerts" HorizontalAlignment="Stretch" Background="#262626" Foreground="White"
                  BorderThickness="0" Padding="12,8" Margin="0,0,0,6" AllowFocusOnInteraction="False"
                  HorizontalContentAlignment="Left"/>
          <Button x:Name="InfoMute" HorizontalAlignment="Stretch" Background="#262626" Foreground="White"
                  BorderThickness="0" Padding="12,8" AllowFocusOnInteraction="False"/>
        </StackPanel>
      </StackPanel>
    </ScrollViewer>

    <ScrollViewer x:Name="Scroll" Grid.Row="2" VerticalScrollBarVisibility="Auto" Padding="12,6,12,6">
      <ItemsControl x:Name="Messages"/>
    </ScrollViewer>
    <!-- Dia e hora do que está no topo, só enquanto a conversa rola. -->
    <Border x:Name="ScrollDate" Grid.Row="2" Visibility="Collapsed" IsHitTestVisible="False" VerticalAlignment="Top"
            HorizontalAlignment="Center" Margin="0,8,0,0" Padding="12,4,12,5" CornerRadius="12" Background="#E6262626">
      <TextBlock x:Name="ScrollDateText" FontSize="13" Foreground="#E0E0E0"/>
    </Border>
    <!-- Resposta: aparece acima do campo, como nos apps atuais. -->
    <Grid x:Name="ReplyBar" Grid.Row="2" VerticalAlignment="Bottom" Visibility="Collapsed" Background="#1A1A1A"
          Padding="12,6,4,6">
      <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
      <Border BorderBrush="{RED}" BorderThickness="3,0,0,0" Padding="8,0,0,0">
        <StackPanel>
          <TextBlock x:Name="ReplyTitle" FontSize="12" FontWeight="SemiBold" Foreground="#E8566E"/>
          <TextBlock x:Name="ReplyText" FontSize="13" Foreground="#C0C0C0" TextTrimming="CharacterEllipsis"/>
        </StackPanel>
      </Border>
      <Button x:Name="ReplyCancel" Grid.Column="1" Width="40" Height="36" Padding="0" Background="Transparent"
              BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE711;" FontSize="14"/>
      </Button>
    </Grid>
    <!-- Menções nas salas: digitar @ sugere quem está na sala. -->
    <Grid x:Name="MentionBar" Grid.Row="2" VerticalAlignment="Bottom" Visibility="Collapsed" Background="#1A1A1A" MaxHeight="180">
      <ListView x:Name="MentionList" SelectionMode="Single" Padding="8,4"/>
    </Grid>
    <!-- Gravando uma mensagem de voz. -->
    <Grid x:Name="RecordBar" Grid.Row="2" VerticalAlignment="Bottom" Visibility="Collapsed" Background="#1A1A1A"
          Padding="12,6,4,6">
      <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
      <TextBlock x:Name="RecordText" FontSize="15" Foreground="#E8566E" VerticalAlignment="Center"/>
      <Button x:Name="RecordCancel" Grid.Column="1" Content="Cancelar" Height="36" Padding="10,0" Margin="0,0,4,0"
              Background="Transparent" BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False"/>
      <Button x:Name="RecordSend" Grid.Column="2" Width="44" Height="36" Background="{RED}" Foreground="White"
              AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE724;"/>
      </Button>
    </Grid>
    <!-- Segurar em cima de uma mensagem: barra do Gajim (reações, responder, mais). -->
    <StackPanel x:Name="MessageMenu" Grid.Row="2" VerticalAlignment="Bottom" Visibility="Collapsed"
                Background="#262626" Padding="8,8,8,4">
      <TextBlock x:Name="MenuPreview" FontSize="12" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis" Margin="6,0,6,6"/>
      <StackPanel Orientation="Horizontal">
            <Button x:Name="React1" Content="👍" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React2" Content="❤️" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React3" Content="😂" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuMoreEmoji" Width="44" Height="40" Padding="0" Background="Transparent" BorderThickness="0"
                  Foreground="White" AllowFocusOnInteraction="False"><FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE76E;" FontSize="18"/></Button>
            <Button x:Name="MenuReply" Width="44" Height="40" Padding="0" Background="Transparent" BorderThickness="0"
                  Foreground="White" AllowFocusOnInteraction="False"><FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE97A;" FontSize="18"/></Button>
            <Button x:Name="MenuMore" Width="44" Height="40" Padding="0" Background="Transparent" BorderThickness="0"
                  Foreground="White" AllowFocusOnInteraction="False"><FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE712;" FontSize="18"/></Button>
      </StackPanel>
      <StackPanel x:Name="EmojiMore" Orientation="Horizontal" Visibility="Collapsed" Margin="0,4,0,0">
            <Button x:Name="React4" Content="😮" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React5" Content="😢" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React6" Content="🙏" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React7" Content="🔥" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React8" Content="🎉" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
            <Button x:Name="React9" Content="👏" Width="44" Height="40" Padding="0" FontSize="20" Background="Transparent"
                  BorderThickness="0" AllowFocusOnInteraction="False"/>
      </StackPanel>
      <StackPanel x:Name="MoreActions" Visibility="Collapsed" Margin="0,4,0,0">
            <Button x:Name="MenuForward" Content="Encaminhar" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuEdit" Content="Editar" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuSaveSticker" Content="Salvar figurinha" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuCopy" Content="Copiar" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuRetract" Content="Retirar (apagar para todos)" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
            <Button x:Name="MenuClose" Content="Fechar" HorizontalAlignment="Stretch" HorizontalContentAlignment="Left" Padding="12,8"
                  Background="Transparent" BorderThickness="0" Foreground="White" AllowFocusOnInteraction="False"/>
      </StackPanel>
    </StackPanel>
    <!-- Clipe: os anexos em grade (como no isaCloud e no Conversations). -->
    <Grid x:Name="AttachPanel" Grid.Row="2" VerticalAlignment="Bottom" Visibility="Collapsed" Background="#1A1A1A"
          Padding="8,10,8,6">
      <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="*"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
      <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
      <Button x:Name="AttachFile" Grid.Column="0" Grid.Row="0" HorizontalAlignment="Center" Background="Transparent"
              BorderThickness="0" Padding="4" Margin="0,6" AllowFocusOnInteraction="False">
        <StackPanel>
          <Border Width="56" Height="56" CornerRadius="28" Background="#5A1E28" HorizontalAlignment="Center">
            <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE8A5;" FontSize="22" Foreground="White"/>
          </Border>
          <TextBlock Text="Foto ou arquivo" FontSize="13" Foreground="#E0E0E0" HorizontalAlignment="Center" Margin="0,6,0,0"/>
        </StackPanel>
      </Button>
      <Button x:Name="AttachCamera" Grid.Column="1" Grid.Row="0" HorizontalAlignment="Center" Background="Transparent"
              BorderThickness="0" Padding="4" Margin="0,6" AllowFocusOnInteraction="False">
        <StackPanel>
          <Border Width="56" Height="56" CornerRadius="28" Background="#5A1E28" HorizontalAlignment="Center">
            <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE722;" FontSize="22" Foreground="White"/>
          </Border>
          <TextBlock Text="Câmera" FontSize="13" Foreground="#E0E0E0" HorizontalAlignment="Center" Margin="0,6,0,0"/>
        </StackPanel>
      </Button>
      <Button x:Name="AttachStickers" Grid.Column="2" Grid.Row="0" HorizontalAlignment="Center" Background="Transparent"
              BorderThickness="0" Padding="4" Margin="0,6" AllowFocusOnInteraction="False">
        <StackPanel>
          <Border Width="56" Height="56" CornerRadius="28" Background="#5A1E28" HorizontalAlignment="Center">
            <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE76E;" FontSize="22" Foreground="White"/>
          </Border>
          <TextBlock Text="Figurinhas" FontSize="13" Foreground="#E0E0E0" HorizontalAlignment="Center" Margin="0,6,0,0"/>
        </StackPanel>
      </Button>
      <Button x:Name="AttachGif" Grid.Column="0" Grid.Row="1" HorizontalAlignment="Center" Background="Transparent"
              BorderThickness="0" Padding="4" Margin="0,6" AllowFocusOnInteraction="False">
        <StackPanel>
          <Border Width="56" Height="56" CornerRadius="28" Background="#5A1E28" HorizontalAlignment="Center">
            <TextBlock Text="GIF" FontSize="17" FontWeight="Bold" Foreground="White" HorizontalAlignment="Center" VerticalAlignment="Center"/>
          </Border>
          <TextBlock Text="GIF" FontSize="13" Foreground="#E0E0E0" HorizontalAlignment="Center" Margin="0,6,0,0"/>
        </StackPanel>
      </Button>
      <Button x:Name="AttachStickerPhoto" Grid.Column="1" Grid.Row="1" HorizontalAlignment="Center" Background="Transparent"
              BorderThickness="0" Padding="4" Margin="0,6" AllowFocusOnInteraction="False">
        <StackPanel>
          <Border Width="56" Height="56" CornerRadius="28" Background="#5A1E28" HorizontalAlignment="Center">
            <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE91B;" FontSize="22" Foreground="White"/>
          </Border>
          <TextBlock Text="Figurinha de foto" FontSize="13" Foreground="#E0E0E0" HorizontalAlignment="Center" Margin="0,6,0,0"/>
        </StackPanel>
      </Button>
    </Grid>
    <Grid Grid.Row="3" Padding="10,8" Background="#0F0F0F">
      <Grid.ColumnDefinitions>
        <ColumnDefinition Width="*"/>
        <ColumnDefinition Width="Auto"/>
        <ColumnDefinition Width="Auto"/>
      </Grid.ColumnDefinitions>
      <!-- Campo com o clipe dentro, à direita. -->
      <Grid Margin="0,0,4,0">
        <TextBox x:Name="Input" PlaceholderText="Digite uma mensagem..." BorderThickness="2" Padding="10,5,40,5"/>
        <Button x:Name="AttachMenu" HorizontalAlignment="Right" VerticalAlignment="Stretch" Width="38" Padding="0"
                Background="Transparent" BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE723;" FontSize="18"/>
        </Button>
      </Grid>
      <!-- OMEMO desta conversa: cadeado fechado (ligado) ou aberto. -->
      <Button x:Name="Lock" Grid.Column="1" Width="36" Height="36" Padding="0" Background="Transparent" BorderThickness="0"
              Margin="0,0,4,0" AllowFocusOnInteraction="False">
        <Grid>
          <FontIcon x:Name="LockOn" FontFamily="Segoe MDL2 Assets" Glyph="&#xE72E;" Foreground="#3FB950"/>
          <FontIcon x:Name="LockOff" FontFamily="Segoe MDL2 Assets" Glyph="&#xE785;" Foreground="#808080"/>
        </Grid>
      </Button>
      <!-- Campo vazio: microfone (mensagem de voz). Com texto: enviar. -->
      <Button x:Name="Mic" Grid.Column="2" Width="44" Height="36" Background="{RED}" Foreground="White"
              AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE720;"/>
      </Button>
      <Button x:Name="Send" Grid.Column="2" Width="44" Height="36" Background="{RED}" Foreground="White"
              Visibility="Collapsed" AllowFocusOnInteraction="False">
        <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE724;"/>
      </Button>
    </Grid>
    <!-- Encaminhar: escolher a conversa de destino. -->
    <Grid x:Name="ForwardPanel" Grid.Row="1" Grid.RowSpan="3" Background="#121212" Visibility="Collapsed">
      <Grid.RowDefinitions>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="*"/>
      </Grid.RowDefinitions>
      <Grid Padding="12,8,4,8">
        <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
        <StackPanel>
          <TextBlock Text="Encaminhar para" FontSize="18" FontWeight="SemiBold" Foreground="White"/>
          <TextBlock x:Name="ForwardPreview" FontSize="12" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
        </StackPanel>
        <Button x:Name="ForwardCancel" Grid.Column="1" Width="44" Height="44" Padding="0" Background="Transparent"
                BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE711;" FontSize="16"/>
        </Button>
      </Grid>
      <TextBox x:Name="ForwardSearch" Grid.Row="1" PlaceholderText="Procurar contato ou sala" BorderThickness="2" Margin="12,0,12,8"/>
      <ListView x:Name="ForwardList" Grid.Row="2" SelectionMode="Single">
        <ListView.ItemContainerStyle>
          <Style TargetType="ListViewItem">
            <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
          </Style>
        </ListView.ItemContainerStyle>
      </ListView>
    </Grid>
    <!-- Figurinhas: tocar envia; ☆ favorita; lixeira apaga. -->
    <Grid x:Name="StickerPanel" Grid.Row="1" Grid.RowSpan="3" Background="#121212" Visibility="Collapsed">
      <Grid.RowDefinitions>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="*"/>
      </Grid.RowDefinitions>
      <Grid Padding="12,8,4,8">
        <Grid.ColumnDefinitions>
          <ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/>
        </Grid.ColumnDefinitions>
        <TextBlock Text="Figurinhas" FontSize="18" FontWeight="SemiBold" Foreground="White" VerticalAlignment="Center"/>
        <Button x:Name="StickerToGif" Grid.Column="1" Content="GIF" FontWeight="Bold" Height="44" Padding="10,0" Background="Transparent"
                BorderThickness="0" Foreground="{RED}" AllowFocusOnInteraction="False"/>
        <Button x:Name="StickerFavMode" Grid.Column="2" Width="44" Height="44" Padding="0" Background="Transparent"
                BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE734;" FontSize="18"/>
        </Button>
        <Button x:Name="StickerDeleteMode" Grid.Column="3" Width="44" Height="44" Padding="0" Background="Transparent"
                BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE74D;" FontSize="18"/>
        </Button>
        <Button x:Name="StickerClose" Grid.Column="4" Width="44" Height="44" Padding="0" Background="Transparent"
                BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE711;" FontSize="16"/>
        </Button>
      </Grid>
      <Grid Grid.Row="1" Margin="12,0,12,8">
        <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
        <TextBlock x:Name="StickerHint" FontSize="12" Foreground="#A0A0A0" TextWrapping="Wrap" VerticalAlignment="Center"/>
        <Button x:Name="StickerFromPhoto" Grid.Column="1" Content="+ Com foto" Height="34" Padding="10,0" Margin="8,0,0,0"
                Background="#1F1F1F" BorderThickness="0" Foreground="White" FontSize="13" AllowFocusOnInteraction="False"/>
      </Grid>
      <GridView x:Name="StickerGrid" Grid.Row="2" SelectionMode="Single" Padding="8,0,8,8"/>
    </Grid>
    <!-- GIFs (GIPHY ou KLIPY): "em alta" ou busca; "Figurinha" manda como figurinha. -->
    <Grid x:Name="GifPanel" Grid.Row="1" Grid.RowSpan="3" Background="#121212" Visibility="Collapsed">
      <Grid.RowDefinitions>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="*"/>
        <RowDefinition Height="Auto"/>
      </Grid.RowDefinitions>
      <Grid Padding="12,8,4,8">
        <Grid.ColumnDefinitions>
          <ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/>
        </Grid.ColumnDefinitions>
        <TextBlock Text="GIFs" FontSize="18" FontWeight="SemiBold" Foreground="White" VerticalAlignment="Center"/>
        <Button x:Name="GifProvider" Grid.Column="1" Content="GIPHY" Height="40" Padding="8,0" Margin="0,0,4,0" Background="#1F1F1F"
                BorderThickness="0" Foreground="White" FontSize="13" AllowFocusOnInteraction="False"/>
        <Button x:Name="GifStickerToggle" Grid.Column="2" Content="Figurinha" Height="40" Padding="8,0" Background="#1F1F1F"
                BorderThickness="0" Foreground="#C0C0C0" FontSize="13" AllowFocusOnInteraction="False"/>
        <Button x:Name="GifClose" Grid.Column="3" Width="44" Height="44" Padding="0" Background="Transparent"
                BorderThickness="0" Foreground="#C0C0C0" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE711;" FontSize="16"/>
        </Button>
      </Grid>
      <Grid Grid.Row="1" Margin="12,0,12,6">
        <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
        <TextBox x:Name="GifSearch" PlaceholderText="Procurar GIF" BorderThickness="2"/>
        <Button x:Name="GifSearchGo" Grid.Column="1" Width="44" Height="34" Margin="6,0,0,0" Padding="0" Background="{RED}"
                Foreground="White" AllowFocusOnInteraction="False">
          <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE721;" FontSize="16"/>
        </Button>
      </Grid>
      <TextBlock x:Name="GifHint" Grid.Row="2" FontSize="12" Foreground="#A0A0A0" Margin="12,0,12,6" TextWrapping="Wrap"/>
      <GridView x:Name="GifGrid" Grid.Row="3" SelectionMode="Single" Padding="8,0,8,0"/>
      <Grid Grid.Row="4" Padding="12,4,12,8">
        <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
        <Button x:Name="GifMore" Content="Mais" Height="36" Padding="12,0" Background="#1F1F1F" BorderThickness="0"
                Foreground="White" AllowFocusOnInteraction="False"/>
        <TextBlock x:Name="GifPowered" Grid.Column="1" FontSize="11" Foreground="#808080" HorizontalAlignment="Right" VerticalAlignment="Center"/>
      </Grid>
    </Grid>
  </Grid>
</Grid>
</Grid>
"##;

/// Uma conta: endereço, senha e servidor manual (ou `None`: achar pelo DNS).
#[derive(Clone)]
struct Account {
    user: String,
    password: String,
    server: connector::Server,
}

struct LoginUi {
    view: ComPtr,
    jid: ComPtr,
    password: ComPtr,
    advanced_toggle: ComPtr,
    advanced: ComPtr,
    host: ComPtr,
    port: ComPtr,
    error: ComPtr,
    progress: ComPtr,
    connect: ComPtr,
    cancel: ComPtr,
}

struct Ui {
    root: ComPtr,
    login: LoginUi,
    main_view: ComPtr,
    settings_view: ComPtr,
    settings_account: ComPtr,
    settings_oled: ComPtr,
    settings_notify: ComPtr,
    settings_vigia: ComPtr,
    request: ComPtr,
    request_text: ComPtr,
    lists_pivot: ComPtr,
    invites_tab: ComPtr,
    invites: ComPtr,
    lists_view: ComPtr,
    status: ComPtr,
    chats: ComPtr,
    chats_empty: ComPtr,
    /// Fundos dos blocos "todas / contatos / salas".
    kind_bg: [ComPtr; 3],
    contacts: ComPtr,
    rooms: ComPtr,
    rooms_empty: ComPtr,
    room_jid: ComPtr,
    room_password: ComPtr,
    room_results_panel: ComPtr,
    room_results_title: ComPtr,
    room_results: ComPtr,
    new_chat: ComPtr,
    filter_panel: ComPtr,
    filter: ComPtr,
    participants: ComPtr,
    participants_text: ComPtr,
    info_actions: ComPtr,
    info_primary: ComPtr,
    info_secondary: ComPtr,
    new_peer: ComPtr,
    chat_view: ComPtr,
    chat_avatar: ComPtr,
    chat_name: ComPtr,
    chat_status: ComPtr,
    scroll: ComPtr,
    scroll_date: ComPtr,
    scroll_date_text: ComPtr,
    messages: ComPtr,
    message_menu: ComPtr,
    menu_preview: ComPtr,
    emoji_more: ComPtr,
    more_actions: ComPtr,
    menu_retract: ComPtr,
    menu_forward: ComPtr,
    forward_panel: ComPtr,
    forward_preview: ComPtr,
    forward_search: ComPtr,
    forward_list: ComPtr,
    sticker_panel: ComPtr,
    sticker_grid: ComPtr,
    sticker_hint: ComPtr,
    menu_save_sticker: ComPtr,
    menu_edit: ComPtr,
    gif_panel: ComPtr,
    gif_grid: ComPtr,
    gif_hint: ComPtr,
    gif_search: ComPtr,
    gif_provider: ComPtr,
    gif_sticker: ComPtr,
    gif_more: ComPtr,
    gif_powered: ComPtr,
    record_bar: ComPtr,
    attach_panel: ComPtr,
    send_button: ComPtr,
    mic_button: ComPtr,
    record_text: ComPtr,
    search_bar: ComPtr,
    search_box: ComPtr,
    info_mute: ComPtr,
    info_alerts: ComPtr,
    mention_bar: ComPtr,
    mention_list: ComPtr,
    settings_read_receipts: ComPtr,
    settings_link_previews: ComPtr,
    reply_bar: ComPtr,
    reply_title: ComPtr,
    reply_text: ComPtr,
    input: ComPtr,
    lock: ComPtr,
    lock_on: ComPtr,
    lock_off: ComPtr,
    settings_omemo: ComPtr,
    settings_omemo_info: ComPtr,
    settings_blocked: ComPtr,
    settings_keep_online: ComPtr,
    account_view: ComPtr,
    account_avatar: ComPtr,
    account_name: ComPtr,
    account_user: ComPtr,
    account_jid: ComPtr,
    account_status: ComPtr,
    account_name_edit: ComPtr,
    account_status_text: ComPtr,
    account_slots: Vec<ComPtr>,
    account_add: ComPtr,
    accounts_section: ComPtr,
    accounts_hint: ComPtr,
    account_time: ComPtr,
    account_omemo: ComPtr,
    settings_room_alerts: ComPtr,
    settings_room_list: ComPtr,
}

/// Item de uma conversa: mensagem ou aviso do sistema.
enum Entry {
    Message(Line),
    Notice(String),
}

#[derive(Default)]
struct Conversation {
    entries: Vec<Entry>,
    unread: u32,
    /// O histórico já foi posto no começo (uma vez por abertura do app).
    history_loaded: bool,
}

impl Conversation {
    fn last_message(&self) -> Option<&Line> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Message(l) => Some(l),
            Entry::Notice(_) => None,
        })
    }
}

#[derive(Default)]
struct State {
    ui: Option<Ui>,
    /// Conexão desligada porque o app saiu da tela (configuração).
    paused: bool,
    /// A nossa conta (nome, foto, status), para o painel.
    account_view: Option<AccountView>,
    account: Option<Account>,
    session: Option<ProseSession>,
    online: bool,
    /// Entrando pela tela de login: se falhar, volta para ela com o erro (sem
    /// tentar de novo sozinho); se der certo, a conta vai para o cofre.
    logging_in: bool,
    advanced_open: bool,
    reconnect_at: Option<Instant>,
    own_jid: String,
    contacts: Vec<ContactInfo>,
    /// Salas de grupo (MUC) em que a conta está.
    rooms: Vec<RoomInfo>,
    conversations: HashMap<String, Conversation>,
    /// Conversa aberta (None: listas).
    open: Option<String>,
    /// Endereços na ordem em que aparecem em cada lista.
    chats_order: Vec<String>,
    contacts_order: Vec<String>,
    rooms_order: Vec<String>,
    /// Endereços do resultado da busca de salas, na ordem da lista.
    room_results: Vec<String>,
    /// Sala pedida e ainda não confirmada (abre quando entrar).
    joining: Option<String>,
    pending_subscriptions: Vec<String>,
    /// OMEMO ligado por conversa particular (o que o Prose informou).
    encrypted: HashMap<String, bool>,
    /// Este aparelho no OMEMO (para as configurações).
    omemo_device: Option<(String, usize)>,
    /// Endereços bloqueados no servidor (XEP-0191).
    blocked: Vec<String>,
    /// Desconhecidos na guia CONVITES, na ordem da lista (depois dos pedidos).
    strangers_order: Vec<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// O que mudou nesta versão, para Configurações > Sobre. Atualizar a cada pacote.
const NEWS: &str = include_str!("../novidades.txt");

/// Resumo do CHANGELOG.md, gerado por build.rs.
const CHANGELOG: &str = include_str!(concat!(env!("OUT_DIR"), "/changelog.txt"));

thread_local! {
    /// Botão, caixa e texto do changelog.
    static CHANGELOG_UI: RefCell<Option<(ComPtr, ComPtr, ComPtr)>> = const { RefCell::new(None) };
    static CHANGELOG_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Mostra ou esconde o changelog. O texto só é montado ao abrir: a tela de
/// configurações abre sem esse peso.
fn toggle_changelog() {
    let open = !CHANGELOG_OPEN.with(|o| o.get());
    CHANGELOG_OPEN.with(|o| o.set(open));
    CHANGELOG_UI.with(|c| {
        let Ok(ui) = c.try_borrow() else { return };
        let Some((button, panel, text)) = ui.as_ref() else { return };
        if open {
            log(&format!("changelog aberto no app ({} linhas)", CHANGELOG.lines().count()));
        }
        let result = xaml::set_text_block_text(text, if open { CHANGELOG } else { "" })
            .and_then(|()| xaml::set_visible(panel, open))
            .and_then(|()| xaml::set_content_text(button, if open { "Fechar o changelog" } else { "Ver o changelog" }));
        if let Err(e) = result {
            log(&format!("changelog: {e}"));
        }
    });
}

/// A versão do pacote instalado; fora de um pacote, a do Cargo.toml.
fn app_version() -> String {
    winrt::package_version().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC: {info}"))));
    // A data do exe diz qual pacote está instalado (para ler o log).
    let built = std::env::current_exe()
        .and_then(std::fs::metadata)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or_default();
    log(&format!("{APP_NAME} iniciado (exe de {built})"));
    log(&format!("versão {} ({})", app_version(), env!("REDSTONE_PACOTE")));
    prose_log();
    // Antes do start: o Windows pode abrir o app direto em segundo plano (vigia).
    xaml::on_background_activated(vigia::on_background);
    if let Err(e) = winrt::init_apartment().and_then(|()| xaml::start(on_launched)) {
        log(&format!("ERRO fatal: {e}"));
        std::process::exit(1);
    }
}

/// Monta a tela. Se falhar, o Windows fecha o app sem dizer nada: o motivo
/// vai para o log (com o detalhe do Windows, ex.: linha do XAML recusado).
fn on_launched() -> winrt::Result<()> {
    let result = build_ui();
    if let Err(e) = &result {
        let details = winrt::last_error_details().unwrap_or_default();
        log(&format!("ERRO ao montar a tela: {e} {details}"));
    }
    result
}

fn build_ui() -> winrt::Result<()> {
    let mut page = PAGE.replace("{RED}", RED);
    let no_gifs = gif::available().is_empty();
    if no_gifs {
        // Sem chave do GIPHY nem do KLIPY (pacote público): os botões de GIF
        // somem, e a figurinha de foto ocupa o lugar do GIF na grade do clipe.
        page = page.replace(
            r#"x:Name="AttachStickerPhoto" Grid.Column="1""#,
            r#"x:Name="AttachStickerPhoto" Grid.Column="0""#,
        );
    }
    let root = xaml::load(&page)?;
    xaml::show(&root)?;
    if let Err(e) = xaml::keep_in_visible_area(&root) {
        log(&format!("ajuste da tela: {e}"));
    }
    if let Some(e) = xaml::last_layout_error() {
        log(&format!("ajuste da tela: {e}"));
    }
    // Saiu da tela durante a carga: o Windows espera a conexão fechar antes de
    // suspender o app (visto no log 31: ela ficou aberta até a volta, 22 s depois).
    if let Err(e) = xaml::on_suspending(session::still_leaving, Duration::from_secs(4)) {
        log(&format!("suspensão: {e}"));
    }
    if let Err(e) = xaml::on_window_events(on_window_activated, visibility_changed) {
        log(&format!("eventos da janela: {e}"));
    }
    multi_account_allowed(); // registra a memória do aparelho no log
    let find = |name: &str| {
        xaml::find(&root, name).inspect_err(|e| log(&format!("controle {name} não encontrado: {e}")))
    };
    let ui = Ui {
        login: LoginUi {
            view: find("LoginView")?,
            jid: find("LoginJid")?,
            password: find("LoginPassword")?,
            advanced_toggle: find("LoginAdvancedToggle")?,
            advanced: find("LoginAdvanced")?,
            host: find("LoginHost")?,
            port: find("LoginPort")?,
            error: find("LoginError")?,
            progress: find("LoginProgress")?,
            connect: find("LoginConnect")?,
            cancel: find("LoginCancel")?,
        },
        root: find("Root")?,
        main_view: find("MainView")?,
        settings_view: find("SettingsView")?,
        settings_account: find("SettingsAccount")?,
        settings_oled: find("SettingsOled")?,
        settings_notify: find("SettingsNotify")?,
        settings_vigia: find("SettingsVigia")?,
        request: find("Request")?,
        request_text: find("RequestText")?,
        lists_pivot: find("ListsPivot")?,
        invites_tab: find("InvitesTab")?,
        invites: find("Invites")?,
        lists_view: find("ListsView")?,
        status: find("Status")?,
        chats: find("Chats")?,
        chats_empty: find("ChatsEmpty")?,
        kind_bg: [find("KindAllBg")?, find("KindPeopleBg")?, find("KindRoomsBg")?],
        contacts: find("Contacts")?,
        rooms: find("Rooms")?,
        rooms_empty: find("RoomsEmpty")?,
        room_jid: find("RoomJid")?,
        room_password: find("RoomPassword")?,
        room_results_panel: find("RoomResultsPanel")?,
        room_results_title: find("RoomResultsTitle")?,
        room_results: find("RoomResults")?,
        new_chat: find("NewChat")?,
        filter_panel: find("FilterPanel")?,
        filter: find("Filter")?,
        participants: find("Participants")?,
        participants_text: find("ParticipantsText")?,
        info_actions: find("InfoActions")?,
        info_primary: find("InfoPrimary")?,
        info_secondary: find("InfoSecondary")?,
        new_peer: find("NewPeer")?,
        chat_view: find("ChatView")?,
        chat_avatar: find("ChatAvatar")?,
        chat_name: find("ChatName")?,
        chat_status: find("ChatStatus")?,
        scroll: find("Scroll")?,
        scroll_date: find("ScrollDate")?,
        scroll_date_text: find("ScrollDateText")?,
        messages: find("Messages")?,
        message_menu: find("MessageMenu")?,
        menu_preview: find("MenuPreview")?,
        emoji_more: find("EmojiMore")?,
        more_actions: find("MoreActions")?,
        menu_retract: find("MenuRetract")?,
        menu_forward: find("MenuForward")?,
        forward_panel: find("ForwardPanel")?,
        forward_preview: find("ForwardPreview")?,
        forward_search: find("ForwardSearch")?,
        forward_list: find("ForwardList")?,
        sticker_panel: find("StickerPanel")?,
        sticker_grid: find("StickerGrid")?,
        sticker_hint: find("StickerHint")?,
        menu_save_sticker: find("MenuSaveSticker")?,
        menu_edit: find("MenuEdit")?,
        gif_panel: find("GifPanel")?,
        gif_grid: find("GifGrid")?,
        gif_hint: find("GifHint")?,
        gif_search: find("GifSearch")?,
        gif_provider: find("GifProvider")?,
        gif_sticker: find("GifStickerToggle")?,
        gif_more: find("GifMore")?,
        gif_powered: find("GifPowered")?,
        record_bar: find("RecordBar")?,
        attach_panel: find("AttachPanel")?,
        send_button: find("Send")?,
        mic_button: find("Mic")?,
        record_text: find("RecordText")?,
        search_bar: find("SearchBar")?,
        search_box: find("ChatSearchBox")?,
        info_mute: find("InfoMute")?,
        info_alerts: find("InfoAlerts")?,
        mention_bar: find("MentionBar")?,
        mention_list: find("MentionList")?,
        settings_read_receipts: find("SettingsReadReceipts")?,
        settings_link_previews: find("SettingsLinkPreviews")?,
        reply_bar: find("ReplyBar")?,
        reply_title: find("ReplyTitle")?,
        reply_text: find("ReplyText")?,
        input: find("Input")?,
        lock: find("Lock")?,
        lock_on: find("LockOn")?,
        lock_off: find("LockOff")?,
        settings_omemo: find("SettingsOmemo")?,
        settings_omemo_info: find("SettingsOmemoInfo")?,
        settings_blocked: find("SettingsBlocked")?,
        settings_keep_online: find("SettingsKeepOnline")?,
        account_view: find("AccountView")?,
        account_avatar: find("AccountAvatar")?,
        account_name: find("AccountName")?,
        account_user: find("AccountUser")?,
        account_jid: find("AccountJid")?,
        account_status: find("AccountStatus")?,
        account_name_edit: find("AccountNameEdit")?,
        account_status_text: find("AccountStatusText")?,
        account_slots: (0..5).map(|i| find(&format!("AccountSlot{i}"))).collect::<winrt::Result<Vec<_>>>()?,
        account_add: find("AccountAdd")?,
        accounts_section: find("AccountsSection")?,
        accounts_hint: find("AccountsHint")?,
        account_time: find("AccountTime")?,
        account_omemo: find("AccountOmemo")?,
        settings_room_alerts: find("SettingsRoomAlerts")?,
        settings_room_list: find("SettingsRoomList")?,
    };
    xaml::on_click(&find("LoginConnect")?, on_login)?;
    xaml::on_click(&find("LoginCancel")?, cancel_add_account)?;
    xaml::on_click(&find("AccountAdd")?, on_add_account)?;
    xaml::on_click(&find("AccountSlot0")?, || on_account_slot(0))?;
    xaml::on_click(&find("AccountSlot1")?, || on_account_slot(1))?;
    xaml::on_click(&find("AccountSlot2")?, || on_account_slot(2))?;
    xaml::on_click(&find("AccountSlot3")?, || on_account_slot(3))?;
    xaml::on_click(&find("AccountSlot4")?, || on_account_slot(4))?;
    xaml::on_click(&find("LoginAdvancedToggle")?, toggle_advanced)?;
    xaml::on_click(&find("Accept")?, || answer_request(true))?;
    xaml::on_click(&find("Deny")?, || answer_request(false))?;
    xaml::on_click(&find("InviteAccept")?, || answer_invite(true))?;
    xaml::on_click(&find("InviteDeny")?, || answer_invite(false))?;
    xaml::on_click(&find("NewChatButton")?, toggle_new_chat)?;
    xaml::on_click(&find("FilterButton")?, toggle_filter)?;
    xaml::on_click(&find("AccountButton")?, show_account)?;
    xaml::on_click(&find("AccountBack")?, show_lists)?;
    xaml::on_click(&find("AccountPhoto")?, on_change_photo)?;
    xaml::on_click(&find("AccountNameSave")?, on_save_name)?;
    xaml::on_click(&find("AccountStatusSave")?, on_save_status_text)?;
    xaml::on_click(&find("AccountLogout")?, || logout(Some("Você saiu da conta.")))?;
    xaml::on_click(&find("ChatTitle")?, toggle_participants)?;
    xaml::on_click(&find("ChatAvatarButton")?, toggle_peer_info)?;
    xaml::on_click(&find("InfoPrimary")?, || on_info_action(1))?;
    xaml::on_click(&find("InfoSecondary")?, || on_info_action(2))?;
    xaml::on_click(&find("KindAll")?, || set_chat_kind(0))?;
    xaml::on_click(&find("KindPeople")?, || set_chat_kind(1))?;
    xaml::on_click(&find("KindRooms")?, || set_chat_kind(2))?;
    xaml::on_click(&find("LogoutButton")?, || logout(Some("Você saiu da conta.")))?;
    xaml::on_click(&find("Open")?, on_open)?;
    xaml::on_click(&find("JoinRoom")?, on_join_room)?;
    xaml::on_click(&find("SearchRooms")?, on_search_rooms)?;
    xaml::on_click(&find("CloseResults")?, || show_room_results(None))?;
    xaml::on_click(&find("Back")?, show_lists)?;
    xaml::on_click(&find("Send")?, on_send)?;
    xaml::on_click(&find("AttachMenu")?, toggle_attach)?;
    xaml::on_click(&find("AttachFile")?, || {
        close_attach();
        on_attach();
    })?;
    xaml::on_click(&find("AttachCamera")?, || {
        close_attach();
        on_camera();
    })?;
    xaml::on_click(&find("AttachStickers")?, || {
        close_attach();
        open_stickers();
    })?;
    if no_gifs {
        xaml::set_visible(&find("AttachGif")?, false)?;
        xaml::set_visible(&find("StickerToGif")?, false)?;
        log("GIF: pacote sem chaves, busca de GIF escondida");
    }
    xaml::on_click(&find("AttachGif")?, || {
        close_attach();
        if open_peer().is_some() {
            open_gifs();
        }
    })?;
    xaml::on_click(&find("AttachStickerPhoto")?, || {
        close_attach();
        on_sticker_from_photo();
    })?;
    xaml::on_hold(&find("Messages")?, "msg", on_message_hold)?;
    xaml::on_click(&find("React1")?, || react_with("👍"))?;
    xaml::on_click(&find("React2")?, || react_with("❤️"))?;
    xaml::on_click(&find("React3")?, || react_with("😂"))?;
    xaml::on_click(&find("React4")?, || react_with("😮"))?;
    xaml::on_click(&find("React5")?, || react_with("😢"))?;
    xaml::on_click(&find("React6")?, || react_with("🙏"))?;
    xaml::on_click(&find("React7")?, || react_with("🔥"))?;
    xaml::on_click(&find("React8")?, || react_with("🎉"))?;
    xaml::on_click(&find("React9")?, || react_with("👏"))?;
    xaml::on_click(&find("MenuMoreEmoji")?, || toggle_menu_part(true))?;
    xaml::on_click(&find("MenuMore")?, || toggle_menu_part(false))?;
    xaml::on_click(&find("MenuReply")?, on_menu_reply)?;
    xaml::on_click(&find("MenuCopy")?, on_menu_copy)?;
    xaml::on_click(&find("MenuForward")?, on_menu_forward)?;
    xaml::on_click(&find("ForwardCancel")?, close_forward)?;
    xaml::on_click(&find("StickerClose")?, close_stickers)?;
    xaml::on_click(&find("StickerFavMode")?, || toggle_sticker_mode(StickerMode::Favorite))?;
    xaml::on_click(&find("StickerDeleteMode")?, || toggle_sticker_mode(StickerMode::Delete))?;
    xaml::on_click(&find("MenuSaveSticker")?, on_menu_save_sticker)?;
    xaml::on_click(&find("MenuEdit")?, on_menu_edit)?;
    xaml::on_click(&find("StickerToGif")?, open_gifs)?;
    xaml::on_click(&find("StickerFromPhoto")?, on_sticker_from_photo)?;
    xaml::on_click(&find("Mic")?, on_mic)?;
    xaml::on_click(&find("ChatSearch")?, toggle_search)?;
    xaml::on_click(&find("SearchClose")?, close_search)?;
    xaml::on_click(&find("InfoMute")?, toggle_mute)?;
    xaml::on_click(&find("InfoAlerts")?, cycle_room_alerts)?;
    xaml::on_click(&find("RecordSend")?, on_mic)?;
    xaml::on_click(&find("RecordCancel")?, cancel_recording)?;
    xaml::on_click(&find("GifClose")?, close_gifs)?;
    xaml::on_click(&find("GifProvider")?, next_gif_provider)?;
    xaml::on_click(&find("GifStickerToggle")?, toggle_gif_sticker)?;
    xaml::on_click(&find("GifSearchGo")?, on_gif_search)?;
    xaml::on_click(&find("GifMore")?, || load_gifs(false))?;
    xaml::on_click(&find("MenuRetract")?, on_menu_retract)?;
    xaml::on_click(&find("MenuClose")?, close_message_menu)?;
    xaml::on_click(&find("ReplyCancel")?, clear_reply)?;
    xaml::on_click(&find("Lock")?, on_lock)?;
    xaml::on_click(&find("SettingsButton")?, show_settings)?;
    xaml::on_click(&find("SettingsBack")?, show_lists)?;
    xaml::on_click(&find("SettingsLogout")?, || logout(Some("Você saiu da conta.")))?;
    xaml::set_text_block_text(
        &find("SettingsAbout")?,
        &format!(
            "Versão {}{}\nRust + Prose \u{2022} código aberto (MPL-2.0).\n\
             Cliente XMPP para Windows 10 Mobile; o nome homenageia o Redstone.",
            app_version(),
            if env!("REDSTONE_PACOTE") == "publico" { " (pacote público, sem busca de GIF)" } else { "" }
        ),
    )?;
    xaml::set_text_block_text(&find("SettingsNews")?, NEWS.trim())?;
    let changelog = (find("ChangelogToggle")?, find("ChangelogBox")?, find("ChangelogText")?);
    xaml::on_click(&changelog.0, toggle_changelog)?;
    CHANGELOG_UI.with(|c| *c.borrow_mut() = Some(changelog));
    // Tema: aplica o salvo antes de assinar o Toggled (que salvaria de novo).
    let oled = load_setting("oled", true);
    xaml::set_toggle(&ui.settings_oled, oled)?;
    apply_oled(&ui, oled);
    xaml::on_toggled(&ui.settings_oled, on_oled_toggled)?;
    xaml::set_toggle(&ui.settings_notify, load_setting("notify", true))?;
    xaml::on_toggled(&ui.settings_notify, on_notify_toggled)?;
    xaml::set_toggle(&ui.settings_omemo, load_setting(OMEMO_DEFAULT, true))?;
    xaml::set_toggle(&ui.settings_keep_online, load_setting("keep_online", false))?;
    xaml::on_toggled(&ui.settings_keep_online, || {
        let on = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::toggle_is_on(&ui.settings_keep_online).ok()));
        if let Some(on) = on {
            save_setting("keep_online", on);
        }
    })?;
    let alerts_index = match default_room_alerts() {
        Alerts::Mentions => 0,
        Alerts::All => 1,
        Alerts::None => 2,
    };
    xaml::set_selected_index(&ui.settings_room_alerts, alerts_index)?;
    xaml::on_selection_changed(&ui.settings_room_alerts, on_room_alerts_default)?;
    xaml::on_selection_changed(&ui.settings_room_list, on_settings_room_selected)?;
    xaml::on_click(&find("RoomAlertsOff")?, || set_all_room_alerts(Alerts::None))?;
    xaml::on_click(&find("RoomAlertsOn")?, || set_all_room_alerts(Alerts::Mentions))?;
    xaml::on_selection_changed(&ui.account_status, on_account_status)?;
    xaml::on_toggled(&ui.settings_omemo, || {
        let on = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::toggle_is_on(&ui.settings_omemo).ok()));
        if let Some(on) = on {
            save_setting(OMEMO_DEFAULT, on);
        }
    })?;
    xaml::on_selection_changed(&ui.chats, on_chat_selected)?;
    xaml::on_selection_changed(&ui.contacts, on_contact_selected)?;
    xaml::on_selection_changed(&ui.rooms, on_room_selected)?;
    xaml::on_selection_changed(&ui.room_results, on_room_result_selected)?;
    xaml::on_selection_changed(&ui.forward_list, on_forward_selected)?;
    xaml::on_selection_changed(&ui.sticker_grid, on_sticker_selected)?;
    xaml::on_selection_changed(&ui.gif_grid, on_gif_selected)?;
    xaml::on_selection_changed(&ui.mention_list, on_mention_selected)?;
    xaml::set_toggle(&ui.settings_read_receipts, load_setting("avisar_leitura", true))?;
    xaml::on_toggled(&ui.settings_read_receipts, || {
        let on = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::toggle_is_on(&ui.settings_read_receipts).ok()));
        if let Some(on) = on {
            save_setting("avisar_leitura", on);
        }
    })?;
    xaml::set_toggle(&ui.settings_link_previews, load_setting("previa_links", true))?;
    xaml::on_toggled(&ui.settings_link_previews, || {
        let on = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::toggle_is_on(&ui.settings_link_previews).ok()));
        if let Some(on) = on {
            save_setting("previa_links", on);
        }
    })?;
    if let Err(e) = xaml::on_back_requested(on_back) {
        log(&format!("botão voltar: {e}"));
    }
    STATE.with(|s| s.borrow_mut().ui = Some(ui));
    xaml::start_timer(Duration::from_millis(200), on_tick)?;

    // Conta guardada: entra direto. Senão, a tela de login.
    // A guia CONVITES começa fora do Pivot (volta quando chegar um pedido).
    show_request();
    // Várias contas: a da tela da última vez; se ela não tem senha no cofre
    // (ex.: o app fechou no meio de "Adicionar conta"), a primeira que tiver.
    let mut slot = accounts::active();
    let mut creds = vault_load(slot);
    if creds.is_none() {
        if let Some((n, c)) = accounts::list().into_iter().find_map(|(n, _)| Some((n, vault_load(n)?))) {
            slot = n;
            creds = Some(c);
            accounts::set_active(slot);
        }
    }
    match creds {
        Some((user, password)) => {
            show_main();
            connect(Account { user, password, server: load_server() });
        }
        None => show_login(None),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Textos, nomes, avatares e horários
// ---------------------------------------------------------------------------

fn short(jid: &str) -> String {
    jid.split(['@', '/']).next().unwrap_or(jid).to_string()
}

fn bare(jid: &str) -> &str {
    jid.split('/').next().unwrap_or(jid)
}

/// Nome para mostrar: o da sala, o da lista de contatos, ou a parte antes do "@".
fn display_name(jid: &str) -> String {
    if let Some(room) = room_info(jid) {
        let name = room.name.trim();
        return if name.is_empty() || name == jid { short(jid) } else { name.to_string() };
    }
    STATE.with(|s| {
        s.borrow()
            .contacts
            .iter()
            .find(|c| c.jid == jid)
            .map(|c| c.name.trim().to_string())
            .filter(|n| !n.is_empty() && n != jid)
            .unwrap_or_else(|| short(jid))
    })
}

/// Avisos de cada sala com o app fechado ("endereço=todas|menções|nenhum"
/// por linha; padrão: menções).
fn alerts_file() -> std::path::PathBuf {
    data_dir().join("salas-avisos.txt")
}

fn load_alerts() -> HashMap<String, Alerts> {
    std::fs::read_to_string(alerts_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter_map(|(j, m)| Some((j.trim().to_string(), Alerts::parse(m.trim())?)))
        .collect()
}

fn room_alerts(jid: &str) -> Alerts {
    load_alerts().get(jid).copied().unwrap_or_else(default_room_alerts)
}

/// Avisos das salas sem escolha própria (configurações; padrão: menções).
fn default_room_alerts() -> Alerts {
    load_value("room_alerts").and_then(|v| Alerts::parse(&v)).unwrap_or(Alerts::Mentions)
}

/// Lista das configurações: muda o padrão dos avisos das salas.
fn on_room_alerts_default() {
    let index = STATE.with(|s| s.try_borrow().ok()?.ui.as_ref().and_then(|ui| xaml::selected_index(&ui.settings_room_alerts).ok()));
    let alerts = match index {
        Some(0) => Alerts::Mentions,
        Some(1) => Alerts::All,
        Some(2) => Alerts::None,
        _ => return,
    };
    if default_room_alerts() == alerts {
        return;
    }
    save_value("room_alerts", alerts.as_str());
    save_vigia_rooms();
    refresh_lists();
    refresh_settings_rooms();
}

fn alerts_text(alerts: Alerts) -> &'static str {
    match alerts {
        Alerts::Mentions => "só quando citam meu apelido",
        Alerts::All => "todas as mensagens",
        Alerts::None => "nenhum",
    }
}

thread_local! {
    /// Salas na lista das configurações, na ordem mostrada.
    static SETTINGS_ROOMS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Lista das configurações: cada sala, com os avisos dela.
fn refresh_settings_rooms() {
    let own = load_alerts();
    let mut rooms: Vec<(String, String)> =
        STATE.with(|s| s.try_borrow().map(|s| s.rooms.iter().map(|r| r.jid.clone()).collect::<Vec<_>>()).unwrap_or_default())
            .into_iter()
            .map(|jid| (display_name(&jid), jid))
            .collect();
    rooms.sort_by_key(|(name, _)| name.to_lowercase());
    let items: Vec<String> = if rooms.is_empty() {
        vec![format!(r##"<TextBlock {XMLNS} Text="As salas aparecem aqui depois de conectar." FontSize="13" Foreground="#A0A0A0"/>"##)]
    } else {
        rooms
            .iter()
            .map(|(name, jid)| {
                let (alerts, from) = match own.get(jid) {
                    Some(a) => (*a, ""),
                    None => (default_room_alerts(), " (padrão)"),
                };
                let color = if alerts == Alerts::None { "#808080" } else { "#E8566E" };
                format!(
                    r##"<StackPanel {XMLNS} Padding="0,6,0,6">
                         <TextBlock Text="{}" FontSize="15" Foreground="White" TextTrimming="CharacterEllipsis"/>
                         <TextBlock Text="{}" FontSize="12" Foreground="{color}"/>
                       </StackPanel>"##,
                    escape(name),
                    escape(&format!("Avisos: {}{from}", alerts_text(alerts)))
                )
            })
            .collect()
    };
    SETTINGS_ROOMS.with(|r| *r.borrow_mut() = rooms.into_iter().map(|(_, jid)| jid).collect());
    // Emprestado só para ler: o evento de seleção também só lê.
    let result = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        Some(xaml::set_list_elements(&s.ui.as_ref()?.settings_room_list, &items))
    });
    if let Some(Err(e)) = result {
        log(&format!("avisos das salas: {e}"));
    }
}

/// Toque numa sala da lista: troca entre menções, todas e nenhum.
fn on_settings_room_selected() {
    let jid = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let list = &s.ui.as_ref()?.settings_room_list;
        let index = usize::try_from(xaml::selected_index(list).ok()?).ok()?;
        let jid = SETTINGS_ROOMS.with(|r| r.borrow().get(index).cloned())?;
        let _ = xaml::set_selected_index(list, -1);
        Some(jid)
    });
    let Some(jid) = jid else { return };
    let next = match room_alerts(&jid) {
        Alerts::Mentions => Alerts::All,
        Alerts::All => Alerts::None,
        Alerts::None => Alerts::Mentions,
    };
    set_room_alerts(&jid, next);
    refresh_lists();
    refresh_settings_rooms();
}

/// Desligar ou ligar em todas: muda o padrão e apaga as escolhas de cada sala.
fn set_all_room_alerts(alerts: Alerts) {
    if let Err(e) = std::fs::remove_file(alerts_file()) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log(&format!("salas-avisos.txt: {e}"));
        }
    }
    save_value("room_alerts", alerts.as_str());
    log(&format!("avisos das salas: {} em todas", alerts_text(alerts)));
    save_vigia_rooms();
    refresh_lists();
    let index = match alerts {
        Alerts::Mentions => 0,
        Alerts::All => 1,
        Alerts::None => 2,
    };
    // Dispara on_room_alerts_default, que não faz nada: o padrão já é esse.
    STATE.with(|s| {
        if let Some(ui) = s.try_borrow().ok().as_ref().and_then(|s| s.ui.as_ref()) {
            let _ = xaml::set_selected_index(&ui.settings_room_alerts, index);
        }
    });
    refresh_settings_rooms();
}

fn set_room_alerts(jid: &str, alerts: Alerts) {
    let mut all = load_alerts();
    all.insert(jid.to_string(), alerts);
    let text: String = all.iter().map(|(j, a)| format!("{j}={}\n", a.as_str())).collect();
    if let Err(e) = std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(alerts_file(), text)) {
        log(&format!("salas-avisos.txt: {e}"));
    }
    save_vigia_rooms();
}

/// Passa à vigia as salas em que estamos, com o apelido e os avisos de cada uma.
fn save_vigia_rooms() {
    let rooms: Vec<WatchedRoom> = STATE.with(|s| {
        let s = s.borrow();
        let user = short(&s.own_jid);
        s.rooms
            .iter()
            .filter(|r| r.joined && !r.nick.is_empty())
            .map(|r| WatchedRoom { jid: r.jid.clone(), nick: r.nick.clone(), alerts: room_alerts(&r.jid), user: user.clone() })
            .collect()
    });
    vigia::save_rooms(&rooms, &STATE.with(|s| s.borrow().rooms.iter().map(|r| (r.jid.clone(), display_name(&r.jid))).collect::<Vec<_>>()));
}

/// A sala com esse endereço, se for uma.
fn room_info(jid: &str) -> Option<RoomInfo> {
    STATE.with(|s| s.borrow().rooms.iter().find(|r| r.jid == jid).cloned())
}

fn members_label(n: usize) -> String {
    match n {
        0 => "sala de grupo".into(),
        1 => "1 participante".into(),
        n => format!("{n} participantes"),
    }
}

/// Duas iniciais do nome ("Ana Lúcia" -> "AL"; "vocesilva" -> "VO").
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let letters: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

/// Cor fixa por contato (a mesma pessoa tem sempre a mesma cor).
fn avatar_color(jid: &str) -> &'static str {
    const PALETTE: [&str; 8] = ["#A4122C", "#1F6FEB", "#8957E5", "#2DA44E", "#BF8700", "#0E7C86", "#C2185B", "#6E40C9"];
    let hash = jid.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    PALETTE[hash as usize % PALETTE.len()]
}

/// Cor do apelido nos balões das salas: a paleta dos avatares, clareada para
/// ler bem sobre o cinza do balão.
fn author_color(nick: &str) -> &'static str {
    const PALETTE: [&str; 8] = ["#FF7A8F", "#6CB6FF", "#B392F0", "#56D364", "#E3B341", "#39C5CF", "#F778BA", "#A371F7"];
    let hash = nick.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    PALETTE[hash as usize % PALETTE.len()]
}

/// (texto, cor da bolinha) para o estado vindo da sessão.
fn presence(state: &str) -> (&'static str, &'static str) {
    match state {
        "online" => ("Disponível", "#3FB950"),
        "ausente" => ("Ausente", "#E3B341"),
        "nao perturbe" => ("Ocupado", "#E5534B"),
        "invisivel" => ("Invisível", "#6E7681"),
        _ => ("Offline", "#6E7681"),
    }
}

fn contact_state(jid: &str) -> Option<String> {
    STATE.with(|s| s.borrow().contacts.iter().find(|c| c.jid == jid).map(|c| c.state.clone()))
}

/// Fuso do aparelho, pelo calendário do Windows (o chrono pode cair em UTC no
/// Windows 10 Mobile). Recalculado a cada 10 minutos (horário de verão).
fn local_offset() -> FixedOffset {
    thread_local! {
        static OFFSET: std::cell::Cell<Option<(FixedOffset, Instant)>> = const { std::cell::Cell::new(None) };
    }
    if let Some((off, at)) = OFFSET.with(|o| o.get()) {
        if at.elapsed() < Duration::from_secs(600) {
            return off;
        }
    }
    let chrono_off = Local::now().offset().local_minus_utc();
    let winrt_off = winrt::local_now().ok().and_then(|(y, mo, d, h, mi)| {
        let local = chrono::NaiveDate::from_ymd_opt(y, mo as u32, d as u32)?.and_hms_opt(h as u32, mi as u32, 0)?;
        let diff = (local - Utc::now().naive_utc()).num_seconds();
        // Arredonda para 15 minutos (os fusos reais).
        let rounded = ((diff as f64 / 900.0).round() as i32) * 900;
        (rounded.abs() <= 14 * 3600).then_some(rounded)
    });
    let seconds = winrt_off.unwrap_or(chrono_off);
    if OFFSET.with(|o| o.get()).is_none() {
        log(&format!(
            "fuso: calendário do Windows {} min, chrono {} min; usando {} min",
            winrt_off.map(|o| (o / 60).to_string()).unwrap_or_else(|| "?".into()),
            chrono_off / 60,
            seconds / 60
        ));
    }
    let off = FixedOffset::east_opt(seconds).unwrap_or_else(|| FixedOffset::east_opt(0).expect("UTC"));
    OFFSET.with(|o| o.set(Some((off, Instant::now()))));
    off
}

/// Agora no fuso do aparelho.
fn now_local() -> DateTime<FixedOffset> {
    Utc::now().with_timezone(&local_offset())
}

fn local(stamp: i64) -> Option<DateTime<FixedOffset>> {
    local_offset().timestamp_opt(stamp, 0).single()
}

fn hour(stamp: i64) -> String {
    local(stamp).map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

/// Horário na lista: só a hora se for hoje, senão o dia.
fn list_time(stamp: i64) -> String {
    match local(stamp) {
        Some(t) if t.date_naive() == now_local().date_naive() => t.format("%H:%M").to_string(),
        Some(t) => t.format("%d/%m").to_string(),
        None => String::new(),
    }
}

fn day_label(stamp: i64) -> String {
    let Some(t) = local(stamp) else { return String::new() };
    let today = now_local().date_naive();
    match (today - t.date_naive()).num_days() {
        0 => "Hoje".into(),
        1 => "Ontem".into(),
        _ => format!("{:02}/{:02}/{}", t.day(), t.month(), t.year()),
    }
}

fn same_day(a: i64, b: i64) -> bool {
    matches!((local(a), local(b)), (Some(x), Some(y)) if x.date_naive() == y.date_naive())
}

// ---------------------------------------------------------------------------
// XAML dos itens (valores do modelo de Continuum em Layout/)
// ---------------------------------------------------------------------------

/// `group`: sala de grupo (ícone de pessoas no lugar das iniciais, como no modelo).
fn avatar_xaml(jid: &str, name: &str, dot: Option<&str>, group: bool) -> String {
    avatar_sized(jid, name, dot, group, 48)
}

/// Endereço `ms-appdata` de um arquivo dentro da pasta do app (LocalState),
/// que o XAML sabe abrir. `None` se o arquivo estiver fora dela.
fn local_uri(path: &std::path::Path) -> Option<String> {
    // ms-appdata:///local/ é a pasta LocalState (a pasta de dados do app fica
    // dentro dela, em LocalState\prose: visto no Lumia, sem o "prose/" a foto
    // não abria). O caminho relativo começa depois do componente LocalState.
    let comps: Vec<_> = path.components().collect();
    let at = comps.iter().position(|c| c.as_os_str().eq_ignore_ascii_case("LocalState"))?;
    let rel: std::path::PathBuf = comps[at + 1..].iter().collect();
    let parts: Vec<String> = rel
        .components()
        .map(|c| {
            c.as_os_str()
                .to_string_lossy()
                .chars()
                .map(|ch| match ch {
                    ' ' => "%20".to_string(),
                    '#' => "%23".to_string(),
                    '%' => "%25".to_string(),
                    '?' => "%3F".to_string(),
                    other => other.to_string(),
                })
                .collect()
        })
        .collect();
    Some(format!("ms-appdata:///local/{}", parts.join("/")))
}

/// Foto do contato, se o Prose tiver baixado.
fn contact_photo(jid: &str) -> Option<String> {
    let path = STATE.with(|s| s.borrow().contacts.iter().find(|c| c.jid == jid).and_then(|c| c.avatar.clone()))?;
    let uri = local_uri(&path);
    // Diagnóstico: uma vez por arquivo, o endereço que vai para o XAML.
    thread_local! {
        static LOGGED: RefCell<std::collections::HashSet<std::path::PathBuf>> = RefCell::new(Default::default());
    }
    if LOGGED.with(|l| l.borrow_mut().insert(path.clone())) {
        log(&format!("foto de {jid}: {} -> {:?} (pasta do app: {})", path.display(), uri, data_dir().display()));
    }
    uri
}

/// Avatar redondo: cor e iniciais (ou ícone de grupo) e, por cima, a foto
/// quando há; se a foto não abrir, ficam as iniciais. `dot`: cor da presença.
fn avatar_sized(jid: &str, name: &str, dot: Option<&str>, group: bool, size: u32) -> String {
    let dot = dot
        .map(|c| {
            format!(
                r##"<Ellipse Width="14" Height="14" Fill="{c}" Stroke="#0A0A0A" StrokeThickness="2"
                            HorizontalAlignment="Right" VerticalAlignment="Bottom"/>"##
            )
        })
        .unwrap_or_default();
    let photo = if group { room_info(jid).and_then(|r| r.avatar).and_then(|p| local_uri(&p)) } else { contact_photo(jid) }
        .map(|uri| {
            format!(
                r##"<Ellipse><Ellipse.Fill><ImageBrush ImageSource="{}" Stretch="UniformToFill"/></Ellipse.Fill></Ellipse>"##,
                escape(&uri)
            )
        })
        .unwrap_or_default();
    let margin = if size >= 48 { "0,0,12,0" } else { "0" };
    format!(
        r##"<Grid {XMLNS} Width="{size}" Height="{size}" Margin="{margin}">
             <Ellipse Fill="{color}"/>
             {center}
             {photo}
             {dot}
           </Grid>"##,
        color = avatar_color(jid),
        center = if group {
            format!(
                r##"<FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE716;" FontSize="{}" Foreground="White"
                        HorizontalAlignment="Center" VerticalAlignment="Center"/>"##,
                size * 22 / 48
            )
        } else {
            format!(
                r##"<TextBlock Text="{}" Foreground="White" FontSize="{}"
                        HorizontalAlignment="Center" VerticalAlignment="Center"/>"##,
                escape(&initials(name)),
                size * 18 / 48
            )
        },
    )
}

/// Anel de status em volta de um avatar, no lugar da bolinha: a cor da
/// presença por fora, uma fresta da cor do fundo (`gap`) e o avatar dentro.
/// Um contorno branco fino deixa o anel visível também sobre o vermelho do
/// topo. Offline: sem anel e o avatar apagado. `inner`: avatar de
/// `size - 8` px.
fn status_ring(inner: &str, size: u32, state: Option<&str>, gap: &str) -> String {
    status_ring_at(inner, size, state, gap, "0")
}

fn status_ring_at(inner: &str, size: u32, state: Option<&str>, gap: &str, margin: &str) -> String {
    let ring = match state {
        Some(s @ ("online" | "ausente" | "nao perturbe")) => format!(
            r##"<Ellipse Fill="#FFFFFF"/>
               <Ellipse Margin="1" Fill="{}"/>
               <Ellipse Margin="3" Fill="{gap}"/>"##,
            presence(s).1
        ),
        _ => String::new(),
    };
    let opacity = if matches!(state, Some("online" | "ausente" | "nao perturbe")) || state.is_none() { "1" } else { "0.55" };
    format!(
        r##"<Grid {XMLNS} Width="{size}" Height="{size}" Margin="{margin}">
             {ring}
             <Grid Margin="4" Opacity="{opacity}">{inner}</Grid>
           </Grid>"##
    )
}

/// Avatar das listas: anel de status nos contatos (sala sem anel), do
/// mesmo tamanho para tudo ficar alinhado.
fn list_avatar(jid: &str, name: &str, group: bool, state: Option<&str>) -> String {
    let inner = avatar_sized(jid, name, None, group, 44);
    let state = if group || !STATE.with(|s| s.borrow().online) { None } else { Some(state.unwrap_or("offline")) };
    status_ring_at(&inner, 52, state, "#000000", "0,0,12,0")
}

fn chat_item_xaml(jid: &str, conv: &Conversation) -> String {
    let name = display_name(jid);
    let (preview, time) = match conv.last_message() {
        Some(l) => {
            let who = match (&l.author, l.mine) {
                (_, true) => "Você: ".to_string(),
                (Some(a), false) => format!("{a}: "),
                (None, false) => String::new(),
            };
            (format!("{who}{}", summary(&l.body).replace('\n', " ")), list_time(l.stamp))
        }
        None => (String::new(), String::new()),
    };
    let state = contact_state(jid);
    let group = room_info(jid).is_some();
    let badge = if conv.unread > 0 {
        format!(
            r##"<Border Background="{RED}" CornerRadius="10" MinWidth="20" Height="20" HorizontalAlignment="Right"
                       Margin="0,4,0,0" Padding="6,0">
                 <TextBlock Text="{}" FontSize="12" Foreground="White" HorizontalAlignment="Center"
                            VerticalAlignment="Center"/>
               </Border>"##,
            conv.unread
        )
    } else {
        String::new()
    };
    format!(
        r##"<Grid {XMLNS} Padding="0,8">
             <Grid.ColumnDefinitions>
               <ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/>
             </Grid.ColumnDefinitions>
             {avatar}
             <StackPanel Grid.Column="1" VerticalAlignment="Center">
               <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{preview}" FontSize="13" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
             </StackPanel>
             <StackPanel Grid.Column="2" VerticalAlignment="Center" Margin="8,0,0,0">
               <TextBlock Text="{time}" FontSize="12" Foreground="#A0A0A0" HorizontalAlignment="Right"/>
               {badge}
             </StackPanel>
           </Grid>"##,
        avatar = list_avatar(jid, &name, group, if group { None } else { Some(state.as_deref().unwrap_or("offline")) }),
        name = escape(&name),
        preview = escape(&preview),
        time = escape(&time),
    )
}

fn contact_item_xaml(c: &ContactInfo) -> String {
    let name = display_name(&c.jid);
    let (label, _) = presence(&c.state);
    format!(
        r##"<Grid {XMLNS} Padding="0,8">
             <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
             {avatar}
             <StackPanel Grid.Column="1" VerticalAlignment="Center">
               <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{label}" FontSize="13" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
             </StackPanel>
           </Grid>"##,
        avatar = list_avatar(&c.jid, &name, false, Some(&c.state)),
        name = escape(&name),
    )
}

/// Segunda linha de uma sala: participantes (dentro), "fora" (salva) ou só o endereço (busca).
fn room_detail(r: &RoomInfo) -> String {
    let alerts = match room_alerts(&r.jid) {
        Alerts::All => " \u{2022} avisa tudo",
        Alerts::Mentions => "",
        Alerts::None => " \u{2022} sem avisos",
    };
    if r.joined {
        format!("{}{alerts} \u{2022} {}", members_label(r.members), r.jid)
    } else if r.saved {
        format!("fora da sala, toque para entrar \u{2022} {}", r.jid)
    } else {
        r.jid.clone()
    }
}

fn room_item_xaml(r: &RoomInfo) -> String {
    let name = display_name(&r.jid);
    format!(
        r##"<Grid {XMLNS} Padding="0,8">
             <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
             {avatar}
             <StackPanel Grid.Column="1" VerticalAlignment="Center">
               <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{detail}" FontSize="13" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
             </StackPanel>
           </Grid>"##,
        avatar = avatar_xaml(&r.jid, &name, None, true),
        name = escape(&name),
        detail = escape(&room_detail(r)),
    )
}

fn bubble_xaml(line: &Line, index: usize) -> String {
    bubble_xaml_with(line, index, None)
}

/// Mensagem que é só citação (`> trecho`), sem resposta escrita: é a que o
/// app manda antes de um GIF, figurinha, foto ou voz respondendo a alguém.
fn quote_only(line: &Line) -> Option<String> {
    if line.reply.is_some() || line.sticker {
        return None;
    }
    let (quote, rest) = split_quote(&line.body);
    quote.filter(|q| !q.trim().is_empty() && rest.trim().is_empty())
}

/// Balão de mídia: figurinha ou um endereço sozinho (foto, GIF, voz, arquivo).
fn is_media(line: &Line) -> bool {
    let body = line.body.trim();
    line.sticker
        || (!body.contains(char::is_whitespace)
            && (body.starts_with("aesgcm://") || body.starts_with("https://") || body.starts_with("http://")))
}

/// A citação que vai no topo do balão de mídia em `index`: a mensagem logo
/// antes é só citação, da mesma pessoa, até 2 min antes. Nos outros apps elas
/// continuam duas mensagens; aqui aparecem num balão só.
fn merged_quote(entries: &[Entry], index: usize) -> Option<String> {
    let Some(Entry::Message(line)) = entries.get(index) else { return None };
    let Some(Entry::Message(prev)) = index.checked_sub(1).and_then(|i| entries.get(i)) else { return None };
    if !is_media(line) || prev.mine != line.mine || prev.author != line.author || (line.stamp - prev.stamp).abs() > 120 {
        return None;
    }
    quote_only(prev)
}

/// O balão da posição `index`, juntando citação e mídia: a citação some (fica
/// um elemento vazio com o mesmo nome, para as posições não mudarem) e volta
/// no topo da mídia seguinte.
/// No lugar de uma mensagem cifrada que não veio para este aparelho.
const UNREADABLE_TEXT: &str = "\u{1F512} Mensagem cifrada que não abriu neste aparelho.";

fn entry_bubble(entries: &[Entry], index: usize) -> String {
    let Some(Entry::Message(line)) = entries.get(index) else { return String::new() };
    let swapped;
    let line = if line.body == session::OMEMO_UNREADABLE {
        swapped = Line { body: UNREADABLE_TEXT.into(), ..line.clone() };
        &swapped
    } else {
        line
    };
    // Correção ou reação na fila sem conexão: o balão já mostra, com o relógio.
    let overlaid;
    let line = match outqueue::has_changes().then(|| outqueue_here().overlay(line)).flatten() {
        Some(l) => {
            overlaid = l;
            &overlaid
        }
        None => line,
    };
    if merged_quote(entries, index + 1).is_some() {
        return format!(
            r##"<Border {XMLNS} x:Name="msg{index}" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" Visibility="Collapsed"/>"##
        );
    }
    bubble_xaml_with(line, index, merged_quote(entries, index).as_deref())
}

/// Bloco citado no topo do balão (resposta ou citação juntada).
fn quote_block_xaml(who: Option<String>, q: &str) -> String {
    let who = who.map(|w| format!(r##"<TextBlock Text="{}" FontSize="11" FontWeight="SemiBold" Foreground="#E0E0E0"/>"##, escape(&w))).unwrap_or_default();
    let text = match rich_inlines(q.trim()) {
        Some(inlines) => format!(r##"<TextBlock FontSize="12" Foreground="#C8C8C8" TextWrapping="Wrap" MaxLines="3">{inlines}</TextBlock>"##),
        None => format!(r##"<TextBlock Text="{}" FontSize="12" Foreground="#C8C8C8" TextWrapping="Wrap" MaxLines="3"/>"##, escape(q.trim())),
    };
    format!(
        r##"<Border BorderBrush="#9A9A9A" BorderThickness="2,0,0,0" Padding="6,0,0,0" Margin="0,0,0,4">
             <StackPanel>{who}{text}</StackPanel>
           </Border>"##
    )
}

fn bubble_xaml_with(line: &Line, index: usize, extra_quote: Option<&str>) -> String {
    if line.sticker {
        return sticker_bubble_xaml(line, index, extra_quote);
    }
    // Valores de Layout/ (balões da tela de chat): enviada à direita na cor de
    // destaque com o check; recebida à esquerda em cinza OLED; texto selecionável.
    let (align, background, time_color, margin) = if line.mine {
        ("Right", RED, "#E0E0E0", "48,4,0,4")
    } else {
        ("Left", "#1F1F1F", "#888888", "0,4,48,4")
    };
    let mut check = String::new();
    if line.encrypted {
        check.push_str(&format!(
            r##"<FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE72E;" FontSize="10" Foreground="{time_color}" Margin="4,0,0,0"/>"##
        ));
    }
    if line.mine {
        check.push_str(&ticks_xaml(line));
    }
    let edited = if line.edited {
        format!(r##"<TextBlock Text="editada · " FontSize="11" Foreground="{time_color}" FontStyle="Italic"/>"##)
    } else {
        String::new()
    };
    // Em salas, o apelido de quem escreveu, na cor dele.
    let author = line
        .author
        .as_deref()
        .map(|a| {
            format!(
                r##"<TextBlock Text="{}" FontSize="12" FontWeight="SemiBold" Foreground="{}" Margin="0,0,0,2"/>"##,
                escape(a),
                author_color(a)
            )
        })
        .unwrap_or_default();
    // Citação: resposta (XEP-0461) ou linhas "> " no começo (como o Gajim cita).
    let (quote, rest) = split_quote(&line.body);
    let quote = line
        .reply
        .as_ref()
        .map(|(who, text)| (Some(who.clone()), text.clone()))
        .or(quote.map(|q| (None, q)))
        .or(extra_quote.map(|q| (None, q.to_string())));
    let quote = quote
        .filter(|(_, q)| !q.trim().is_empty())
        .map(|(who, q)| quote_block_xaml(who, &q))
        .unwrap_or_default();
    let content = body_xaml(if line.reply.is_some() || !quote.is_empty() { rest } else { &line.body });
    let content = format!("{content}{}", link_preview_xaml(&line.body));
    let reactions = if line.reactions.is_empty() {
        String::new()
    } else {
        let chips: String = line
            .reactions
            .iter()
            .map(|(emoji, count, mine)| {
                let border = if *mine { "#E8566E" } else { "#5A5A5A" };
                format!(
                    r##"<Border BorderBrush="{border}" BorderThickness="1" CornerRadius="10" Padding="6,1" Margin="0,0,4,0">
                         <TextBlock Text="{} {count}" FontSize="12" Foreground="White"/>
                       </Border>"##,
                    escape(emoji)
                )
            })
            .collect();
        format!(r##"<StackPanel Orientation="Horizontal" Margin="0,6,0,0">{chips}</StackPanel>"##)
    };
    format!(
        r##"<Border {XMLNS} x:Name="msg{index}" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
                  HorizontalAlignment="{align}" Background="{background}" MaxWidth="320"
                  Padding="12,8,12,6" Margin="{margin}">
             <StackPanel>
               {author}
               {quote}
               {content}
               {reactions}
               <StackPanel Orientation="Horizontal" HorizontalAlignment="Right" Margin="0,4,0,0">
                 {edited}
                 <TextBlock Text="{time}" FontSize="11" Foreground="{time_color}"/>
                 {check}
               </StackPanel>
             </StackPanel>
           </Border>"##,
        time = hour(line.stamp),
    )
}

/// ✓ enviada, ✓✓ entregue no aparelho do contato, ✓✓ azul lida (XEP-0333).
fn ticks_xaml(line: &Line) -> String {
    if line.pending {
        // Na fila de envio sem conexão: relógio (Segoe MDL2 "Clock").
        return r##"<TextBlock Text="&#xE121;" FontFamily="Segoe MDL2 Assets" FontSize="11" Foreground="#FFFFFF" Margin="4,1,0,0"/>"##.to_string();
    }
    let (text, color) = if line.read {
        ("\u{2713}\u{2713}", "#7FD4FF")
    } else if line.delivered {
        ("\u{2713}\u{2713}", "#FFFFFF")
    } else {
        ("\u{2713}", "#FFFFFF")
    };
    format!(r##"<TextBlock Text="{text}" FontSize="11" FontWeight="Bold" Foreground="{color}" Margin="4,0,0,0"/>"##)
}

/// Figurinha (XEP-0449), como no isaCloud: sem balão, num quadrado de 128 px
/// com a imagem inteira dentro (GIF anima); hora e cadeado embaixo.
fn sticker_bubble_xaml(line: &Line, index: usize, extra_quote: Option<&str>) -> String {
    let (align, margin) = if line.mine { ("Right", "48,4,0,4") } else { ("Left", "0,4,48,4") };
    let quote = extra_quote.map(|q| quote_block_xaml(None, q)).unwrap_or_default();
    let author = line
        .author
        .as_deref()
        .map(|a| {
            format!(
                r##"<TextBlock Text="{}" FontSize="12" FontWeight="SemiBold" Foreground="{}" Margin="0,0,0,2"/>"##,
                escape(a),
                author_color(a)
            )
        })
        .unwrap_or_default();
    let lock = if line.encrypted {
        r##"<FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE72E;" FontSize="10" Foreground="#888888" Margin="4,0,0,0"/>"##
    } else {
        ""
    };
    let reactions: String = line
        .reactions
        .iter()
        .map(|(emoji, count, mine)| {
            let border = if *mine { "#E8566E" } else { "#5A5A5A" };
            format!(
                r##"<Border BorderBrush="{border}" BorderThickness="1" CornerRadius="10" Padding="6,1" Margin="0,0,4,0">
                     <TextBlock Text="{} {count}" FontSize="12" Foreground="White"/>
                   </Border>"##,
                escape(emoji)
            )
        })
        .collect();
    format!(
        r##"<Border {XMLNS} x:Name="msg{index}" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
                  HorizontalAlignment="{align}" Background="Transparent" Padding="0" Margin="{margin}">
             <StackPanel HorizontalAlignment="{align}">
               {author}
               {quote}
               {image}
               <StackPanel Orientation="Horizontal" Margin="0,2,0,0">{reactions}</StackPanel>
               <StackPanel Orientation="Horizontal" HorizontalAlignment="{align}" Margin="0,2,0,0">
                 <TextBlock Text="{time}" FontSize="11" Foreground="#888888"/>
                 {lock}
                 {ticks}
               </StackPanel>
             </StackPanel>
           </Border>"##,
        image = sticker_image_xaml(&line.body),
        time = hour(line.stamp),
        ticks = if line.mine { ticks_xaml(line) } else { String::new() },
    )
}

/// A imagem da figurinha. Endereço https: o próprio Image baixa. Cifrada
/// (aesgcm://): baixa e decifra como as fotos; com OMEMO o nome pode vir sem
/// extensão, e o tipo (PNG ou GIF) fica pelos bytes, que o Windows lê sozinho.
fn sticker_image_xaml(body: &str) -> String {
    let url = body.trim();
    let image = |src: &str| {
        format!(r##"<Image Source="{}" Width="128" Height="128" Stretch="Uniform" HorizontalAlignment="Left"/>"##, escape(src))
    };
    if !url.starts_with("aesgcm://") {
        return image(url);
    }
    let path = sticker_cache_path(url);
    if path.exists() {
        if let Some(uri) = local_uri(&path) {
            return image(&uri);
        }
    }
    let text = match media_state(url) {
        Some(Some(error)) => format!("\u{1F3AD} figurinha não abriu: {error}"),
        Some(None) => "\u{1F3AD} baixando figurinha...".to_string(),
        None => {
            start_media_download(url.to_string(), path);
            "\u{1F3AD} baixando figurinha...".to_string()
        }
    };
    format!(r##"<TextBlock Text="{}" TextWrapping="Wrap" Foreground="#C8C8C8" FontSize="13" Width="128"/>"##, escape(&text))
}

/// Áudio (mensagem de voz do Conversations e do Gajim é M4A).
const AUDIO_EXTS: [&str; 6] = ["m4a", "mp3", "aac", "ogg", "opus", "wav"];

/// Mensagem de voz: o tocador do Windows (tocar, pausar, avançar), compacto.
fn voice_xaml(source: &str, encrypted: bool) -> String {
    format!(
        r##"<StackPanel Width="270">
             <TextBlock Text="{title}" FontSize="13" Foreground="White" Margin="0,0,0,2"/>
             <MediaElement Source="{source}" AutoPlay="False" AreTransportControlsEnabled="True" Height="64" Width="270">
               <MediaElement.TransportControls>
                 <MediaTransportControls IsCompact="True" IsZoomButtonVisible="False" IsFullWindowButtonVisible="False"/>
               </MediaElement.TransportControls>
             </MediaElement>
           </StackPanel>"##,
        title = if encrypted { "\u{1F512} \u{1F3A4} Mensagem de voz" } else { "\u{1F3A4} Mensagem de voz" },
        source = escape(source),
    )
}

/// Onde fica a figurinha cifrada já decifrada (sem extensão conhecida, "png":
/// o Windows lê o tipo pelos bytes).
fn sticker_cache_path(url: &str) -> std::path::PathBuf {
    let address = url.split('#').next().unwrap_or(url);
    let ext = address.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let ext = if ["png", "gif", "webp", "jpg", "jpeg"].contains(&ext.as_str()) { ext } else { "png".to_string() };
    media_cache_path(url, &ext)
}

/// Separa as linhas "> " do começo (citação) do resto da mensagem.
fn split_quote(body: &str) -> (Option<String>, &str) {
    let mut quoted = Vec::new();
    let mut rest = body;
    while let Some(line) = rest.lines().next() {
        let Some(q) = line.strip_prefix("> ").or_else(|| line.strip_prefix('>')) else { break };
        quoted.push(q.to_string());
        rest = rest[line.len()..].strip_prefix('\n').unwrap_or(&rest[line.len()..]);
    }
    if quoted.is_empty() {
        (None, body)
    } else {
        (Some(quoted.join("\n").trim_end().to_string()), rest.trim_start_matches(['\n', '\r']))
    }
}

/// Corpo do balão: foto (endereço de imagem sozinho na mensagem, como o
/// Conversations e o Gajim mandam), arquivo, ou texto.
/// Pedaço de texto com os links tocáveis (abrem no navegador do Windows).
/// Só volta `Some` se houver link (a prévia de link usa isso como filtro).
fn linked_inlines(text: &str) -> Option<String> {
    let (out, linked, _) = text_inlines(text);
    linked.then_some(out)
}

/// Links e formatação (XEP-0393). Sem nenhum dos dois, volta `None` e quem
/// chamou usa o TextBlock simples de sempre.
fn rich_inlines(text: &str) -> Option<String> {
    let (out, linked, styled) = text_inlines(text);
    (linked || styled).then_some(out)
}

/// Fonte do `código`: com a Consolas sozinha o texto saía igual ao resto no
/// Lumia (parece que ela não vem no aparelho), por isso a Courier New de reserva.
const CODE_FONT: &str = "Consolas, Courier New";

/// Formatação do XEP-0393 numa linha: *negrito*, _itálico_, `código`.
/// Volta se alguma coisa foi formatada. O ~riscado~ fica como está: o
/// Windows 10 Mobile 1703 não tem TextDecorations (veio no 1709).
fn styled_runs(out: &mut String, line: &str) -> bool {
    let plain = |out: &mut String, t: &str| {
        if !t.is_empty() {
            out.push_str(&format!(r##"<Run Text="{}"/>"##, escape(t)));
        }
    };
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut styled = false;
    let mut from = 0; // byte onde começa o texto ainda não escrito
    let mut k = 0;
    while k < chars.len() {
        let (at, c) = chars[k];
        // Abre no começo ou depois de espaço (ou parêntese, aspas), seguido
        // de algo que não é espaço: "2*3*4" e "nome_de_arquivo" ficam como estão.
        let opens = matches!(c, '*' | '_' | '`')
            && (k == 0 || chars[k - 1].1.is_whitespace() || "([{\"'".contains(chars[k - 1].1))
            && chars.get(k + 1).is_some_and(|&(_, n)| !n.is_whitespace() && n != c);
        // Fecha no mesmo caractere, colado no texto, antes de espaço, pontuação ou do fim.
        let close = if opens {
            (k + 2..chars.len()).find(|&j| {
                chars[j].1 == c
                    && !chars[j - 1].1.is_whitespace()
                    && chars.get(j + 1).is_none_or(|&(_, n)| n.is_whitespace() || (n.is_ascii_punctuation() && n != c))
            })
        } else {
            None
        };
        let Some(j) = close else {
            k += 1;
            continue;
        };
        plain(out, &line[from..at]);
        let inner = escape(&line[at + c.len_utf8()..chars[j].0]);
        out.push_str(&match c {
            '*' => format!(r##"<Bold><Run Text="{inner}"/></Bold>"##),
            '_' => format!(r##"<Italic><Run Text="{inner}"/></Italic>"##),
            _ => format!(r##"<Run FontFamily="{CODE_FONT}" Text="{inner}"/>"##),
        });
        styled = true;
        from = chars[j].0 + c.len_utf8();
        k = j + 1;
    }
    plain(out, &line[from..]);
    styled
}

/// Texto do balão em Inlines do XAML: links, formatação e blocos de código
/// entre linhas ```. Volta (inlines, tem link, tem formatação).
fn text_inlines(text: &str) -> (String, bool, bool) {
    // Só endereços que o Uri do Windows aceita: um inválido derrubaria o
    // balão inteiro na leitura do XAML.
    let safe = |u: &str| u.len() > 10 && u.chars().all(|c| c.is_ascii_graphic() && !"\"<>\\^`{|}".contains(c));
    let mut styled = false;
    let mut block = false; // dentro de ``` … ```
    let mut pending_break = false; // quebra de linha ainda não escrita
    let mut swallow = false; // a quebra depois de uma linha ``` some com ela
    let mut run = |out: &mut String, part: &str| {
        for (i, piece) in part.split('\n').enumerate() {
            if i > 0 {
                if swallow {
                    swallow = false;
                } else {
                    pending_break = true;
                }
            }
            let line_start = i > 0 || out.is_empty();
            if line_start && piece.trim_start().starts_with("```") {
                block = !block;
                styled = true;
                swallow = true;
                continue;
            }
            if pending_break {
                out.push_str("<LineBreak/>");
                pending_break = false;
            }
            if piece.is_empty() {
                continue;
            }
            if block {
                out.push_str(&format!(r##"<Run FontFamily="{CODE_FONT}" Text="{}"/>"##, escape(piece)));
            } else {
                styled |= styled_runs(out, piece);
            }
        }
    };
    let mut out = String::new();
    let mut linked = false;
    let mut i = 0;
    while i < text.len() {
        let next = [text[i..].find("https://"), text[i..].find("http://")].into_iter().flatten().min();
        let Some(offset) = next else { break };
        let start = i + offset;
        let end = text[start..].find(char::is_whitespace).map_or(text.len(), |e| start + e);
        let url = text[start..end].trim_end_matches(['.', ',', ')', ']', '!', '?', ';', ':', '"', '\'']);
        let url_end = start + url.len();
        if safe(url) {
            run(&mut out, &text[i..start]);
            out.push_str(&format!(
                r##"<Hyperlink NavigateUri="{0}" Foreground="#8AB4F8"><Run Text="{0}"/></Hyperlink>"##,
                escape(url)
            ));
            linked = true;
        } else {
            run(&mut out, &text[i..url_end]);
        }
        i = url_end;
    }
    run(&mut out, &text[i..]);
    (out, linked, styled)
}

fn body_xaml(body: &str) -> String {
    let text = || match rich_inlines(body) {
        Some(inlines) => format!(r##"<TextBlock TextWrapping="Wrap" Foreground="White" FontSize="15">{inlines}</TextBlock>"##),
        None => format!(
            r##"<TextBlock Text="{}" TextWrapping="Wrap" Foreground="White" FontSize="15"/>"##,
            escape(body)
        ),
    };
    let url = body.trim();
    if url.contains(char::is_whitespace) {
        return text();
    }
    let file_name = |u: &str| {
        let path = u.split(['?', '#']).next().unwrap_or(u);
        let name = path.rsplit('/').next().unwrap_or(path);
        percent_decode(name)
    };
    if url.starts_with("aesgcm://") {
        return encrypted_media_xaml(url, &file_name(url));
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return text();
    }
    let name = file_name(url);
    let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    // Só o nome aparece; tocar abre o arquivo (navegador ou app do Windows).
    if AUDIO_EXTS.contains(&ext.as_str()) {
        return voice_xaml(url, false);
    }
    if ["jpg", "jpeg", "png", "gif", "webp", "bmp"].contains(&ext.as_str()) {
        format!(
            r##"<HyperlinkButton NavigateUri="{url}" Padding="0" HorizontalAlignment="Left">
                 <StackPanel>
                   <Image Source="{url}" MaxHeight="260" MaxWidth="296" Stretch="Uniform" HorizontalAlignment="Left"/>
                   <TextBlock Text="{name}" FontSize="11" Foreground="#B0B0B0" TextTrimming="CharacterEllipsis" Margin="0,4,0,0"/>
                 </StackPanel>
               </HyperlinkButton>"##,
            url = escape(url),
            name = escape(&name)
        )
    } else if !ext.is_empty() && ext.len() <= 5 && name.contains('.') {
        format!(
            r##"<HyperlinkButton NavigateUri="{url}" Padding="0" HorizontalAlignment="Left">
                 <StackPanel Orientation="Horizontal">
                   <FontIcon FontFamily="Segoe MDL2 Assets" Glyph="&#xE8A5;" FontSize="20" Foreground="White" Margin="0,0,8,0"/>
                   <TextBlock Text="{name}" Foreground="White" FontSize="15" TextWrapping="Wrap" VerticalAlignment="Center"/>
                 </StackPanel>
               </HyperlinkButton>"##,
            url = escape(url),
            name = escape(&name)
        )
    } else {
        text()
    }
}

/// Arquivo cifrado com OMEMO (aesgcm://, XEP-0454). Fotos são baixadas e
/// decifradas sozinhas (numa thread) e ficam em prose\Arquivos; enquanto
/// isso, o balão diz que está baixando. Outros arquivos cifrados ainda não
/// abrem aqui.
fn encrypted_media_xaml(url: &str, name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    let is_image = ["jpg", "jpeg", "png", "gif", "webp", "bmp"].contains(&ext.as_str());
    let is_audio = AUDIO_EXTS.contains(&ext.as_str());
    let line = |text: String| {
        format!(r##"<TextBlock Text="{}" TextWrapping="Wrap" Foreground="White" FontSize="15"/>"##, escape(&text))
    };
    if is_audio {
        let path = media_cache_path(url, &ext);
        if let Some(uri) = path.exists().then(|| local_uri(&path)).flatten() {
            return voice_xaml(&uri, true);
        }
        return match media_state(url) {
            Some(Some(error)) => line(format!("\u{1F3A4} mensagem de voz não abriu: {error}")),
            Some(None) => line("\u{1F3A4} baixando a mensagem de voz...".to_string()),
            None => {
                start_media_download(url.to_string(), path);
                line("\u{1F3A4} baixando a mensagem de voz...".to_string())
            }
        };
    }
    if !is_image {
        return line(format!("\u{1F512} {name}\n(arquivo cifrado: por enquanto, abra no Conversations ou no Gajim)"));
    }
    let path = media_cache_path(url, &ext);
    if path.exists() {
        if let Some(uri) = local_uri(&path) {
            return format!(
                r##"<StackPanel>
                     <Image Source="{}" MaxHeight="260" MaxWidth="296" Stretch="Uniform" HorizontalAlignment="Left"/>
                     <TextBlock Text="{}" FontSize="11" Foreground="#B0B0B0" TextTrimming="CharacterEllipsis" Margin="0,4,0,0"/>
                   </StackPanel>"##,
                escape(&uri),
                escape(&format!("\u{1F512} {name}"))
            );
        }
    }
    match media_state(url) {
        Some(Some(error)) => line(format!("\u{1F512} {name}\nnão abriu: {error}")),
        Some(None) => line(format!("\u{1F512} baixando {name}...")),
        None => {
            start_media_download(url.to_string(), path);
            line(format!("\u{1F512} baixando {name}..."))
        }
    }
}

/// Onde fica a foto decifrada (nome pelo endereço, sem a chave).
fn media_cache_path(url: &str, ext: &str) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.split('#').next().unwrap_or(url).hash(&mut hasher);
    data_dir().join("Arquivos").join(format!("{:016x}.{ext}", hasher.finish()))
}

/// Downloads de arquivos cifrados: endereço -> None (baixando) ou Some(erro).
static MEDIA: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Option<String>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));
/// Uma foto ficou pronta: o timer redesenha a conversa aberta.
static MEDIA_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn media_state(url: &str) -> Option<Option<String>> {
    MEDIA.lock().ok()?.get(url).cloned()
}

fn start_media_download(url: String, path: std::path::PathBuf) {
    if let Ok(mut m) = MEDIA.lock() {
        m.insert(url.clone(), None);
    }
    let _ = std::thread::Builder::new().name("arquivo".into()).spawn(move || {
        let result = (|| {
            let (address, fragment) = url.split_once('#').ok_or("endereço sem chave")?;
            let https = format!("https://{}", address.trim_start_matches("aesgcm://"));
            let data = upload::get(&https)?;
            let plain = upload::decrypt(fragment, &data)?;
            std::fs::create_dir_all(path.parent().ok_or("pasta")?).map_err(|e| e.to_string())?;
            std::fs::write(&path, &plain).map_err(|e| e.to_string())?;
            Ok::<usize, String>(plain.len())
        })();
        match result {
            Ok(n) => {
                log(&format!("arquivo cifrado aberto ({n} bytes)"));
                if let Ok(mut m) = MEDIA.lock() {
                    m.remove(&url);
                }
            }
            Err(e) => {
                log(&format!("arquivo cifrado: {e}"));
                if let Ok(mut m) = MEDIA.lock() {
                    m.insert(url.clone(), Some(e));
                }
            }
        }
        MEDIA_READY.store(true, std::sync::atomic::Ordering::SeqCst);
    });
}

/// Texto curto de uma mensagem para listas, avisos e bloco: foto ou arquivo
/// (endereço sozinho na mensagem) viram "Foto" / "nome do arquivo", sem o
/// endereço do servidor. Aceita "apelido: endereço" (avisos de sala da vigia).
pub(crate) fn summary(body: &str) -> String {
    if body == session::OMEMO_UNREADABLE {
        return "\u{1F512} Mensagem cifrada que não abriu".to_string();
    }
    if sticker::is_sticker_url(body) {
        return "\u{1F3AD} Figurinha".to_string();
    }
    fn media(text: &str) -> Option<String> {
        let url = text.trim();
        let encrypted = url.starts_with("aesgcm://");
        if url.contains(char::is_whitespace) || !(encrypted || url.starts_with("https://") || url.starts_with("http://")) {
            return None;
        }
        let path = url.split(['?', '#']).next().unwrap_or(url);
        let name = percent_decode(path.rsplit('/').next().unwrap_or(path));
        let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        let lock = if encrypted { "\u{1F512} " } else { "" };
        if AUDIO_EXTS.contains(&ext.as_str()) {
            return Some(format!("{lock}\u{1F3A4} Mensagem de voz"));
        }
        if ["jpg", "jpeg", "png", "gif", "webp", "bmp"].contains(&ext.as_str()) {
            Some(format!("{lock}\u{1F4F7} Foto"))
        } else if name.contains('.') && ext.len() <= 5 {
            Some(format!("{lock}\u{1F4CE} {name}"))
        } else {
            None
        }
    }
    if let Some(s) = media(body) {
        return s;
    }
    if let Some((author, rest)) = body.split_once(": ") {
        if let Some(s) = media(rest) {
            return format!("{author}: {s}");
        }
    }
    body.to_string()
}

/// "%20" e afins de volta para os caracteres (nome do arquivo no endereço).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn separator_xaml(text: &str) -> String {
    format!(
        r##"<TextBlock {XMLNS} Text="{}" FontSize="12" Foreground="#808080" HorizontalAlignment="Center"
                      TextWrapping="Wrap" TextAlignment="Center" Margin="0,8,0,4"/>"##,
        escape(text)
    )
}

/// Itens para mostrar uma conversa, com o dia entre mensagens de dias diferentes.
/// Quantas mensagens desenhar ao abrir uma conversa (cada balão é montado
/// pelo XAML, que é lento no Lumia; as mais antigas ficam no histórico).
const SHOWN_ENTRIES: usize = 60;

fn conversation_xaml(conv: &Conversation) -> Vec<String> {
    let filter = SEARCH_TEXT.with(|f| f.borrow().clone());
    if !filter.is_empty() {
        return search_results_xaml(conv, &filter);
    }
    let mut items = Vec::new();
    let mut last: Option<i64> = None;
    let skip = conv.entries.len().saturating_sub(SHOWN_ENTRIES);
    for (index, entry) in conv.entries.iter().enumerate().skip(skip) {
        match entry {
            Entry::Message(line) => {
                if last.is_none_or(|prev| !same_day(prev, line.stamp)) {
                    items.push(separator_xaml(&day_label(line.stamp)));
                }
                last = Some(line.stamp);
                items.push(entry_bubble(&conv.entries, index));
            }
            Entry::Notice(text) => items.push(separator_xaml(text)),
        }
    }
    items
}

// ---------------------------------------------------------------------------
// Tela de login
// ---------------------------------------------------------------------------

/// Servidor manual guardado (sem segredo nenhum): "host:porta" num arquivo.
fn server_file() -> std::path::PathBuf {
    data_dir().join("servidor.txt")
}

pub(crate) fn load_server() -> connector::Server {
    let text = std::fs::read_to_string(server_file()).ok()?;
    let (host, port) = text.trim().rsplit_once(':')?;
    Some((host.to_string(), port.parse().ok()?))
}

fn save_server(server: &connector::Server) {
    let path = server_file();
    let result = match server {
        Some((host, port)) => {
            std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(&path, format!("{host}:{port}")))
        }
        None => std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(e) = result {
        log(&format!("servidor.txt: {e}"));
    }
}

/// Mostra a tela de login, com uma mensagem de erro opcional.
fn show_login(error: Option<&str>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.logging_in = false;
        let last_user = s.account.as_ref().map(|a| a.user.clone());
        let Some(ui) = s.ui.as_ref() else { return };
        let l = &ui.login;
        let _ = xaml::set_visible(&ui.main_view, false);
        let _ = xaml::set_visible(&l.view, true);
        let _ = xaml::set_visible(&l.progress, false);
        let _ = xaml::set_enabled(&l.connect, true);
        let _ = xaml::set_content_text(&l.connect, "Conectar");
        if let Some(user) = last_user {
            if xaml::text_box_text(&l.jid).unwrap_or_default().is_empty() {
                let _ = xaml::set_text_box_text(&l.jid, &user);
            }
        }
        let _ = xaml::set_text_block_text(&l.error, error.unwrap_or(""));
        let _ = xaml::set_visible(&l.error, error.is_some());
        let _ = xaml::set_visible(&l.cancel, ADDING.with(|a| a.get()).is_some());
    });
}

fn show_main() {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_password_box_text(&ui.login.password, "");
            let _ = xaml::set_visible(&ui.login.view, false);
            let _ = xaml::set_visible(&ui.main_view, true);
        }
    });
    show_lists();
}

fn toggle_advanced() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.advanced_open = !s.advanced_open;
        let open = s.advanced_open;
        if let Some(ui) = s.ui.as_ref() {
            let _ = xaml::set_visible(&ui.login.advanced, open);
            let label = if open { "Ocultar opções avançadas \u{2303}" } else { "Opções avançadas de servidor \u{2304}" };
            let _ = xaml::set_content_text(&ui.login.advanced_toggle, label);
        }
    });
}

/// Botão "Conectar".
fn on_login() {
    let fields = STATE.with(|s| {
        let s = s.borrow();
        let l = &s.ui.as_ref()?.login;
        Some((
            xaml::text_box_text(&l.jid).unwrap_or_default(),
            xaml::password_box_text(&l.password).unwrap_or_default(),
            xaml::text_box_text(&l.host).unwrap_or_default(),
            xaml::text_box_text(&l.port).unwrap_or_default(),
            s.advanced_open,
        ))
    });
    let Some((jid, password, host, port, advanced)) = fields else { return };
    let user = bare(jid.trim()).to_lowercase();
    if !user.contains('@') || user.starts_with('@') || user.ends_with('@') {
        show_login(Some("Use o endereço completo, ex.: voce@xmpp.social.br"));
        return;
    }
    if password.is_empty() {
        show_login(Some("Digite a senha."));
        return;
    }
    let password = prep_password(&password);
    if accounts::slot_of(&user).is_some_and(|n| n != accounts::active()) {
        show_login(Some("Essa conta já está neste aparelho: troque para ela em \"Minha conta\"."));
        return;
    }
    let host = host.trim().to_lowercase();
    let server = if advanced && !host.is_empty() {
        match port.trim().parse::<u16>() {
            Ok(p) if p > 0 => Some((host, p)),
            _ => {
                show_login(Some("Porta inválida (normalmente 5222)."));
                return;
            }
        }
    } else {
        None
    };

    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.logging_in = true;
        if let Some(ui) = s.ui.as_ref() {
            let l = &ui.login;
            let _ = xaml::set_visible(&l.error, false);
            let _ = xaml::set_visible(&l.progress, true);
            let _ = xaml::set_enabled(&l.connect, false);
            let _ = xaml::set_content_text(&l.connect, "Conectando...");
        }
    });
    connect(Account { user, password, server });
}

/// Senha como o servidor espera no SCRAM: SASLprep (RFC 4013), como o Gajim
/// e o próprio servidor fazem. O tokio-xmpp não faz ("TODO: SASLprep"), e uma
/// senha com acento ou espaço especial vira outra conta no SCRAM. Vale para
/// login, cofre e vigia, porque o cofre guarda a senha já preparada.
/// O log diz só o formato, nunca a senha.
fn prep_password(raw: &str) -> String {
    let prepped = match stringprep::saslprep(raw) {
        Ok(p) => p.into_owned(),
        Err(_) => {
            log("senha: caractere que o SASLprep proíbe; vai como digitada");
            raw.to_string()
        }
    };
    log(&password_shape(raw, &prepped));
    prepped
}

fn password_shape(raw: &str, prepped: &str) -> String {
    let edges = raw.starts_with(char::is_whitespace) || raw.ends_with(char::is_whitespace);
    format!(
        "senha digitada: {} caracteres, {} fora do ASCII, espaço nas pontas: {}, SASLprep mudou: {}",
        raw.chars().count(),
        raw.chars().filter(|c| !c.is_ascii()).count(),
        if edges { "sim" } else { "não" },
        if raw == prepped { "não" } else { "sim" },
    )
}

// ---------------------------------------------------------------------------
// Conexão
// ---------------------------------------------------------------------------

fn connect(account: Account) {
    set_status(&format!("Conectando como {}...", account.user));
    let _ = std::fs::create_dir_all(data_dir());
    let session = ProseSession::start(
        account.user.clone(),
        account.password.clone(),
        data_dir(),
        account.server.clone(),
    );
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.account = Some(account);
        s.online = false;
        APP_ONLINE.store(false, std::sync::atomic::Ordering::SeqCst);
        s.reconnect_at = None;
        s.session = Some(session);
    });
    show_queue();
}

/// Sai da conta: desconecta, apaga do cofre e volta para o login.
fn logout(message: Option<&str>) {
    let old_session = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.online = false;
        APP_ONLINE.store(false, std::sync::atomic::Ordering::SeqCst);
        s.paused = false;
        s.reconnect_at = None;
        s.contacts.clear();
        s.rooms.clear();
        s.room_results.clear();
        s.conversations.clear();
        s.pending_subscriptions.clear();
        s.open = None;
        s.session.take()
    });
    drop(old_session); // sai de forma educada (fora do borrow do estado)
    ADDING.with(|a| a.set(None));
    let slot = accounts::active();
    let _ = PasswordVault::open().and_then(|v| v.remove_all(&accounts::vault_resource(slot)));
    save_server(&None);
    vigia::stop();
    let gone = accounts::jid_of(slot);
    accounts::remove(slot);
    if slot > 1 {
        // A pasta da conta (o Prose pode ainda estar fechando o banco: o que
        // sobrar sai quando a vaga for usada de novo).
        let _ = std::fs::remove_dir_all(accounts::slot_dir(slot));
    }
    // Sobrou outra conta: vai para ela em vez da tela de login.
    if let Some((next, _)) = accounts::list().into_iter().find(|(n, _)| vault_load(*n).is_some()) {
        reset_account_state();
        switch_account(next);
        if let (Some(jid), Some(_)) = (gone, message) {
            set_status(&format!("Você saiu de {jid}."));
        }
        return;
    }
    if let Err(e) = notify::clear_tile() {
        log(&format!("live tile: {e}"));
    }
    show_request();
    refresh_lists();
    show_login(message);
}

/// Senha da conta da vaga, do cofre do Windows.
fn vault_load(slot: u32) -> Option<(String, String)> {
    match PasswordVault::open().and_then(|v| v.load(&accounts::vault_resource(slot))) {
        Ok(c) => c,
        Err(e) => {
            log(&format!("cofre ({slot}): {e}"));
            None
        }
    }
}

thread_local! {
    /// Adicionando conta: a vaga da conta de antes (para "voltar").
    static ADDING: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Desliga a conta da tela e esquece tudo dela na memória (a vigia dela
/// continua). A tela volta às listas vazias.
fn reset_account_state() {
    forget_accepted();
    let old_session = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ui = s.ui.take();
        let advanced_open = s.advanced_open;
        let session = s.session.take();
        *s = State { ui, advanced_open, ..State::default() };
        session
    });
    APP_ONLINE.store(false, std::sync::atomic::Ordering::SeqCst);
    RECONNECT_FAILS.store(0, std::sync::atomic::Ordering::SeqCst);
    drop(old_session);
    TYPING.with(|t| t.borrow_mut().clear());
    REPLY.with(|r| *r.borrow_mut() = None);
    EDITING.with(|e| *e.borrow_mut() = None);
    READ_SENT.with(|r| r.borrow_mut().clear());
    // Campos do painel da conta: a próxima preenche com os dela.
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.account_name_edit, "");
            let _ = xaml::set_text_box_text(&ui.account_status_text, "");
        }
    });
    show_lists();
}

/// Põe a conta da vaga na tela (a senha vem do cofre).
fn switch_account(slot: u32) {
    let Some((user, password)) = vault_load(slot) else {
        return set_status("A senha dessa conta não está no cofre: saia dela e entre de novo.");
    };
    log(&format!("conta na tela: vaga {slot}"));
    reset_account_state();
    recheck_layout();
    accounts::set_active(slot);
    show_main();
    connect(Account { user, password, server: load_server() });
}

/// Toque numa conta da lista em "Minha conta".
fn on_account_slot(index: usize) {
    let Some((slot, _)) = accounts::list().get(index).cloned() else { return };
    if slot == accounts::active() {
        return;
    }
    switch_account(slot);
}

/// "Adicionar outra conta": a tela de login, numa vaga nova.
fn on_add_account() {
    if !multi_account_allowed() {
        return;
    }
    let Some(slot) = accounts::free_slot() else {
        return set_status(&format!("O limite é de {} contas neste aparelho.", accounts::LIMIT));
    };
    let from = accounts::active();
    reset_account_state();
    if slot > 1 {
        // Restos de uma conta que saiu desta vaga.
        let _ = std::fs::remove_dir_all(accounts::slot_dir(slot));
    }
    ADDING.with(|a| a.set(Some(from)));
    accounts::set_active(slot);
    // A conta nova começa do zero: o servidor manual da conta de antes não
    // vale para ela (senão o login vai para o servidor errado e é recusado).
    let advanced_open = STATE.with(|s| {
        let s = s.borrow();
        if let Some(ui) = s.ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.login.jid, "");
            let _ = xaml::set_password_box_text(&ui.login.password, "");
            let _ = xaml::set_text_box_text(&ui.login.host, "");
            let _ = xaml::set_text_box_text(&ui.login.port, "5222");
        }
        s.advanced_open
    });
    if advanced_open {
        toggle_advanced();
    }
    show_login(None);
}

/// "Voltar para a conta de antes" (ou o botão voltar) na tela de login.
fn cancel_add_account() {
    let Some(from) = ADDING.with(|a| a.take()) else { return };
    switch_account(from);
}

/// Lista de contas do painel "Minha conta".
fn refresh_account_list() {
    let list = accounts::list();
    let active = accounts::active();
    let labels: Vec<String> = list
        .iter()
        .map(|(slot, jid)| {
            if *slot == active {
                format!("\u{25CF} {jid}\nNa tela agora")
            } else {
                let unread = accounts::with_slot(*slot, vigia::unread_total);
                let extra = if unread > 0 { format!(" ({unread} nova(s))") } else { String::new() };
                format!("{jid}{extra}\nToque para trocar")
            }
        })
        .collect();
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            for (i, button) in ui.account_slots.iter().enumerate() {
                match labels.get(i) {
                    Some(text) => {
                        let _ = xaml::set_content_text(button, text);
                        let _ = xaml::set_visible(button, true);
                    }
                    None => {
                        let _ = xaml::set_visible(button, false);
                    }
                }
            }
            let multi = multi_account_allowed();
            // Pouca memória: sem várias contas. Se já havia mais de uma salva,
            // a lista continua (para trocar ou sair), sem o botão de adicionar.
            let _ = xaml::set_visible(&ui.accounts_section, multi || list.len() > 1);
            let _ = xaml::set_visible(&ui.account_add, multi && accounts::has_room(list.len()));
            if !multi {
                let _ = xaml::set_text_block_text(
                    &ui.accounts_hint,
                    "Este aparelho tem menos de 1 GB de memória: só a conta na tela avisa de mensagens novas, e não dá para adicionar outra conta.",
                );
            }
        }
    });
}

/// Memória mínima para várias contas: um aparelho de 1 GB informa um pouco
/// menos que 1024 MB; um de 512 MB, menos de 500.
const MULTI_ACCOUNT_MIN_MB: u64 = 700;

/// Várias contas só com 1 GB de RAM ou mais: cada conta tem a sua vigia
/// (a sessão do Prose é só a da conta na tela), e 512 MB é pouco para isso.
/// Se o Windows não informar a memória, deixa (o 640 XL tem 1 GB).
pub(crate) fn multi_account_allowed() -> bool {
    static ALLOWED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALLOWED.get_or_init(|| match winrt::total_memory_mb() {
        Some(mb) => {
            let ok = mb >= MULTI_ACCOUNT_MIN_MB;
            log(&format!("memória do aparelho: {mb} MB (várias contas: {})", if ok { "sim" } else { "não" }));
            ok
        }
        None => {
            log("memória do aparelho: o Windows não informou (várias contas: sim)");
            true
        }
    })
}

fn needs_login() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        s.account.is_none() && s.session.is_none()
    })
}

fn with_session(f: impl FnOnce(&ProseSession) -> bool) -> bool {
    STATE.with(|s| s.borrow().session.as_ref().is_some_and(f))
}

/// A janela do app está na tela? Guardado para o processo inteiro: a vigia é
/// acordada pelo Windows em outra thread, onde a janela e o estado da tela não
/// aparecem (visto no Lumia: com isso as duas avisavam a mesma mensagem).
static APP_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// App na tela: quem avisa mensagem nova é o Prose; fora da tela, a vigia.
pub(crate) fn app_visible() -> bool {
    APP_VISIBLE.load(std::sync::atomic::Ordering::SeqCst)
}

/// A conexão principal (Prose) está de pé? Também para a vigia, em outra thread.
static APP_ONLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// O app cuida dos avisos só se estiver na tela **e** conectado. Com a tela
/// bloqueada o Lumia continua dizendo que a janela está visível; a conexão
/// principal fica sem rede e, antes, a vigia deixava o aviso para o app e
/// ninguém avisava (visto no log de 21/11: horas sem conexão principal).
pub(crate) fn app_handles_alerts() -> bool {
    app_visible() && APP_ONLINE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Margens da tela de acordo com a área visível de agora (barra de navegação).
fn recheck_layout() {
    if let Some(bottom) = xaml::recheck_visible_area() {
        log(&format!("tela: margens ajustadas à área visível (embaixo {bottom:.0})"));
    }
}

/// O app apareceu ou sumiu da tela (evento da janela ou o timer).
fn visibility_changed(visible: bool) {
    let was_visible = APP_VISIBLE.swap(visible, std::sync::atomic::Ordering::SeqCst);
    if visible && !was_visible {
        // Voltou para a tela: o que a vigia contou fora da tela vira não lida
        // nas conversas (zera ao abrir cada conversa, como no app aberto).
        merge_vigia_unread();
        resume_when_visible();
    } else if !visible && was_visible {
        pause_when_hidden();
    }
}

/// A janela foi ativada (voltou para o app, desbloqueou o celular) ou desativada.
/// O Lumia diz que o app continua visível com a tela bloqueada, então a
/// conexão principal fica tentando com a rede bloqueada e a espera cresce até
/// 10 min. Ao voltar, ela tenta na hora (visto no log de 22 a 25/11: as
/// mensagens só chegavam quando o app era aberto de novo).
fn on_window_activated(active: bool) {
    if !active {
        return;
    }
    recheck_layout();
    let waiting = STATE.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return false };
        if s.paused || s.session.is_some() || s.account.is_none() {
            return false;
        }
        match s.reconnect_at {
            Some(at) if at > Instant::now() => {
                s.reconnect_at = Some(Instant::now());
                true
            }
            _ => false,
        }
    });
    if waiting {
        log("app ativado com a conexão caída: tentando agora");
    }
}

fn on_tick(_args: Ptr) {
    // O evento de visibilidade da janela é o principal; o timer confere também.
    visibility_changed(xaml::window_visible());
    poll_filter();
    poll_forward();
    poll_sticker_saves();
    poll_gifs();
    poll_recording();
    poll_compose();
    poll_search();
    poll_mentions();
    poll_sticker_pick();
    poll_photo_pick();
    poll_composing();
    poll_lists();
    poll_scroll_date();
    poll_launch_argument();
    if MEDIA_READY.swap(false, std::sync::atomic::Ordering::SeqCst) && open_peer().is_some() {
        render_conversation();
    }
    loop {
        let event = STATE.with(|s| s.borrow().session.as_ref().and_then(ProseSession::try_event));
        let Some(event) = event else { break };
        handle_event(event);
    }
    // Conexão principal retomando a sessão (sem socket): quem avisa é a vigia.
    STATE.with(|s| {
        let s = s.borrow();
        if let (false, Some(session)) = (s.paused, &s.session) {
            let live = s.online && session.link_live();
            let was = APP_ONLINE.swap(live, std::sync::atomic::Ordering::SeqCst);
            if live && !was {
                LINK_BACK.with(|b| b.set(true));
            }
        }
    });
    // A sessão voltou sem passar pelo Online (retomada XEP-0198): a fila sai agora.
    if LINK_BACK.with(|b| b.replace(false)) {
        flush_queue();
    }

    let retry = STATE.with(|s| {
        let s = s.borrow();
        if s.paused {
            return None;
        }
        // A vigia acordou agora há pouco: a rede está liberada, tenta já.
        let window = s.session.is_none() && s.reconnect_at.is_some() && NETWORK_WINDOW.swap(false, std::sync::atomic::Ordering::SeqCst);
        match (&s.session, s.reconnect_at, &s.account) {
            (None, Some(at), Some(acc)) if window || Instant::now() >= at => Some(acc.clone()),
            _ => None,
        }
    });
    if let Some(account) = retry {
        connect(account);
    }
}

fn handle_event(event: Event) {
    log(&format!("evento: {}", format!("{event:?}").split(['(', '{', ' ']).next().unwrap_or("?")));
    match event {
        Event::Online { jid } => {
            let first_login = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.online = true;
                APP_ONLINE.store(true, std::sync::atomic::Ordering::SeqCst);
                RECONNECT_FAILS.store(0, std::sync::atomic::Ordering::SeqCst);
                s.own_jid = jid;
                let first = s.logging_in;
                s.logging_in = false;
                first.then(|| s.account.clone()).flatten()
            });
            // Entrou pela tela de login: só agora (senha certa) a conta vai para o cofre.
            if let Some(account) = first_login {
                let vault = accounts::vault_resource(accounts::active());
                if let Err(e) = PasswordVault::open().and_then(|v| v.save(&vault, &account.user, &account.password)) {
                    log(&format!("nao consegui guardar no cofre: {e}"));
                }
                save_server(&account.server);
                ADDING.with(|a| a.set(None));
                show_main();
            }
            // Lista de contas (também guarda a conta de antes das várias contas).
            if let Some(user) = STATE.with(|s| s.borrow().account.as_ref().map(|a| a.user.clone())) {
                if accounts::jid_of(accounts::active()).as_deref() != Some(user.to_lowercase().as_str()) {
                    accounts::save(accounts::active(), &user);
                }
            }
            // Vigia: mensagens com o app fechado (se as notificações estiverem ligadas).
            let account = STATE.with(|s| s.borrow().account.clone());
            if let (Some(a), true) = (account, load_setting("notify", true)) {
                vigia::start(a.user, a.password, a.server);
            }
            // E a das outras contas, que avisam fora da tela.
            vigia::start_others();
            merge_vigia_unread();
            refresh_status();
            flush_queue();
        }
        Event::Contacts(list) => {
            vigia::save_names(&list);
            STATE.with(|s| s.borrow_mut().contacts = list);
            save_known();
            refresh_lists();
            refresh_chat_header();
            refresh_status();
        }
        Event::History { peer, messages } => {
            // Depois de uma reconexão o histórico vem de novo. Antes ele era
            // ignorado, e o que chegou com a conexão principal caída (só a
            // vigia avisou) nunca entrava na conversa aberta. Agora entra o que
            // ainda não está nela, na ordem do servidor.
            let loaded = STATE.with(|s| s.borrow().conversations.get(&peer).is_some_and(|c| c.history_loaded));
            if loaded {
                let missing: Vec<Line> = STATE.with(|s| {
                    let s = s.borrow();
                    let Some(conv) = s.conversations.get(&peer) else { return Vec::new() };
                    let last = conv.last_message().map_or(i64::MIN, |l| l.stamp);
                    messages
                        .into_iter()
                        .filter(|m| !m.id.is_empty() && m.stamp >= last - 600)
                        .filter(|m| !conv.entries.iter().any(|e| matches!(e, Entry::Message(old) if old.id == m.id)))
                        .collect()
                });
                if !missing.is_empty() {
                    log(&format!(
                        "histórico: {} mensagem(ns) que chegaram sem a conexão principal, {} nossa(s), a última há {} s ({})",
                        missing.len(),
                        missing.iter().filter(|m| m.mine).count(),
                        Utc::now().timestamp() - missing.iter().map(|m| m.stamp).max().unwrap_or_default(),
                        if room_info(&peer).is_some() { format!("sala {peer}") } else { format!("conversa com {peer}") }
                    ));
                }
                for line in missing {
                    let incoming = !line.mine;
                    add_message(&peer, line, incoming);
                }
                return;
            }
            let changed = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let conv = s.conversations.entry(peer.clone()).or_default();
                if conv.history_loaded || messages.is_empty() {
                    return false;
                }
                conv.history_loaded = true;
                let mut all: Vec<Entry> = messages.into_iter().map(Entry::Message).collect();
                all.append(&mut conv.entries);
                conv.entries = all;
                true
            });
            if changed {
                if open_peer().as_deref() == Some(peer.as_str()) {
                    render_conversation();
                }
                save_known();
                refresh_lists();
            }
        }
        Event::Rooms(list) => {
            let joined = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.rooms = list;
                let pending = s.joining.clone().filter(|j| s.rooms.iter().any(|r| &r.jid == j && r.joined));
                if pending.is_some() {
                    s.joining = None;
                }
                pending
            });
            refresh_lists();
            save_vigia_rooms();
            refresh_participants();
            match joined {
                Some(jid) => {
                    show_room_results(None);
                    open_conversation(&jid);
                }
                None => refresh_chat_header(),
            }
        }
        Event::RoomSearch { place, rooms } => {
            let title = if rooms.is_empty() {
                format!("Nenhuma sala pública em {place}.")
            } else {
                format!("{} sala(s) em {place}. Toque para entrar:", rooms.len())
            };
            show_room_results(Some((title, rooms)));
        }
        Event::Message { peer, line } => {
            let peer = bare(&peer).to_string();
            let read_now = !line.mine && !line.id.is_empty() && open_peer().as_deref() == Some(peer.as_str()) && xaml::window_visible();
            let id = line.id.clone();
            add_message(&peer, line, true);
            if read_now {
                send_read(&peer, &id);
            }
        }
        Event::Sent { to, line } => {
            if outqueue_here().confirm_text(&to, &line.body) {
                log("fila de envio: mensagem registrada pelo Prose, saiu da fila");
            }
            add_message(&to, line, false)
        }
        Event::SubscriptionRequest { from } => {
            let new = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let new = !s.pending_subscriptions.contains(&from);
                if new {
                    s.pending_subscriptions.push(from.clone());
                }
                new
            });
            if new {
                show_request();
            }
        }
        Event::Blocked(list) => {
            STATE.with(|s| s.borrow_mut().blocked = list);
            if let Some(peer) = open_peer() {
                show_info_actions(Some(&peer));
            }
            if SETTINGS_OPEN.with(|o| o.get()) {
                show_settings();
            }
            refresh_lists();
        }
        Event::Notice(text) => {
            if outqueue_here().confirm_file(&text) {
                log("fila de envio: anexo enviado, saiu da fila");
            } else if text == "figurinha enviada" && outqueue_here().confirm_sticker() {
                log("fila de envio: figurinha enviada, saiu da fila");
            }
            notice(&text)
        }
        Event::Encryption(states) => {
            STATE.with(|s| s.borrow_mut().encrypted.extend(states));
            refresh_chat_header();
        }
        Event::Account(view) => {
            vigia::set_status(&view.availability);
            vigia::set_status_text(&status_text());
            STATE.with(|s| s.borrow_mut().account_view = Some(view));
            if ACCOUNT_OPEN.with(|o| o.get()) {
                refresh_account_panel();
            }
        }
        Event::OmemoDevice { fingerprint, devices } => {
            log(&format!("OMEMO: este aparelho tem a impressão digital {fingerprint} ({devices} aparelho(s) na conta)"));
            STATE.with(|s| s.borrow_mut().omemo_device = Some((fingerprint, devices)));
        }
        Event::Updated { peer, line } => {
            if outqueue_here().confirm_update(&line) > 0 {
                log("fila de envio: correção ou reação confirmada pelo Prose, saiu da fila");
            }
            // Só o balão que mudou é trocado (antes a conversa inteira era
            // redesenhada a cada reação e voltava para o fim).
            let changed = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let conv = s.conversations.get_mut(&peer)?;
                let index = conv.entries.iter().rposition(|e| matches!(e, Entry::Message(l) if l.id == line.id))?;
                conv.entries[index] = Entry::Message(line);
                Some((index, entry_bubble(&conv.entries, index)))
            });
            if let (Some((index, item)), true) = (changed, open_peer().as_deref() == Some(peer.as_str())) {
                let replaced = STATE.with(|s| {
                    s.borrow().ui.as_ref().map(|ui| xaml::replace_named_element(&ui.messages, &format!("msg{index}"), &item))
                });
                if let Some(Err(e)) = replaced {
                    log(&format!("balão: {e}"));
                }
            }
        }
        Event::Deleted { peer, ids } => {
            STATE.with(|s| {
                if let Some(conv) = s.borrow_mut().conversations.get_mut(&peer) {
                    conv.entries.retain(|e| !matches!(e, Entry::Message(l) if ids.contains(&l.id)));
                }
            });
            if open_peer().as_deref() == Some(peer.as_str()) {
                render_conversation();
            }
            refresh_lists();
        }
        Event::Typing { peer, names } => {
            TYPING.with(|t| {
                let mut t = t.borrow_mut();
                if names.is_empty() {
                    t.remove(&peer);
                } else {
                    t.insert(peer.clone(), names);
                }
            });
            if open_peer().as_deref() == Some(peer.as_str()) {
                refresh_chat_header();
            }
        }
        Event::PeerDevices { peer, devices } => {
            if open_peer().as_deref() == Some(peer.as_str()) && PARTICIPANTS_OPEN.with(|o| o.get()) && !INFO_OPEN.with(|i| i.get()) {
                show_peer_devices(&peer, &devices);
            }
        }
        Event::RoomNotice(text) => {
            log(&text);
            STATE.with(|s| s.borrow_mut().joining = None);
            rooms_message(&text);
        }
        Event::Offline { reason, auth_failed } => {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.session = None;
                s.online = false;
        APP_ONLINE.store(false, std::sync::atomic::Ordering::SeqCst);
            });
            let (tried, logging_in) = STATE.with(|s| {
                let s = s.borrow();
                (s.account.as_ref().map(|a| a.user.clone()).unwrap_or_default(), s.logging_in)
            });
            log(&format!("desconectado [{tried}]: {reason}"));
            // Fila de envio: o entregue há pouco vai de novo na próxima conexão.
            let settled = outqueue_here().connection_lost();
            if settled > 0 {
                log(&format!("fila de envio: {settled} item(ns) entregue(s) há mais de 30 s contam como enviados"));
            }
            show_queue();
            if logging_in {
                // Primeira tentativa, pela tela de login: mostra o erro lá.
                // E esquece a conta tentada: voltar ao app não pode tentar de
                // novo sozinho com a mesma senha (servidor público bloqueia).
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.account = None;
                    s.paused = false;
                    s.reconnect_at = None;
                });
                let message = if auth_failed {
                    "Endereço ou senha incorretos.".to_string()
                } else {
                    format!("Não foi possível conectar: {reason}")
                };
                show_login(Some(&message));
            } else if auth_failed {
                logout(Some("A senha guardada foi recusada pelo servidor. Entre de novo."));
            } else if reason.contains(connector::RESUME_REFUSED) {
                // O servidor não tinha mais a sessão: entra do zero já, sem contar como falha.
                STATE.with(|s| s.borrow_mut().reconnect_at = Some(Instant::now()));
                set_status("Entrando de novo...");
                refresh_chat_header();
            } else if reason == session::NAME_CHANGED {
                // Não é queda: volta logo, sem contar como falha.
                STATE.with(|s| s.borrow_mut().reconnect_at = Some(Instant::now() + RECONNECT_AFTER));
                set_status("Nome trocado. Entrando de novo nas salas com o nome novo...");
                refresh_chat_header();
            } else {
                let fails = RECONNECT_FAILS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let wait = RECONNECT_AFTER.saturating_mul(1 << fails.min(7)).min(RECONNECT_MAX);
                STATE.with(|s| s.borrow_mut().reconnect_at = Some(Instant::now() + wait));
                if fails > 0 {
                    log(&format!("nova tentativa em {} s ({} falha(s) seguida(s))", wait.as_secs(), fails + 1));
                }
                set_status(&format!("Sem conexão ({reason}). Tentando de novo em {} s...", wait.as_secs()));
                refresh_chat_header();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Listas e conversa
// ---------------------------------------------------------------------------

thread_local! {
    /// Quem está digitando, por conversa.
    static TYPING: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
    /// Nosso "digitando": conversa, último texto, quando mudou, se avisamos.
    static COMPOSING: RefCell<(Option<String>, String, Option<Instant>, bool)> = const { RefCell::new((None, String::new(), None, false)) };
}

/// Avisa "digitando" quando o campo de mensagem muda e "parou" quando ele
/// esvazia, depois de 8 s sem mudar ou ao sair da conversa.
fn poll_composing() {
    let peer = open_peer();
    let text = match (&peer, STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.input).ok()))) {
        (Some(_), Some(t)) => t,
        _ => String::new(),
    };
    let mut send: Vec<(String, bool)> = Vec::new();
    COMPOSING.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != peer {
            if let (Some(old), true) = (c.0.clone(), c.3) {
                send.push((old, false));
            }
            *c = (peer.clone(), text.clone(), None, false);
            return;
        }
        let Some(peer) = peer.clone() else { return };
        let now = Instant::now();
        if text != c.1 {
            c.1 = text.clone();
            c.2 = Some(now);
            if !text.trim().is_empty() && !c.3 {
                c.3 = true;
                send.push((peer.clone(), true));
            }
        }
        let idle = c.2.is_some_and(|t| now.duration_since(t) > std::time::Duration::from_secs(8));
        if c.3 && (text.trim().is_empty() || idle) {
            c.3 = false;
            send.push((peer, false));
        }
    });
    if send.is_empty() || !is_online() {
        return;
    }
    for (peer, on) in send {
        with_session(|sess| sess.set_composing(&peer, on));
    }
}

/// Aberto por um toque no bloco ou numa notificação: vai direto para a
/// conversa da mensagem (o argumento é o endereço do contato ou da sala).
fn poll_launch_argument() {
    let ready = STATE.with(|s| s.borrow().ui.is_some());
    if !ready || needs_login() {
        return;
    }
    let Some(arg) = xaml::take_launch_argument() else { return };
    let arg = arg.trim().to_lowercase();
    // Aviso de outra conta: "N>endereço" (a vaga 1 vem só com o endereço).
    let (slot, peer) = match arg.split_once('>') {
        Some((n, p)) => (n.parse().unwrap_or(1), p.to_string()),
        None => (1, arg.clone()),
    };
    if peer.contains('@') && slot != accounts::active() && accounts::jid_of(slot).is_some() {
        log(&format!("aviso da conta {slot}: trocando de conta"));
        switch_account(slot);
    }
    if peer.contains('@') {
        log(&format!("aberto pela notificação: {peer}"));
        open_conversation(&peer);
    }
}

fn open_peer() -> Option<String> {
    STATE.with(|s| s.borrow().open.clone())
}

/// Acrescenta uma mensagem à conversa com `peer`; recebida conta como nova se
/// a conversa não estiver aberta.
// ---------------------------------------------------------------------------
// Fila de envio sem conexão (ver `outqueue`)
// ---------------------------------------------------------------------------

/// A fila da conta na tela.
fn outqueue_here() -> outqueue::Queue {
    outqueue::Queue::new(data_dir())
}

/// Há conta para guardar o envio (sem conta, não há para onde ir).
fn can_queue() -> bool {
    STATE.with(|s| s.borrow().account.is_some())
}

fn queue_text(peer: &str, body: &str, encrypt_new: bool) {
    let q = outqueue_here();
    let item = q.push_text(peer, body, encrypt_new);
    log(&format!("fila de envio: mensagem guardada sem conexão ({} na fila)", q.load().len()));
    show_queued(&item);
}

fn queue_file(peer: &str, path: &std::path::Path, encrypt_new: bool) -> bool {
    let q = outqueue_here();
    match q.push_file(peer, path, encrypt_new) {
        Ok(item) => {
            log(&format!("fila de envio: anexo guardado sem conexão ({} na fila)", q.load().len()));
            show_queued(&item);
            true
        }
        Err(e) => {
            log(&format!("fila de envio: não guardei o anexo: {e}"));
            false
        }
    }
}

/// Balão provisório do item (repetido não entra: mesmo id).
fn show_queued(item: &outqueue::Item) {
    let encrypted = room_info(&item.peer).is_none() && omemo_on(&item.peer);
    let mut line = outqueue::line(item, encrypted);
    // Figurinha: o balão já mostra a imagem, da biblioteca.
    if let outqueue::Kind::Sticker(p) = &item.kind {
        if let Some(uri) = local_uri(p) {
            line.body = uri;
            line.sticker = true;
        }
    }
    add_message(&item.peer, line, false);
}

fn queue_sticker(peer: &str, path: &std::path::Path, encrypt_new: bool) {
    let q = outqueue_here();
    let item = q.push_sticker(peer, path, encrypt_new);
    log(&format!("fila de envio: figurinha guardada sem conexão ({} na fila)", q.load().len()));
    show_queued(&item);
}

/// Os balões da fila da conta (abertura do app, nova conexão, queda).
fn show_queue() {
    for item in outqueue_here().load().iter().filter(|it| it.kind.is_message()) {
        show_queued(item);
    }
}

/// Tira um balão da conversa (provisório que foi enviado ou cancelado).
fn remove_bubble(peer: &str, id: &str) {
    let removed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(conv) = s.conversations.get_mut(peer) else { return false };
        let before = conv.entries.len();
        conv.entries.retain(|e| !matches!(e, Entry::Message(l) if l.id == id));
        conv.entries.len() != before
    });
    if removed {
        if open_peer().as_deref() == Some(peer) {
            render_conversation();
        }
        refresh_lists();
    }
}

/// Conectou: a fila vai para a sessão, na ordem (ela cumpre depois da carga
/// inicial, já dentro das salas). O balão provisório dá lugar ao do Prose.
fn flush_queue() {
    if !can_send_now() {
        return;
    }
    let q = outqueue_here();
    let items = q.to_send();
    if items.is_empty() {
        return;
    }
    log(&format!("fila de envio: {} item(ns) guardado(s) sem conexão; enviando", items.len()));
    let mut sent = 0;
    for item in &items {
        // Correção ou reação que a mensagem já tem (mandada antes de o app
        // fechar): sai da fila sem ir de novo; a reação iria desfazer.
        if let (Some(target), false) = (item_target(item), item.kind.is_message()) {
            if message_line(&item.peer, target).is_some_and(|l| q.confirm_update(&l) > 0) {
                sent += 1;
                continue;
            }
        }
        let ok = with_session(|sess| match &item.kind {
            outqueue::Kind::Text(t) => sess.send_message(&item.peer, t, item.encrypt_new),
            outqueue::Kind::File(p) => sess.send_file(&item.peer, p, item.encrypt_new),
            outqueue::Kind::Sticker(p) => sess.send_sticker(&item.peer, p, item.encrypt_new),
            outqueue::Kind::Edit { target, text } => sess.edit(&item.peer, target, text),
            outqueue::Kind::React { target, emoji, .. } => sess.react(&item.peer, target, emoji),
        });
        if !ok {
            break;
        }
        q.mark_sent(&item.id);
        if item.kind.is_message() {
            remove_bubble(&item.peer, &item.id);
        }
        sent += 1;
    }
    log(&format!("fila de envio: {sent} de {} entregue(s) à conexão", items.len()));
}

fn item_target(item: &outqueue::Item) -> Option<&str> {
    match &item.kind {
        outqueue::Kind::Edit { target, .. } | outqueue::Kind::React { target, .. } => Some(target),
        _ => None,
    }
}

/// A mensagem `id` como o Prose a deu (sem o que está na fila).
fn message_line(peer: &str, id: &str) -> Option<Line> {
    STATE.with(|s| {
        s.borrow().conversations.get(peer)?.entries.iter().rev().find_map(|e| match e {
            Entry::Message(l) if l.id == id => Some(l.clone()),
            _ => None,
        })
    })
}

/// Desenha de novo o balão da mensagem `id` (mudou algo na fila).
fn refresh_bubble(peer: &str, id: &str) {
    if open_peer().as_deref() != Some(peer) {
        return;
    }
    let found = STATE.with(|s| {
        let s = s.borrow();
        let conv = s.conversations.get(peer)?;
        let index = conv.entries.iter().rposition(|e| matches!(e, Entry::Message(l) if l.id == id))?;
        Some((index, entry_bubble(&conv.entries, index)))
    });
    let Some((index, item)) = found else { return };
    let replaced = STATE.with(|s| s.borrow().ui.as_ref().map(|ui| xaml::replace_named_element(&ui.messages, &format!("msg{index}"), &item)));
    if let Some(Err(e)) = replaced {
        log(&format!("balão: {e}"));
    }
}

fn add_message(peer: &str, line: Line, incoming: bool) {
    let is_open = open_peer().as_deref() == Some(peer);
    // Desconhecido: vai para a guia CONVITES, sem aviso e sem contar como não lida.
    let stranger = incoming && is_stranger(peer);
    let first_reply = line.mine && is_stranger(peer);
    let items = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let conv = s.conversations.entry(peer.to_string()).or_default();
        // Ao reconectar, a mesma mensagem pode vir de novo pelo arquivo do
        // servidor (MAM), com outra identificação: mesmo autor, texto e hora
        // (até 5 s de diferença) contam como repetida. Visto no Lumia: toast duplo.
        // Antes a janela era de 5 s e a mesma palavra mandada de novo sumia;
        // agora vale a identificação, e o texto só no mesmo segundo.
        let repeated = conv.entries.iter().rev().take(50).any(|e| match e {
            Entry::Message(old) if !line.id.is_empty() && old.id == line.id => true,
            Entry::Message(old) => {
                old.mine == line.mine && old.author == line.author && old.body == line.body && old.stamp == line.stamp
            }
            Entry::Notice(_) => false,
        });
        if repeated {
            return None;
        }
        let mut items = Vec::new();
        if conv.last_message().is_none_or(|prev| !same_day(prev.stamp, line.stamp)) {
            items.push(separator_xaml(&day_label(line.stamp)));
        }
        // Em salas, o aviso diz quem escreveu.
        let body = match &line.author {
            Some(a) => format!("{a}: {}", line.body),
            None => line.body.clone(),
        };
        let stamp = line.stamp;
        conv.entries.push(Entry::Message(line));
        let index = conv.entries.len() - 1;
        items.push(entry_bubble(&conv.entries, index));
        // Mídia logo depois da própria citação: a citação já desenhada some.
        let hide = merged_quote(&conv.entries, index).map(|_| (index - 1, entry_bubble(&conv.entries, index - 1)));
        if incoming && !is_open && !stranger {
            conv.unread += 1;
        }
        Some((items, body, stamp, hide))
    });
    let Some((items, body, stamp, hide)) = items else { return };
    if is_open {
        if let Some((prev, item)) = hide {
            let replaced = STATE.with(|s| {
                s.borrow().ui.as_ref().map(|ui| xaml::replace_named_element(&ui.messages, &format!("msg{prev}"), &item))
            });
            if let Some(Err(e)) = replaced {
                log(&format!("balão: {e}"));
            }
        }
        append_to_conversation(&items);
    } else if incoming && !stranger {
        notify_message(peer, &body, stamp);
    }
    if first_reply {
        // Respondeu: deixa de ser desconhecido (também para a vigia).
        save_known();
    }
    refresh_lists();
}

// ---------------------------------------------------------------------------
// Desconhecidos e bloqueados
// ---------------------------------------------------------------------------

thread_local! {
    /// Conversas com desconhecidos que o usuário aceitou (arquivo por conta).
    static ACCEPTED: RefCell<Option<std::collections::HashSet<String>>> = const { RefCell::new(None) };
    /// O que foi escrito por último no arquivo da vigia (só reescreve se mudar).
    static KNOWN_SAVED: RefCell<String> = const { RefCell::new(String::new()) };
}

fn accepted_file() -> std::path::PathBuf {
    data_dir().join("conversas-aceitas.txt")
}

fn with_accepted<T>(f: impl FnOnce(&mut std::collections::HashSet<String>) -> T) -> T {
    ACCEPTED.with(|a| {
        let mut a = a.borrow_mut();
        let set = a.get_or_insert_with(|| {
            std::fs::read_to_string(accepted_file()).unwrap_or_default().lines().map(str::to_string).collect()
        });
        f(set)
    })
}

fn accept_stranger(peer: &str) {
    let text = with_accepted(|set| {
        set.insert(peer.to_string());
        set.iter().map(|p| format!("{p}\n")).collect::<String>()
    });
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(accepted_file(), text);
    save_known();
}

/// Troca de conta: o arquivo de aceitas é outro.
fn forget_accepted() {
    ACCEPTED.with(|a| *a.borrow_mut() = None);
    KNOWN_SAVED.with(|k| k.borrow_mut().clear());
    INVITES_LAST.with(|l| l.borrow_mut().clear());
}

fn is_blocked(peer: &str) -> bool {
    STATE.with(|s| s.try_borrow().is_ok_and(|s| s.blocked.iter().any(|b| b == peer)))
}

/// Conversa particular com quem não está nos contatos, nunca recebeu
/// resposta nossa e não foi aceita: fica fora de CONVERSAS, sem aviso.
/// Antes da lista de contatos chegar, ninguém é desconhecido.
fn is_stranger(peer: &str) -> bool {
    let known = STATE.with(|s| {
        let Ok(s) = s.try_borrow() else { return true };
        s.contacts.is_empty()
            || peer == s.own_jid
            || s.contacts.iter().any(|c| c.jid == peer)
            || s.rooms.iter().any(|r| r.jid == peer)
            || s.conversations.get(peer).is_some_and(|c| c.entries.iter().any(|e| matches!(e, Entry::Message(l) if l.mine)))
    });
    !known && !with_accepted(|set| set.contains(peer))
}

/// Desconhecidos com mensagem, do mais recente para o mais antigo (sem os bloqueados).
fn strangers() -> Vec<String> {
    let peers: Vec<(String, i64)> = STATE.with(|s| {
        s.borrow().conversations.iter().filter_map(|(p, c)| c.last_message().map(|l| (p.clone(), l.stamp))).collect()
    });
    let mut list: Vec<(String, i64)> = peers.into_iter().filter(|(p, _)| is_stranger(p) && !is_blocked(p)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter().map(|(p, _)| p).collect()
}

/// Quem pode avisar pela vigia (contatos, aceitos e quem já respondemos):
/// "endereço" por linha. A vigia não avisa de mais ninguém (salas à parte).
fn save_known() {
    let mut known: Vec<String> = STATE.with(|s| {
        let s = s.borrow();
        if s.contacts.is_empty() {
            return Vec::new();
        }
        let mut k: Vec<String> = s.contacts.iter().map(|c| c.jid.clone()).collect();
        k.extend(
            s.conversations
                .iter()
                .filter(|(_, c)| c.entries.iter().any(|e| matches!(e, Entry::Message(l) if l.mine)))
                .map(|(p, _)| p.clone()),
        );
        k
    });
    if known.is_empty() {
        return;
    }
    with_accepted(|set| known.extend(set.iter().cloned()));
    known.sort();
    known.dedup();
    let text: String = known.iter().map(|p| format!("{p}\n")).collect();
    if KNOWN_SAVED.with(|k| *k.borrow() != text) {
        vigia::save_known(&text);
        KNOWN_SAVED.with(|k| *k.borrow_mut() = text);
    }
}

/// Bloqueia ou desbloqueia `peer` no servidor.
fn set_blocked(peer: &str, block: bool) {
    if !(is_online() && with_session(|sess| sess.block(peer, block))) {
        notice("sem conexão: tente de novo quando conectar");
        return;
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.blocked.retain(|b| b != peer);
        if block {
            s.blocked.push(peer.to_string());
        }
    });
}

/// Mensagem nova numa conversa fechada: live tile e, se for recente, toast.
/// As que chegam atrasadas (guardadas pelo servidor enquanto o app estava
/// pausado) só atualizam o bloco, sem uma enxurrada de avisos ao abrir.
fn notify_message(peer: &str, body: &str, stamp: i64) {
    // Fora da tela quem avisa é a vigia (senão a mesma mensagem aparece duas vezes).
    if !load_setting("notify", true) || !app_visible() {
        return;
    }
    let name = display_name(peer);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    if now - stamp <= 120 {
        vigia::toast(&name, &summary(body), peer);
    }
    if let Err(e) = notify::update_tile_for(&name, &summary(body), total_unread(), Some(&vigia::launch_arg(peer))) {
        log(&format!("live tile: {e}"));
    }
}

thread_local! {
    static LINK_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Dá para enviar agora: conectado pelo Prose **e** com o socket de pé. Com a
/// conexão principal retomando a sessão (sem rede), o Prose ainda se diz
/// conectado e aceitaria a mensagem, mas ela não sairia (log 14/12 23:17).
fn can_send_now() -> bool {
    STATE
        .try_with(|s| {
            s.try_borrow()
                .map(|s| s.online && !s.paused && s.session.as_ref().is_some_and(|x| x.link_live()))
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

/// Conectado pelo Prose.
pub(crate) fn is_online() -> bool {
    STATE.try_with(|s| s.try_borrow().map(|s| s.online).unwrap_or(false)).unwrap_or(false)
}

/// Soma às conversas as não lidas que a vigia contou com o app fora da tela.
fn merge_vigia_unread() {
    let counts = vigia::take_unread();
    if !counts.is_empty() {
        let open = open_peer();
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            for (peer, n) in counts {
                let peer = bare(&peer).to_lowercase();
                if open.as_deref() != Some(peer.as_str()) {
                    s.conversations.entry(peer).or_default().unread += n;
                }
            }
        });
        refresh_lists();
    }
    refresh_badge();
}

/// Não lidas de todas as contas (as das outras contas, contadas pela vigia).
fn total_unread() -> u32 {
    STATE.with(|s| s.borrow().conversations.values().map(|c| c.unread).sum::<u32>()) + vigia::others_unread()
}

/// Bloco e central de ações acompanham as não lidas: com tudo lido, o bloco
/// volta ao logo e as notificações do app saem da central.
fn refresh_badge() {
    if !load_setting("notify", true) {
        return;
    }
    // Fora da tela o bloco é da vigia (as não lidas dela ainda não estão nas conversas).
    if !app_visible() {
        return;
    }
    let unread = total_unread();
    let result = if unread == 0 {
        notify::clear_tile().and_then(|()| notify::clear_toasts())
    } else {
        notify::set_badge(unread)
    };
    if let Err(e) = result {
        log(&format!("bloco/notificações: {e}"));
    }
}

// ---------------------------------------------------------------------------
// Minha conta
// ---------------------------------------------------------------------------

thread_local! {
    static ACCOUNT_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// O código está pondo o status na lista (não é o usuário escolhendo).
    static SETTING_STATUS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Seletor de imagem aberto para a foto da conta.
    static PHOTO_PICK: RefCell<Option<winrt::PendingImagePick>> = const { RefCell::new(None) };
    /// O seletor aberto é para um anexo desta conversa (senão, foto da conta).
    static ATTACH_FOR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn show_account() {
    ACCOUNT_OPEN.with(|o| o.set(true));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.lists_view, false);
            let _ = xaml::set_visible(&ui.chat_view, false);
            let _ = xaml::set_visible(&ui.settings_view, false);
            let _ = xaml::set_visible(&ui.account_view, true);
        }
    });
    refresh_account_panel();
}

/// Põe na tela os dados da conta (o que a sessão mandou por último).
fn refresh_account_panel() {
    let (view, own, device) = STATE.with(|s| {
        let s = s.borrow();
        (s.account_view.clone(), s.account.as_ref().map(|a| a.user.clone()).unwrap_or_default(), s.omemo_device.clone())
    });
    let jid = view.as_ref().map(|v| v.jid.clone()).unwrap_or(own);
    let name = view.as_ref().map(|v| v.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| short(&jid));
    let status_index = match view.as_ref().map(|v| v.availability.as_str()) {
        Some("ausente") => 1,
        Some("nao perturbe") => 2,
        _ => 0,
    };
    let photo = view.as_ref().and_then(|v| v.avatar.clone()).and_then(|p| local_uri(&p));
    let avatar = big_avatar(&jid, &name, photo.as_deref());
    let own_state = view.as_ref().map(|v| v.availability.clone()).unwrap_or_else(|| "offline".into());
    let avatar = status_ring(&avatar, 128, Some(&own_state), "#000000");
    let now = now_local();
    let time = format!("{} (UTC{})", now.format("%H:%M"), now.format("%:z"));
    let omemo = match device {
        Some((fp, n)) => format!("Impressão digital deste aparelho:\n{}\n{n} aparelho(s) com OMEMO nesta conta.", group_fingerprint(&fp)),
        None => "A impressão digital aparece depois de conectar.".into(),
    };
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_list_elements(&ui.account_avatar, &[avatar]);
            let _ = xaml::set_text_block_text(&ui.account_name, &name);
            let _ = xaml::set_text_block_text(&ui.account_user, &short(&jid));
            let _ = xaml::set_text_block_text(&ui.account_jid, &jid);
            let _ = xaml::set_text_block_text(&ui.account_time, &time);
            let _ = xaml::set_text_block_text(&ui.account_omemo, &omemo);
            if xaml::text_box_text(&ui.account_name_edit).unwrap_or_default().is_empty() {
                let _ = xaml::set_text_box_text(&ui.account_name_edit, &name);
            }
            if xaml::text_box_text(&ui.account_status_text).unwrap_or_default().is_empty() {
                let _ = xaml::set_text_box_text(&ui.account_status_text, &status_text());
            }
            SETTING_STATUS.with(|f| f.set(true));
            let _ = xaml::set_selected_index(&ui.account_status, status_index);
            SETTING_STATUS.with(|f| f.set(false));
        }
    });
    refresh_account_list();
}

/// Avatar grande do painel (foto por cima das iniciais).
fn big_avatar(jid: &str, name: &str, photo: Option<&str>) -> String {
    let photo = photo
        .map(|uri| format!(r##"<Ellipse><Ellipse.Fill><ImageBrush ImageSource="{}" Stretch="UniformToFill"/></Ellipse.Fill></Ellipse>"##, escape(uri)))
        .unwrap_or_default();
    format!(
        r##"<Grid {XMLNS} Width="120" Height="120">
             <Ellipse Fill="{}"/>
             <TextBlock Text="{}" Foreground="White" FontSize="44" HorizontalAlignment="Center" VerticalAlignment="Center"/>
             {photo}
           </Grid>"##,
        avatar_color(jid),
        escape(&initials(name)),
    )
}

/// Lista de status do painel.
fn on_account_status() {
    if SETTING_STATUS.with(|f| f.get()) {
        return;
    }
    let index = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::selected_index(&ui.account_status).ok()));
    let state = match index {
        Some(1) => "ausente",
        Some(2) => "nao perturbe",
        Some(0) => "online",
        _ => return,
    };
    if !(is_online() && with_session(|sess| sess.set_availability(state))) {
        return set_status("Sem conexão: não troquei o status.");
    }
    // A vigia (a outra conexão da conta) anuncia o mesmo status no próximo
    // despertar dela; sem isso o Gajim continuava mostrando "disponível".
    vigia::set_status(state);
    let label = match state {
        "ausente" => "Ausente",
        "nao perturbe" => "Ocupado",
        _ => "Disponível",
    };
    log(&format!("status escolhido: {state}"));
    set_status(&format!("Status: {label}. Os contatos veem a mudança em até 1 minuto."));
}

/// Mensagem de status escolhida em "Minha conta" ("" = nenhuma).
pub(crate) fn status_text() -> String {
    lumia_app::watcher::clean_status_text(&load_value("status_text").unwrap_or_default())
}

fn on_save_status_text() {
    let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.account_status_text).ok()));
    let Some(text) = text.map(|t| lumia_app::watcher::clean_status_text(&t)) else { return };
    if text == status_text() {
        return set_status(if text.is_empty() { "Sem mensagem de status." } else { "Mensagem de status já está salva." });
    }
    save_value("status_text", &text);
    vigia::set_status_text(&text);
    log(&format!("mensagem de status {}", if text.is_empty() { "apagada" } else { "trocada" }));
    if is_online() && with_session(|sess| sess.refresh_status_text()) {
        set_status(if text.is_empty() { "Mensagem de status apagada." } else { "Mensagem de status salva. Os contatos veem em até 1 minuto." });
    } else {
        set_status("Mensagem salva: vai para os contatos quando conectar.");
    }
}

fn on_save_name() {
    let name = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.account_name_edit).ok()));
    let Some(name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) else { return };
    if !(is_online() && with_session(|sess| sess.set_name(&name))) {
        set_status("Sem conexão: não troquei o nome.");
    }
}

/// "Trocar foto": abre o seletor de imagens; o timer acompanha (poll_photo_pick).
fn on_change_photo() {
    ATTACH_FOR.with(|a| *a.borrow_mut() = None);
    match winrt::PendingImagePick::start("foto-da-conta") {
        Ok(pick) => PHOTO_PICK.with(|p| *p.borrow_mut() = Some(pick)),
        Err(e) => log(&format!("seletor de imagem: {e} {}", winrt::last_error_details().unwrap_or_default())),
    }
}

/// Clipe da conversa: escolhe uma foto ou arquivo para mandar.
fn on_attach() {
    let Some(peer) = open_peer() else { return };
    if !is_online() {
        notice("sem conexão: conecte para mandar arquivos");
        return;
    }
    match winrt::PendingImagePick::start_any(ATTACH_PREFIX) {
        Ok(pick) => {
            ATTACH_FOR.with(|a| *a.borrow_mut() = Some(peer));
            PHOTO_PICK.with(|p| *p.borrow_mut() = Some(pick));
        }
        Err(e) => log(&format!("seletor de arquivo: {e} {}", winrt::last_error_details().unwrap_or_default())),
    }
}

/// Câmera da conversa: tira a foto e manda (como um anexo).
fn on_camera() {
    let Some(peer) = open_peer() else { return };
    if !is_online() {
        notice("sem conexão: conecte para mandar fotos");
        return;
    }
    let name = format!("{ATTACH_PREFIX}foto-{}", now_local().format("%Y%m%d-%H%M%S"));
    match winrt::PendingImagePick::start_camera(&name) {
        Ok(pick) => {
            ATTACH_FOR.with(|a| *a.borrow_mut() = Some(peer));
            PHOTO_PICK.with(|p| *p.borrow_mut() = Some(pick));
        }
        Err(e) => {
            log(&format!("câmera: {e} {}", winrt::last_error_details().unwrap_or_default()));
            notice("não consegui abrir a câmera");
        }
    }
}

fn picking_photo() -> bool {
    PHOTO_PICK.with(|p| p.borrow().is_some())
}

fn poll_photo_pick() {
    let result = PHOTO_PICK.with(|p| {
        let mut p = p.borrow_mut();
        let pick = p.as_mut()?;
        match pick.poll() {
            Ok(None) => None,
            Ok(Some(path)) => {
                *p = None;
                Some(Ok(path))
            }
            Err(e) => {
                *p = None;
                Some(Err(e))
            }
        }
    });
    match result {
        None => {}
        Some(Ok(None)) => ATTACH_FOR.with(|a| *a.borrow_mut() = None),
        Some(Ok(Some(path))) if ATTACH_FOR.with(|a| a.borrow().is_some()) => {
            let peer = ATTACH_FOR.with(|a| a.borrow_mut().take()).unwrap_or_default();
            log(&format!("anexo escolhido: {}", path.display()));
            let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(&peer).is_none();
            send_reply_quote(&peer, encrypt_new);
            if can_send_now() && with_session(|sess| sess.send_file(&peer, &path, encrypt_new)) {
                notice("enviando o arquivo...");
            } else if can_queue() && queue_file(&peer, &path, encrypt_new) {
                notice("sem conexão: o arquivo vai quando a conexão voltar");
            } else {
                notice("sem conexão: o arquivo não foi enviado");
            }
        }
        Some(Ok(Some(path))) => {
            log(&format!("foto escolhida: {}", path.display()));
            if !(is_online() && with_session(|sess| sess.set_avatar(&path))) {
                set_status("Sem conexão: a foto não foi enviada.");
            }
        }
        Some(Err(e)) => log(&format!("seletor de imagem: {e}")),
    }
}

/// Impressão digital em blocos de 8 (como o Conversations mostra).
fn group_fingerprint(fp: &str) -> String {
    let clean: Vec<char> = fp.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    clean.chunks(8).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// OMEMO da conversa com `peer`: o que o Prose informou ou, para conversa
/// ainda não começada, o padrão das configurações.
fn omemo_on(peer: &str) -> bool {
    STATE.with(|s| s.borrow().encrypted.get(peer).copied()).unwrap_or_else(|| load_setting(OMEMO_DEFAULT, true))
}

/// Cadeado ao lado do enviar: liga ou desliga o OMEMO desta conversa.
fn on_lock() {
    let Some(peer) = open_peer() else { return };
    // Sala pública ou anônima: sem OMEMO (não dá para saber os aparelhos de todos).
    if room_info(&peer).is_some_and(|r| !r.omemo) {
        return;
    }
    let on = !omemo_on(&peer);
    if !(is_online() && with_session(|sess| sess.set_encryption(&peer, on))) {
        notice("sem conexão: não mudei o OMEMO");
        return;
    }
    // Já mostra; o Prose confirma pelo evento Encryption.
    STATE.with(|s| s.borrow_mut().encrypted.insert(peer.clone(), on));
    notice(if on {
        "OMEMO ligado: as próximas mensagens vão cifradas"
    } else {
        "OMEMO desligado: as próximas mensagens vão sem criptografia"
    });
    refresh_chat_header();
}

/// Aviso do sistema: na conversa aberta vira uma linha; nas listas, vai para o status.
fn notice(text: &str) {
    log(text);
    match open_peer() {
        Some(peer) => {
            STATE.with(|s| {
                s.borrow_mut().conversations.entry(peer).or_default().entries.push(Entry::Notice(text.to_string()))
            });
            append_to_conversation(&[separator_xaml(text)]);
        }
        None => set_status(text),
    }
}

fn open_conversation(peer: &str) {
    let peer = bare(peer.trim()).to_lowercase();
    close_participants();
    // Vindo de uma notificação, Configurações ou Minha conta podiam estar
    // abertas por cima da conversa.
    SETTINGS_OPEN.with(|o| o.set(false));
    ACCOUNT_OPEN.with(|o| o.set(false));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.conversations.entry(peer.clone()).or_default().unread = 0;
        s.open = Some(peer.clone());
        if let Some(ui) = s.ui.as_ref() {
            let _ = xaml::set_visible(&ui.settings_view, false);
            let _ = xaml::set_visible(&ui.account_view, false);
            let _ = xaml::set_visible(&ui.lists_view, false);
            let _ = xaml::set_visible(&ui.chat_view, true);
        }
    });
    refresh_chat_header();
    render_conversation();
    refresh_lists();
    refresh_badge();
    show_request();
    let last = STATE.with(|s| {
        s.borrow().conversations.get(&peer)?.entries.iter().rev().find_map(|e| match e {
            Entry::Message(l) if !l.mine && !l.id.is_empty() => Some(l.id.clone()),
            _ => None,
        })
    });
    if let Some(id) = last {
        send_read(&peer, &id);
    }
}

fn show_lists() {
    SETTINGS_OPEN.with(|o| o.set(false));
    ACCOUNT_OPEN.with(|o| o.set(false));
    close_participants();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.open = None;
        if let Some(ui) = s.ui.as_ref() {
            let _ = xaml::set_visible(&ui.chat_view, false);
            let _ = xaml::set_visible(&ui.settings_view, false);
            let _ = xaml::set_visible(&ui.account_view, false);
            let _ = xaml::set_visible(&ui.lists_view, true);
        }
    });
    refresh_lists();
    refresh_status();
    show_request();
}

// ---------------------------------------------------------------------------
// Configurações
// ---------------------------------------------------------------------------

thread_local! {
    static SETTINGS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Preferências do app (sem segredo nenhum), uma por linha: "chave=valor".
fn config_file() -> std::path::PathBuf {
    data_dir().join("config.txt")
}

/// Saiu da tela: sem "manter conectado", desliga a conexão do Prose (a
/// vigia continua avisando). Visto no Lumia: a conexão do app seguia viva a
/// noite toda, acordando junto com a vigia e recebendo tudo das salas.
fn pause_when_hidden() {
    // Escolhendo a foto: o seletor tira o app da tela, mas ele volta já.
    if load_setting("keep_online", false) || picking_photo() {
        return;
    }
    // Com retomada de sessão (XEP-0198) a conexão só estaciona: o servidor
    // guarda as salas e o que chegar, e a volta não entra de novo em tudo.
    let (parked, session) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.account.is_none() || s.logging_in {
            return (false, None);
        }
        s.paused = true;
        APP_ONLINE.store(false, std::sync::atomic::Ordering::SeqCst);
        s.reconnect_at = None;
        if let Some(session) = s.session.as_ref().filter(|session| session.can_park()) {
            session.park();
            return (true, None);
        }
        s.online = false;
        (false, s.session.take())
    });
    if parked {
        log("app fora da tela: conexão estacionada, a sessão fica no servidor para a volta (a vigia continua)");
    } else if let Some(session) = session {
        log("app fora da tela: conexão desligada (a vigia continua)");
        session.stop_detached();
    }
}

/// Voltou para a tela: reconecta se a conexão foi desligada ao sair.
fn resume_when_visible() {
    let (unparked, account) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.paused {
            return (false, None);
        }
        s.paused = false;
        if let Some(session) = &s.session {
            session.unpark();
            return (true, None);
        }
        (false, s.account.clone())
    });
    if unparked {
        log("app de volta à tela: retomando a sessão");
        recheck_layout();
    } else if let Some(account) = account {
        log("app de volta à tela: reconectando");
        recheck_layout();
        connect(account);
    }
}

/// Valor de texto das configurações ("chave=valor").
fn load_value(key: &str) -> Option<String> {
    std::fs::read_to_string(config_file()).ok().and_then(|text| {
        text.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()))
    })
}

fn save_value(key: &str, value: &str) {
    let mut lines: Vec<String> = std::fs::read_to_string(config_file())
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() != key))
        .map(str::to_string)
        .collect();
    lines.push(format!("{key}={value}"));
    let result = std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(config_file(), lines.join("\n") + "\n"));
    if let Err(e) = result {
        log(&format!("config.txt: {e}"));
    }
}

pub(crate) fn load_setting(key: &str, default: bool) -> bool {
    std::fs::read_to_string(config_file())
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim() != "0"))
        })
        .unwrap_or(default)
}

fn save_setting(key: &str, on: bool) {
    let mut lines: Vec<String> = std::fs::read_to_string(config_file())
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() != key))
        .map(str::to_string)
        .collect();
    lines.push(format!("{key}={}", u8::from(on)));
    let result = std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(config_file(), lines.join("\n") + "\n"));
    if let Err(e) = result {
        log(&format!("config.txt: {e}"));
    }
}

fn on_notify_toggled() {
    let on = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::toggle_is_on(&ui.settings_notify).ok()));
    let Some(on) = on else { return };
    save_setting("notify", on);
    if on {
        refresh_badge();
        let account = STATE.with(|s| s.borrow().account.clone());
        if let (Some(a), true) = (account, is_online()) {
            vigia::start(a.user, a.password, a.server);
        }
    } else {
        vigia::stop();
        if let Err(e) = notify::clear_tile() {
            log(&format!("live tile: {e}"));
        }
    }
}

/// Fundo preto puro (OLED) ou cinza-escuro.
fn apply_oled(ui: &Ui, on: bool) {
    if let Err(e) = xaml::set_background(&ui.root, if on { "#000000" } else { "#1C1C1C" }) {
        log(&format!("tema: {e}"));
    }
}

fn on_oled_toggled() {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let on = xaml::toggle_is_on(&ui.settings_oled).unwrap_or(true);
            apply_oled(ui, on);
            save_setting("oled", on);
        }
    });
}

fn show_settings() {
    SETTINGS_OPEN.with(|o| o.set(true));
    let account = STATE.with(|s| {
        let s = s.borrow();
        let user = s.account.as_ref().map(|a| a.user.clone()).unwrap_or_default();
        let server = match s.account.as_ref().and_then(|a| a.server.clone()) {
            Some((host, port)) => format!("servidor {host}:{port}"),
            None => "servidor achado pelo DNS".into(),
        };
        let state = if s.online { "Conectado" } else { "Desconectado" };
        format!("{state} como {user}\n{server}")
    });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.settings_account, &account);
            let _ = xaml::set_text_block_text(&ui.settings_vigia, vigia::status());
            let omemo = match s.borrow().omemo_device.clone() {
                Some((fp, n)) => format!("Impressão digital deste aparelho (confira no Gajim ou no Conversations):\n{}\n{n} aparelho(s) com OMEMO nesta conta.", group_fingerprint(&fp)),
                None => "Impressão digital deste aparelho: aparece depois de conectar.".into(),
            };
            let _ = xaml::set_text_block_text(&ui.settings_omemo_info, &omemo);
            let blocked = s.borrow().blocked.join("\n");
            let blocked = if blocked.is_empty() { "Ninguém bloqueado.".to_string() } else { blocked };
            let _ = xaml::set_text_block_text(&ui.settings_blocked, &blocked);
            let _ = xaml::set_visible(&ui.lists_view, false);
            let _ = xaml::set_visible(&ui.chat_view, false);
            let _ = xaml::set_visible(&ui.settings_view, true);
        }
    });
    refresh_settings_rooms();
}

/// Botão voltar do aparelho: fecha a conversa, as configurações ou o painel
/// de nova conversa; nas listas, deixa o Windows sair do app.
fn on_back() -> bool {
    if ADDING.with(|a| a.get()).is_some() && needs_login() {
        cancel_add_account();
        return true;
    }
    if ATTACH_OPEN.with(|o| o.get()) {
        close_attach();
        return true;
    }
    if STICKERS_OPEN.with(|o| o.get()) {
        close_stickers();
        return true;
    }
    if SEARCH_OPEN.with(|o| o.get()) {
        close_search();
        return true;
    }
    if GIF.with(|g| g.borrow().open) {
        close_gifs();
        return true;
    }
    if FORWARD.with(|f| f.borrow().is_some()) {
        close_forward();
        return true;
    }
    if MENU_TARGET.with(|m| m.borrow().is_some()) {
        close_message_menu();
        return true;
    }
    if ACCOUNT_OPEN.with(|o| o.get()) {
        show_lists();
        return true;
    }
    if PARTICIPANTS_OPEN.with(|o| o.get()) {
        close_participants();
        return true;
    }
    if open_peer().is_some() || SETTINGS_OPEN.with(|o| o.get()) {
        show_lists();
        return true;
    }
    if NEW_CHAT_OPEN.with(|o| o.get()) {
        toggle_new_chat();
        return true;
    }
    if FILTER_OPEN.with(|o| o.get()) {
        toggle_filter();
        return true;
    }
    false
}

thread_local! {
    static NEW_CHAT_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    static FILTER_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Texto do filtro já aplicado às listas (o timer confere se mudou).
    static FILTER: RefCell<String> = const { RefCell::new(String::new()) };
    static PARTICIPANTS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// O painel aberto mostra os dados (foto tocada), não participantes/aparelhos.
    static INFO_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Lupa da barra: mostra ou esconde o filtro (fechar limpa o filtro).
fn toggle_filter() {
    if NEW_CHAT_OPEN.with(|o| o.get()) {
        toggle_new_chat();
    }
    let open = FILTER_OPEN.with(|o| {
        o.set(!o.get());
        o.get()
    });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.filter_panel, open);
            if !open {
                let _ = xaml::set_text_box_text(&ui.filter, "");
            }
        }
    });
    if !open {
        FILTER.with(|f| f.borrow_mut().clear());
        refresh_lists();
    }
}

/// Chamado pelo timer: o filtro mudou? Refaz as listas.
fn poll_filter() {
    if !FILTER_OPEN.with(|o| o.get()) {
        return;
    }
    let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.filter).ok())).unwrap_or_default();
    let text = text.trim().to_lowercase();
    if FILTER.with(|f| *f.borrow() != text) {
        FILTER.with(|f| *f.borrow_mut() = text);
        refresh_lists();
    }
}

thread_local! {
    /// Filtro de CONVERSAS: 0 todas, 1 contatos, 2 salas (lembrado entre aberturas).
    static CHAT_KIND: std::cell::Cell<u8> = std::cell::Cell::new(
        load_value("chat_kind").and_then(|v| v.parse().ok()).filter(|k| *k <= 2).unwrap_or(0),
    );
}

fn set_chat_kind(kind: u8) {
    CHAT_KIND.with(|k| k.set(kind));
    save_value("chat_kind", &kind.to_string());
    refresh_lists();
}

/// O item passa no filtro (nome ou endereço)?
fn matches_filter(jid: &str) -> bool {
    FILTER.with(|f| {
        let f = f.borrow();
        f.is_empty() || jid.to_lowercase().contains(f.as_str()) || display_name(jid).to_lowercase().contains(f.as_str())
    })
}

/// Toque no nome da sala, no topo da conversa: mostra ou esconde quem está nela.
fn toggle_participants() {
    let Some(peer) = open_peer() else { return };
    let was_info = INFO_OPEN.with(|i| i.replace(false));
    show_info_actions(None);
    let open = PARTICIPANTS_OPEN.with(|o| {
        o.set(was_info || !o.get());
        o.get()
    });
    if room_info(&peer).is_none() {
        // Conversa com contato: os aparelhos OMEMO dele, para conferir.
        if open {
            let text = if is_online() && with_session(|sess| sess.load_devices(&peer)) {
                "Carregando os aparelhos OMEMO..."
            } else {
                "Sem conexão: os aparelhos OMEMO aparecem depois de conectar."
            };
            set_participants_text(text);
        }
    } else {
        refresh_participants();
    }
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.participants, open);
        }
    });
}

fn close_participants() {
    PARTICIPANTS_OPEN.with(|o| o.set(false));
    INFO_OPEN.with(|i| i.set(false));
    show_info_actions(None);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.participants, false);
        }
    });
}

thread_local! {
    /// Ação do painel esperando o segundo toque (confirmação): 1 ou 2.
    static INFO_CONFIRM: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Mostra (para `peer`) ou esconde os botões do painel de dados.
fn show_info_actions(peer: Option<&str>) {
    INFO_CONFIRM.with(|c| c.set(0));
    let labels = peer.map(|p| info_labels(p));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.info_actions, labels.is_some());
            if let Some((primary, secondary)) = &labels {
                let _ = xaml::set_content_text(&ui.info_primary, primary);
                let _ = xaml::set_visible(&ui.info_secondary, secondary.is_some());
                if let Some(secondary) = secondary {
                    let _ = xaml::set_content_text(&ui.info_secondary, secondary);
                }
                if let Some(p) = peer {
                    let _ = xaml::set_content_text(&ui.info_mute, mute_label(p));
                    let room = room_info(p).is_some();
                    let _ = xaml::set_visible(&ui.info_alerts, room);
                    if room {
                        let _ = xaml::set_content_text(&ui.info_alerts, &alerts_label(p));
                    }
                }
            }
        }
    });
}

fn info_labels(peer: &str) -> (String, Option<String>) {
    if room_info(peer).is_some() {
        ("Sair da sala".into(), Some("Sair e esquecer a sala".into()))
    } else {
        let block = if is_blocked(peer) { "Desbloquear" } else { "Bloquear" };
        let primary = if contact_state(peer).is_some() { "Remover contato" } else { "Fechar esta conversa" };
        (primary.into(), Some(block.into()))
    }
}

/// Botões do painel de dados: o primeiro toque pede confirmação, o segundo faz.
fn on_info_action(which: u8) {
    let Some(peer) = open_peer() else { return };
    if INFO_CONFIRM.with(|c| c.get()) != which {
        let (primary, secondary) = info_labels(&peer);
        let label = if which == 1 { primary } else { secondary.unwrap_or_default() };
        INFO_CONFIRM.with(|c| c.set(which));
        STATE.with(|s| {
            if let Some(ui) = s.borrow().ui.as_ref() {
                let button = if which == 1 { &ui.info_primary } else { &ui.info_secondary };
                let _ = xaml::set_content_text(button, &format!("{label}: toque de novo para confirmar"));
            }
        });
        return;
    }
    INFO_CONFIRM.with(|c| c.set(0));
    if room_info(&peer).is_some() {
        leave_room_now(&peer, which == 2);
        return;
    }
    if which == 2 {
        let block = !is_blocked(&peer);
        set_blocked(&peer, block);
        if block {
            show_lists();
        } else {
            show_info_actions(Some(&peer));
        }
        refresh_lists();
        return;
    }
    let roster = contact_state(&peer).is_some();
    if !(is_online() && with_session(|sess| sess.remove_contact(&peer, roster))) {
        notice("sem conexão: o contato não foi removido");
        return;
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.conversations.remove(&peer);
        s.contacts.retain(|c| c.jid != peer);
    });
    show_lists();
    refresh_lists();
}

/// Sai da sala (`forget`: também tira da lista de salas salvas).
fn leave_room_now(peer: &str, forget: bool) {
    if with_session(|sess| sess.leave_room(peer, forget)) {
        STATE.with(|s| {
            s.borrow_mut().conversations.remove(peer);
        });
        show_lists();
    } else {
        notice("sem conexão: não saí da sala");
    }
}

fn set_participants_text(text: &str) {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.participants_text, text);
        }
    });
}

/// Aparelhos OMEMO do contato, para conferir com o que aparece no aparelho
/// dele (Conversations: detalhes do contato; Gajim: criptografia).
fn show_peer_devices(peer: &str, devices: &[(String, String, bool)]) {
    let own = STATE.with(|s| s.borrow().omemo_device.as_ref().map(|(fp, _)| group_fingerprint(fp)));
    let mut text = if devices.is_empty() {
        format!("{} não tem aparelhos com OMEMO (ou ainda não chegaram).\n", display_name(peer))
    } else {
        format!(
            "APARELHOS DE {} COM OMEMO ({})\nConfira se a impressão digital é igual à que aparece no aparelho dele.\n",
            display_name(peer).to_uppercase(),
            devices.len()
        )
    };
    for (fp, trust, active) in devices {
        let fp = group_fingerprint(&fp.replace(' ', ""));
        text.push_str(&format!("\n{fp}\n{trust}{}\n", if *active { "" } else { " \u{2022} inativo" }));
    }
    if let Some(own) = own {
        text.push_str(&format!("\nESTE APARELHO\n{own}"));
    }
    set_participants_text(&text);
}

/// Foto do topo: dados do contato ou da sala (endereço para copiar).
fn toggle_peer_info() {
    let Some(peer) = open_peer() else { return };
    let showing = INFO_OPEN.with(|i| i.get()) && PARTICIPANTS_OPEN.with(|o| o.get());
    if showing {
        close_participants();
        return;
    }
    INFO_OPEN.with(|i| i.set(true));
    PARTICIPANTS_OPEN.with(|o| o.set(true));
    set_participants_text(&peer_info_text(&peer));
    show_info_actions(Some(&peer));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.participants, true);
        }
    });
}

fn peer_info_text(peer: &str) -> String {
    let name = display_name(peer);
    if let Some(r) = room_info(peer) {
        let mut text = format!("{}\nSala de grupo\n\nEndereço\n{}", name.to_uppercase(), r.jid);
        if !r.subject.trim().is_empty() {
            text.push_str(&format!("\n\nAssunto\n{}", r.subject.trim()));
        }
        if r.joined {
            text.push_str(&format!("\n\n{}\nVocê está como: {}", members_label(r.members), r.nick));
        } else {
            text.push_str("\n\nVocê não está na sala agora.");
        }
        text.push_str(if r.saved { "\nSalva na sua lista de salas." } else { "\nNão está na sua lista de salas." });
        text.push_str(if r.omemo {
            "\nSala fechada: aceita OMEMO (cadeado)."
        } else {
            "\nSala aberta ou anônima: sem OMEMO."
        });
        text.push_str(&format!("\n\nLink para convidar\nxmpp:{}?join", r.jid));
        text
    } else {
        let status = match contact_state(peer) {
            Some(state) => presence(&state).0.to_string(),
            None => "fora da sua lista de contatos".to_string(),
        };
        let omemo = if omemo_on(peer) { "ligado" } else { "desligado" };
        format!(
            "{}\n\nEndereço XMPP\n{}\n\nStatus\n{}\n\nOMEMO nesta conversa: {}\n(toque no nome para ver os aparelhos)\n\nLink do contato\nxmpp:{}",
            name.to_uppercase(),
            peer,
            status,
            omemo,
            peer
        )
    }
}

fn refresh_participants() {
    if !PARTICIPANTS_OPEN.with(|o| o.get()) || INFO_OPEN.with(|i| i.get()) {
        return;
    }
    let Some(room) = open_peer().and_then(|p| room_info(&p)) else { return };
    let text = if room.participants.is_empty() {
        "Ninguém na sala agora (ou a lista ainda está chegando).".to_string()
    } else {
        format!("PARTICIPANTES ({})\n{}", room.participants.len(), room.participants.join("\n"))
    };
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.participants_text, &text);
        }
    });
}

fn toggle_new_chat() {
    if needs_login() {
        show_login(None);
        return;
    }
    if FILTER_OPEN.with(|o| o.get()) && !NEW_CHAT_OPEN.with(|o| o.get()) {
        toggle_filter();
    }
    let open = NEW_CHAT_OPEN.with(|o| {
        o.set(!o.get());
        o.get()
    });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.new_chat, open);
        }
    });
}

fn refresh_chat_header() {
    let Some(peer) = open_peer() else { return };
    let name = display_name(&peer);
    let online = STATE.with(|s| s.borrow().online);
    let room = room_info(&peer);
    let status = if !online {
        "sem conexão".to_string()
    } else if let Some(r) = &room {
        let omemo = if r.omemo && omemo_on(&peer) { " \u{2022} OMEMO" } else { "" };
        format!("{} \u{2022} você é {}{omemo}", members_label(r.members), r.nick)
    } else {
        let omemo = if omemo_on(&peer) { "OMEMO" } else { "XMPP" };
        match contact_state(&peer) {
            Some(state) => format!("{} \u{2022} {omemo}", presence(&state).0),
            None => format!("fora dos contatos (use /pedir) \u{2022} {omemo}"),
        }
    };
    let typing = TYPING.with(|t| t.borrow().get(&peer).cloned()).unwrap_or_default();
    let status = match (typing.len(), &room) {
        (0, _) => status,
        (_, None) => "digitando…".to_string(),
        (1, Some(_)) => format!("{} está digitando…", typing[0]),
        (2, Some(_)) => format!("{} e {} estão digitando…", typing[0], typing[1]),
        (n, Some(_)) => format!("{n} pessoas digitando…"),
    };
    let avatar = avatar_sized(&peer, &name, None, room.is_some(), 40);
    // Contato: anel com a cor do status (sala não tem status).
    let avatar = if room.is_none() && online {
        let state = contact_state(&peer).unwrap_or_else(|| "offline".into());
        status_ring(&avatar, 48, Some(&state), RED)
    } else {
        status_ring(&avatar, 48, None, RED)
    };
    // Cadeado nas conversas particulares e nas salas fechadas (membros, sem
    // anonimato), onde o OMEMO conhece os aparelhos de todos.
    let (lock_visible, on) = (room.as_ref().is_none_or(|r| r.omemo), omemo_on(&peer));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.chat_name, &name);
            let _ = xaml::set_list_elements(&ui.chat_avatar, &[avatar]);
            let _ = xaml::set_text_block_text(&ui.chat_status, &status);
            let _ = xaml::set_visible(&ui.lock, lock_visible);
            let _ = xaml::set_visible(&ui.lock_on, on);
            let _ = xaml::set_visible(&ui.lock_off, !on);
        }
    });
}

fn render_conversation() {
    let items = STATE.with(|s| {
        let s = s.borrow();
        let peer = s.open.as_ref()?;
        Some(s.conversations.get(peer).map(conversation_xaml).unwrap_or_default())
    });
    SCROLL_TICKS.with(|t| t.set(5));
    let Some(items) = items else { return };
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            if let Err(e) = xaml::set_list_elements(&ui.messages, &items) {
                log(&format!("mensagens: {e}"));
            }
            let _ = xaml::scroll_to_end(&ui.scroll);
        }
    });
}

fn append_to_conversation(items: &[String]) {
    SCROLL_TICKS.with(|t| t.set(3));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            for item in items {
                if let Err(e) = xaml::append_list_element(&ui.messages, item) {
                    log(&format!("mensagem: {e}"));
                }
            }
            let _ = xaml::scroll_to_end(&ui.scroll);
        }
    });
}

thread_local! {
    /// As listas precisam ser refeitas (o timer refaz quando estão na tela).
    static LISTS_DIRTY: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Quantas vezes ainda rolar a conversa até o fim (o XAML mede os balões
    /// e as fotos depois; rolar só uma vez parava no meio).
    static SCROLL_TICKS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Marca as listas para refazer. Antes elas eram refeitas a cada mensagem e
/// a cada aviso, mesmo com a conversa aberta por cima (lentidão no Lumia).
fn refresh_lists() {
    LISTS_DIRTY.with(|d| d.set(true));
}

/// Chamado pelo timer: refaz as listas se mudaram e estão na tela.
fn poll_lists() {
    let visible = STATE.with(|s| s.borrow().open.is_none())
        && !SETTINGS_OPEN.with(|o| o.get())
        && !ACCOUNT_OPEN.with(|o| o.get());
    if visible && LISTS_DIRTY.with(|d| d.replace(false)) {
        refresh_lists_now();
    }
    if SCROLL_TICKS.with(|t| t.get()) > 0 {
        SCROLL_TICKS.with(|t| t.set(t.get() - 1));
        STATE.with(|s| {
            if let Some(ui) = s.borrow().ui.as_ref() {
                let _ = xaml::scroll_to_end(&ui.scroll);
            }
        });
    }
}

thread_local! {
    /// Onde a conversa estava na última olhada, quantas olhadas a data ainda
    /// fica na tela e o texto que está nela.
    static SCROLL_AT: std::cell::Cell<f64> = const { std::cell::Cell::new(-1.0) };
    static DATE_TICKS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static DATE_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
    static DATE_LOGGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Olhadas (de 200 ms) que a data fica depois de a conversa parar de rolar.
const DATE_STAYS: u8 = 7;

/// Dia e hora de uma mensagem para a data flutuante.
fn scroll_label(stamp: i64) -> String {
    format!("{} \u{2022} {}", day_label(stamp), hour(stamp))
}

/// Chamado pelo timer: enquanto a pessoa rola a conversa, mostra o dia e a hora
/// da mensagem do topo, como o Gajim e o Conversations mostram o dia.
fn poll_scroll_date() {
    let open = STATE.with(|s| s.try_borrow().is_ok_and(|s| s.open.is_some()));
    // Rolando sozinha (conversa aberta agora, mensagem nova) ou fora dela: nada.
    if !open || SCROLL_TICKS.with(|t| t.get()) > 0 {
        SCROLL_AT.with(|a| a.set(-1.0));
        hide_scroll_date();
        return;
    }
    let found = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let ui = s.ui.as_ref()?;
        let (at, end) = xaml::scroll_position(&ui.scroll).ok()?;
        let before = SCROLL_AT.with(|a| a.replace(at));
        // Parada, primeira olhada ou chegando ao fim (o teclado abrindo também rola).
        if before < 0.0 || (at - before).abs() < 2.0 || at >= end - 2.0 {
            return Some(None);
        }
        match xaml::first_visible_item(&ui.messages, &ui.scroll, "msg") {
            Ok(name) => {
                let index: usize = name?.strip_prefix("msg")?.parse().ok()?;
                match s.conversations.get(s.open.as_ref()?)?.entries.get(index)? {
                    Entry::Message(line) => Some(Some(scroll_label(line.stamp))),
                    Entry::Notice(_) => None,
                }
            }
            Err(e) => {
                if !DATE_LOGGED.with(|l| l.replace(true)) {
                    log(&format!("data ao rolar: {e}"));
                }
                None
            }
        }
    });
    match found.flatten() {
        Some(text) => {
            let showing = DATE_TICKS.with(|t| t.replace(DATE_STAYS)) > 0;
            let changed = DATE_TEXT.with(|t| t.borrow().as_str() != text);
            STATE.with(|s| {
                let Ok(s) = s.try_borrow() else { return };
                let Some(ui) = s.ui.as_ref() else { return };
                if changed {
                    let _ = xaml::set_text_block_text(&ui.scroll_date_text, &text);
                }
                if !showing {
                    let _ = xaml::set_visible(&ui.scroll_date, true);
                }
            });
            if !DATE_LOGGED.with(|l| l.replace(true)) {
                log("data ao rolar: ok");
            }
            DATE_TEXT.with(|t| *t.borrow_mut() = text);
        }
        None => match DATE_TICKS.with(|t| t.get()) {
            0 => {}
            1 => hide_scroll_date(),
            n => DATE_TICKS.with(|t| t.set(n - 1)),
        },
    }
}

fn hide_scroll_date() {
    if DATE_TICKS.with(|t| t.replace(0)) == 0 {
        return;
    }
    STATE.with(|s| {
        if let Some(ui) = s.try_borrow().ok().as_ref().and_then(|s| s.ui.as_ref()) {
            let _ = xaml::set_visible(&ui.scroll_date, false);
        }
    });
}

/// Refaz as duas listas.
/// - CONVERSAS: quem tem mensagens, da conversa mais recente para a mais antiga;
/// - CONTATOS: disponíveis primeiro, depois por nome.
fn refresh_lists_now() {
    let (chat_peers, contacts) = STATE.with(|s| {
        let s = s.borrow();
        let mut peers: Vec<(String, i64)> = s
            .conversations
            .iter()
            .filter_map(|(p, c)| c.last_message().map(|l| (p.clone(), l.stamp)))
            .collect();
        peers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (peers.into_iter().map(|(p, _)| p).collect::<Vec<_>>(), s.contacts.clone())
    });

    let kind = CHAT_KIND.with(|k| k.get());
    let chat_peers: Vec<String> = chat_peers
        .into_iter()
        .filter(|p| matches_filter(p))
        .filter(|p| !is_stranger(p) && !is_blocked(p))
        .filter(|p| match kind {
            1 => room_info(p).is_none(),
            2 => room_info(p).is_some(),
            _ => true,
        })
        .collect();
    let chat_items: Vec<String> = chat_peers
        .iter()
        .map(|p| STATE.with(|s| s.borrow().conversations.get(p).map(|c| chat_item_xaml(p, c)).unwrap_or_default()))
        .collect();

    let mut contacts: Vec<ContactInfo> = contacts.into_iter().filter(|c| matches_filter(&c.jid)).collect();
    let rank = |c: &ContactInfo| match c.state.as_str() {
        "online" => 0,
        "ausente" | "nao perturbe" => 1,
        _ => 2,
    };
    let names: HashMap<String, String> = contacts.iter().map(|c| (c.jid.clone(), display_name(&c.jid).to_lowercase())).collect();
    contacts.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| names[&a.jid].cmp(&names[&b.jid])));
    let contact_items: Vec<String> = contacts.iter().map(contact_item_xaml).collect();

    let mut rooms: Vec<RoomInfo> = STATE.with(|s| s.borrow().rooms.clone()).into_iter().filter(|r| matches_filter(&r.jid)).collect();
    rooms.sort_by_key(|r| display_name(&r.jid).to_lowercase());
    let room_items: Vec<String> = rooms.iter().map(room_item_xaml).collect();

    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(ui) = s.ui.as_ref() {
            if let Err(e) = xaml::set_list_elements(&ui.chats, &chat_items) {
                log(&format!("lista de conversas: {e}"));
            }
            let _ = xaml::set_visible(&ui.chats_empty, chat_items.is_empty());
            let _ = xaml::set_text_block_text(&ui.chats_empty, match kind {
                1 => "Nenhuma conversa com contatos ainda.",
                2 => "Nenhuma conversa de sala ainda. Entre numa sala na aba SALAS.",
                _ => "Nenhuma conversa ainda. Toque num contato ou em + para começar.",
            });
            for (i, bg) in ui.kind_bg.iter().enumerate() {
                let _ = xaml::set_background(bg, if i == kind as usize { RED } else { "#1E1E1E" });
            }
            if let Err(e) = xaml::set_list_elements(&ui.contacts, &contact_items) {
                log(&format!("lista de contatos: {e}"));
            }
            if let Err(e) = xaml::set_list_elements(&ui.rooms, &room_items) {
                log(&format!("lista de salas: {e}"));
            }
            let _ = xaml::set_visible(&ui.rooms_empty, room_items.is_empty());
        }
        s.chats_order = chat_peers;
        s.contacts_order = contacts.into_iter().map(|c| c.jid).collect();
        s.rooms_order = rooms.into_iter().map(|r| r.jid).collect();
    });
    show_request();
}

/// Toque numa lista: abre a conversa e limpa a seleção (para o mesmo item
/// poder ser tocado de novo depois).
fn open_selected(pick: fn(&State, &Ui) -> Option<String>, list: fn(&Ui) -> &ComPtr) {
    // A troca de itens da lista (refresh com o estado emprestado) dispara
    // SelectionChanged na hora; esse evento não é toque, então ignora.
    let peer = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let ui = s.ui.as_ref()?;
        pick(&s, ui)
    });
    if let Some(peer) = peer {
        STATE.with(|s| {
            if let Some(ui) = s.borrow().ui.as_ref() {
                let _ = xaml::set_selected_index(list(ui), -1);
            }
        });
        open_conversation(&peer);
    }
}

fn on_chat_selected() {
    open_selected(
        |s, ui| {
            let i = usize::try_from(xaml::selected_index(&ui.chats).ok()?).ok()?;
            s.chats_order.get(i).cloned()
        },
        |ui| &ui.chats,
    );
}

fn on_contact_selected() {
    open_selected(
        |s, ui| {
            let i = usize::try_from(xaml::selected_index(&ui.contacts).ok()?).ok()?;
            s.contacts_order.get(i).cloned()
        },
        |ui| &ui.contacts,
    );
}

/// Toque numa sala: abre (se está dentro) ou entra (salva, fora).
fn on_room_selected() {
    let jid = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let ui = s.ui.as_ref()?;
        let i = usize::try_from(xaml::selected_index(&ui.rooms).ok()?).ok()?;
        s.rooms_order.get(i).cloned()
    });
    let Some(jid) = jid else { return };
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_selected_index(&ui.rooms, -1);
        }
    });
    join_room(&jid);
}

fn room_field() -> String {
    STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.room_jid).ok()).unwrap_or_default())
}

/// Entra numa sala; se já está nela, só abre.
fn join_room(jid: &str) {
    join_room_with(jid, None)
}

fn join_room_with(jid: &str, password: Option<String>) {
    let jid = bare(jid.trim()).to_lowercase();
    if !jid.contains('@') {
        rooms_message("Endereço de sala é como sala@conference.servidor.org (ou toque em Procurar).");
        return;
    }
    if room_info(&jid).is_some_and(|r| r.joined) {
        open_conversation(&jid);
        return;
    }
    if !(is_online() && with_session(|sess| sess.join_room_with(&jid, password))) {
        rooms_message("Sem conexão: não entrei na sala.");
        return;
    }
    // Abre sozinha quando a sala aparecer na lista (evento Rooms).
    STATE.with(|s| s.borrow_mut().joining = Some(jid.clone()));
    rooms_message(&format!("Entrando em {jid}..."));
}

/// Aviso na aba SALAS (no lugar do resultado da busca).
fn rooms_message(text: &str) {
    show_room_results(Some((text.to_string(), Vec::new())));
}

fn on_join_room() {
    let jid = room_field();
    if !jid.contains('@') {
        // Só o servidor: procura as salas dele.
        on_search_rooms();
        return;
    }
    let password = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::password_box_text(&ui.room_password).ok()));
    let password = password.filter(|p| !p.is_empty());
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.room_jid, "");
            let _ = xaml::set_password_box_text(&ui.room_password, "");
        }
    });
    join_room_with(&jid, password);
}

fn on_search_rooms() {
    let field = room_field();
    // "sala@servidor": procura no servidor dela.
    let server = field.trim().rsplit('@').next().unwrap_or_default().to_string();
    if !(is_online() && with_session(|sess| sess.search_rooms(&server))) {
        rooms_message("Sem conexão: não deu para procurar salas.");
        return;
    }
    let place = if server.is_empty() { "seu servidor".to_string() } else { server };
    show_room_results(Some((format!("Procurando salas em {place}..."), Vec::new())));
}

/// Mostra (ou esconde, com `None`) o resultado da busca de salas.
fn show_room_results(results: Option<(String, Vec<(String, String)>)>) {
    let items: Vec<String> = results
        .as_ref()
        .map(|(_, rooms)| {
            rooms
                .iter()
                .map(|(jid, name)| {
                    room_item_xaml(&RoomInfo {
                        jid: jid.clone(),
                        name: name.clone(),
                        nick: String::new(),
                        members: 0,
                        joined: false,
                        saved: false,
                        participants: Vec::new(),
                        omemo: false,
                        subject: String::new(),
                        avatar: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.room_results = results.as_ref().map(|(_, r)| r.iter().map(|(j, _)| j.clone()).collect()).unwrap_or_default();
        if let Some(ui) = s.ui.as_ref() {
            let _ = xaml::set_visible(&ui.room_results_panel, results.is_some());
            if let Some((title, _)) = &results {
                let _ = xaml::set_text_block_text(&ui.room_results_title, title);
            }
            if let Err(e) = xaml::set_list_elements(&ui.room_results, &items) {
                log(&format!("busca de salas: {e}"));
            }
        }
    });
}

fn on_room_result_selected() {
    let jid = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let ui = s.ui.as_ref()?;
        let i = usize::try_from(xaml::selected_index(&ui.room_results).ok()?).ok()?;
        let _ = xaml::set_selected_index(&ui.room_results, -1);
        s.room_results.get(i).cloned()
    });
    if let Some(jid) = jid {
        join_room(&jid);
    }
}

fn on_open() {
    let peer = STATE.with(|s| {
        s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.new_peer).ok()).unwrap_or_default()
    });
    let peer = bare(peer.trim()).to_lowercase();
    if !peer.contains('@') {
        set_status("Digite o endereço completo, ex.: amigo@servidor.org");
        return;
    }
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.new_peer, "");
        }
    });
    toggle_new_chat();
    open_conversation(&peer);
}

fn refresh_status() {
    let (online, me) = STATE.with(|s| {
        let s = s.borrow();
        (s.online, s.own_jid.clone())
    });
    if online {
        set_status(&format!("{me} \u{2022} online"));
    }
    refresh_chat_header();
}

// ---------------------------------------------------------------------------
// Pedidos de presença
// ---------------------------------------------------------------------------

thread_local! {
    /// A guia CONVITES está no Pivot agora?
    static INVITES_SHOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Itens que a guia mostra agora.
    static INVITES_LAST: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn stranger_item_xaml(jid: &str, conv: Option<&Conversation>) -> String {
    let name = display_name(jid);
    let last = conv.and_then(|c| c.last_message()).map(|l| summary(&l.body)).unwrap_or_default();
    format!(
        r##"<Grid {XMLNS} Padding="0,8">
             <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
             {avatar}
             <StackPanel Grid.Column="1" VerticalAlignment="Center">
               <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{detail}" FontSize="13" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{last}" FontSize="13" Foreground="#C8C8C8" TextWrapping="Wrap" MaxLines="3"/>
             </StackPanel>
           </Grid>"##,
        avatar = list_avatar(jid, &name, false, None),
        name = escape(&name),
        detail = escape(&format!("mensagem de quem não está nos contatos \u{2022} {jid}")),
        last = escape(&last),
    )
}

/// Pedidos de presença: guia CONVITES nas listas (só existe com pedido
/// pendente) e, com uma conversa aberta, a faixa no topo.
fn show_request() {
    let chat_open = open_peer().is_some();
    let strangers = strangers();
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.strangers_order = strangers.clone();
        }
    });
    STATE.with(|s| {
        let s = s.borrow();
        let Some(ui) = s.ui.as_ref() else { return };
        let pending = &s.pending_subscriptions;
        if let Some(jid) = pending.first() {
            let more = pending.len() - 1;
            let extra = if more > 0 { format!(" (+{more} na guia Convites)") } else { String::new() };
            let _ = xaml::set_text_block_text(
                &ui.request_text,
                &format!("{} quer adicionar você.{extra}", display_name(jid)),
            );
        }
        if let Err(e) = xaml::set_visible(&ui.request, chat_open && !pending.is_empty()) {
            log(&format!("painel de pedido: {e}"));
        }
        let mut items: Vec<String> = pending.iter().map(|jid| invite_item_xaml(jid)).collect();
        items.extend(strangers.iter().map(|jid| stranger_item_xaml(jid, s.conversations.get(jid))));
        // Só refaz a lista se mudou (senão o item tocado perde a seleção).
        if INVITES_LAST.with(|l| *l.borrow() != items) {
            if let Err(e) = xaml::set_list_elements(&ui.invites, &items) {
                log(&format!("convites: {e}"));
            }
            INVITES_LAST.with(|l| *l.borrow_mut() = items);
        }
        let want = !pending.is_empty() || !strangers.is_empty();
        if INVITES_SHOWN.with(|v| v.get()) != want {
            let r = if want {
                xaml::append_item(&ui.lists_pivot, &ui.invites_tab)
            } else {
                xaml::remove_item(&ui.lists_pivot, &ui.invites_tab).map(|_| ())
            };
            match r {
                Ok(()) => INVITES_SHOWN.with(|v| v.set(want)),
                Err(e) => log(&format!("guia de convites: {e}")),
            }
        }
    });
}

fn invite_item_xaml(jid: &str) -> String {
    let name = display_name(jid);
    format!(
        r##"<Grid {XMLNS} Padding="0,8">
             <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
             {avatar}
             <StackPanel Grid.Column="1" VerticalAlignment="Center">
               <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
               <TextBlock Text="{detail}" FontSize="13" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
             </StackPanel>
           </Grid>"##,
        avatar = list_avatar(jid, &name, false, None),
        name = escape(&name),
        detail = escape(&format!("quer adicionar você \u{2022} {jid}")),
    )
}

/// Botões da guia: respondem ao convite tocado (ou ao primeiro).
fn answer_invite(accept: bool) {
    let (index, pending, stranger) = STATE.with(|s| {
        let s = s.borrow();
        let index = s.ui.as_ref().and_then(|ui| xaml::selected_index(&ui.invites).ok()).unwrap_or(-1).max(0) as usize;
        let pending = s.pending_subscriptions.len();
        (index, pending, index.checked_sub(pending).and_then(|i| s.strangers_order.get(i).cloned()))
    });
    if index < pending {
        answer_request_at(index, accept);
        return;
    }
    let Some(peer) = stranger else { return };
    if accept {
        accept_stranger(&peer);
        log("desconhecido aceito: a conversa foi para CONVERSAS");
    } else {
        set_blocked(&peer, true);
        log("desconhecido recusado: bloqueado");
    }
    refresh_lists();
    show_request();
}

/// Botões da faixa: aceita ou recusa o primeiro pedido pendente.
fn answer_request(accept: bool) {
    answer_request_at(0, accept);
}

fn answer_request_at(index: usize, accept: bool) {
    let jid = STATE.with(|s| {
        let mut s = s.borrow_mut();
        (index < s.pending_subscriptions.len()).then(|| s.pending_subscriptions.remove(index))
    });
    if let Some(jid) = jid {
        let sent = with_session(|sess| if accept { sess.approve_presence(&jid) } else { sess.deny_presence(&jid) });
        if sent {
            vigia::forget_request(&jid);
        } else {
            notice("sem conexão: não consegui responder ao pedido de presença");
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let at = index.min(s.pending_subscriptions.len());
                s.pending_subscriptions.insert(at, jid);
            });
        }
    }
    show_request();
}

// ---------------------------------------------------------------------------
// Enviar
// ---------------------------------------------------------------------------

fn clear_input() {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.input, "");
        }
    });
}

fn on_send() {
    let Some(peer) = open_peer() else { return };
    let text = STATE.with(|s| s.borrow().ui.as_ref().map(|ui| xaml::text_box_text(&ui.input).unwrap_or_default()));
    let Some(text) = text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) else {
        if needs_login() {
            show_login(None);
        }
        return;
    };
    match text.to_lowercase().as_str() {
        "/aceitar" => {
            let pending = STATE.with(|s| std::mem::take(&mut s.borrow_mut().pending_subscriptions));
            if pending.is_empty() {
                notice("nenhum pedido de presença pendente");
            }
            for jid in pending {
                if with_session(|sess| sess.approve_presence(&jid)) {
                    vigia::forget_request(&jid);
                } else {
                    notice("sem conexão: não consegui responder ao pedido de presença");
                }
            }
            show_request();
        }
        cmd @ ("/sair" | "/esquecer") if room_info(&peer).is_some() => {
            clear_input();
            leave_room_now(&peer, cmd == "/esquecer");
            return;
        }
        cmd if cmd.starts_with("/avisos") && room_info(&peer).is_some() => {
            let alerts = match cmd["/avisos".len()..].trim() {
                "todas" | "tudo" | "todos" => Some(Alerts::All),
                "menções" | "mencoes" | "menção" | "mencao" => Some(Alerts::Mentions),
                "nenhum" | "nenhuma" | "nada" => Some(Alerts::None),
                _ => None,
            };
            match alerts {
                Some(a) => {
                    set_room_alerts(&peer, a);
                    let text = match a {
                        Alerts::All => "com o app fechado, esta sala avisa toda mensagem",
                        Alerts::Mentions => "com o app fechado, esta sala avisa só quando citam seu apelido",
                        Alerts::None => "com o app fechado, esta sala não avisa",
                    };
                    notice(text);
                    refresh_lists();
                }
                None => notice("use /avisos todas, /avisos menções ou /avisos nenhum"),
            }
            clear_input();
            return;
        }
        "/pedir" => {
            if !with_session(|sess| sess.request_presence(&peer)) {
                notice("sem conexão: o pedido não foi enviado");
            }
        }
        "/conta" => {
            clear_input();
            logout(Some("Você saiu da conta. Entre com outra ou com a mesma."));
            return;
        }
        _ => {
            let online = STATE.with(|s| s.borrow().online);
            if let Some((edit_peer, id)) = EDITING.with(|e| e.borrow().clone()) {
                if edit_peer == peer {
                    let q = outqueue_here();
                    if id.starts_with("fila-") {
                        // A mensagem ainda está na fila: muda o texto dela.
                        if q.edit_queued(&id, &text) {
                            STATE.with(|s| {
                                let mut s = s.borrow_mut();
                                let line = s.conversations.get_mut(&peer).and_then(|c| {
                                    c.entries.iter_mut().rev().find_map(|e| match e {
                                        Entry::Message(l) if l.id == id => Some(l),
                                        _ => None,
                                    })
                                });
                                if let Some(l) = line {
                                    l.body = text.clone();
                                }
                            });
                            refresh_bubble(&peer, &id);
                            log("fila de envio: mensagem da fila corrigida");
                        }
                    } else if !(online && can_send_now() && with_session(|sess| sess.edit(&peer, &id, &text))) {
                        if !can_queue() {
                            notice("sem conexão: a correção não foi enviada");
                            return;
                        }
                        q.push_edit(&peer, &id, &text);
                        log(&format!("fila de envio: correção guardada sem conexão ({} na fila)", q.load().len()));
                        notice("sem conexão: a correção vai quando a conexão voltar");
                        refresh_bubble(&peer, &id);
                    }
                    clear_reply();
                    clear_input();
                    return;
                }
            }
            // Respondendo: a mensagem leva a citação ("> trecho"), que o
            // Conversations, o Gajim e o Dino mostram como bloco citado.
            let text = match REPLY.with(|r| r.borrow().clone()) {
                // Linha em branco depois da citação: o Prose lê o texto como
                // Markdown, e sem ela a resposta entra dentro da citação.
                Some((_, excerpt)) => format!("> {}\n\n{text}", excerpt.replace('\n', "\n> ")),
                None => text,
            };
            let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(&peer).is_none();
            if !(can_send_now() && with_session(|sess| sess.send_message(&peer, &text, encrypt_new))) {
                if !can_queue() {
                    notice("sem conexão: a mensagem não foi enviada");
                    return;
                }
                queue_text(&peer, &text, encrypt_new);
                notice("sem conexão: a mensagem vai quando a conexão voltar");
            }
            // O balão aparece quando o Prose registra a mensagem (evento Sent).
            clear_reply();
        }
    }
    clear_input();
}

thread_local! {
    /// Mensagem com o menu aberto: (conversa, posição na conversa).
    static MENU_TARGET: RefCell<Option<(String, usize)>> = const { RefCell::new(None) };
    /// Respondendo a: (quem escreveu, trecho citado).
    static REPLY: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// A mensagem que está com o menu aberto.
fn menu_line() -> Option<(String, Line)> {
    let (peer, index) = MENU_TARGET.with(|m| m.borrow().clone())?;
    STATE.with(|s| match s.borrow().conversations.get(&peer)?.entries.get(index)? {
        Entry::Message(l) => Some((peer.clone(), l.clone())),
        Entry::Notice(_) => None,
    })
}

/// Segurou em cima de um balão ("msg<posição>").
fn on_message_hold(name: String) {
    let Some(peer) = open_peer() else { return };
    let Ok(index) = name.trim_start_matches("msg").parse::<usize>() else { return };
    MENU_TARGET.with(|m| *m.borrow_mut() = Some((peer, index)));
    let Some((_, line)) = menu_line() else {
        MENU_TARGET.with(|m| *m.borrow_mut() = None);
        return;
    };
    let preview = format!("{}: {}", line_author(&line), summary(&line.body).replace('\n', " "));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.menu_preview, &preview);
            let _ = xaml::set_visible(&ui.emoji_more, false);
            let _ = xaml::set_visible(&ui.more_actions, false);
            let _ = xaml::set_visible(&ui.menu_retract, line.mine && !line.id.is_empty());
            let _ = xaml::set_visible(&ui.menu_forward, can_forward(&line));
            let _ = xaml::set_visible(&ui.menu_save_sticker, line.sticker && !line.pending);
            let _ = xaml::set_visible(&ui.menu_edit, can_edit(&line));
            let _ = xaml::set_visible(&ui.message_menu, true);
        }
    });
}

fn line_author(line: &Line) -> String {
    if line.mine {
        "Você".to_string()
    } else {
        line.author.clone().unwrap_or_else(|| open_peer().map(|p| display_name(&p)).unwrap_or_default())
    }
}

fn close_message_menu() {
    MENU_TARGET.with(|m| *m.borrow_mut() = None);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.message_menu, false);
        }
    });
}

/// ☺+ abre mais emojis; ⋯ abre Copiar/Retirar/Fechar (um de cada vez).
fn toggle_menu_part(emojis: bool) {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.emoji_more, emojis);
            let _ = xaml::set_visible(&ui.more_actions, !emojis);
        }
    });
}

fn react_with(emoji: &str) {
    let Some((peer, line)) = menu_line() else { return };
    close_message_menu();
    if line.id.is_empty() {
        return;
    }
    if line.pending {
        notice("a reação só pode ir depois que a mensagem sair");
        return;
    }
    let q = outqueue_here();
    // Já há esta reação na fila: tocar de novo desfaz, sem ir ao servidor.
    let queued = q.react_queued(&line.id, emoji);
    if !queued && can_send_now() && with_session(|sess| sess.react(&peer, &line.id, emoji)) {
        return;
    }
    if !can_queue() {
        notice("sem conexão: a reação não foi enviada");
        return;
    }
    let on = !line.reactions.iter().any(|(e, _, mine)| e == emoji && *mine);
    match q.push_react(&peer, &line.id, emoji, on) {
        Some(_) => {
            log(&format!("fila de envio: reação guardada sem conexão ({} na fila)", q.load().len()));
            notice("sem conexão: a reação vai quando a conexão voltar");
        }
        None => log("fila de envio: reação desfeita antes de sair, tirada da fila"),
    }
    refresh_bubble(&peer, &line.id);
}

fn on_menu_reply() {
    let Some((_, line)) = menu_line() else { return };
    close_message_menu();
    let (_, rest) = split_quote(&line.body);
    let excerpt: String = summary(rest).chars().take(120).collect();
    let who = line_author(&line);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.reply_title, &format!("Respondendo a {who}"));
            let _ = xaml::set_text_block_text(&ui.reply_text, &excerpt);
            let _ = xaml::set_visible(&ui.reply_bar, true);
        }
    });
    REPLY.with(|r| *r.borrow_mut() = Some((who, excerpt)));
}

/// Respondendo e mandando mídia (GIF, figurinha, foto, voz): a mídia vai
/// sozinha na mensagem (os outros apps só a mostram assim), então a citação
/// segue antes, numa mensagem só dela, e a faixa "Respondendo a" fecha.
fn send_reply_quote(peer: &str, encrypt_new: bool) {
    if open_peer().as_deref() != Some(peer) {
        return;
    }
    let Some((_, excerpt)) = REPLY.with(|r| r.borrow().clone()) else { return };
    let text = format!("> {}", excerpt.replace('\n', "\n> "));
    if !can_send_now() {
        // A mídia vai para a fila de envio: a citação vai antes, também na fila.
        if can_queue() {
            queue_text(peer, &text, encrypt_new);
            clear_reply();
        }
        return;
    }
    if with_session(|sess| sess.send_message(peer, &text, encrypt_new)) {
        clear_reply();
    }
}

fn clear_reply() {
    REPLY.with(|r| *r.borrow_mut() = None);
    EDITING.with(|e| *e.borrow_mut() = None);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.reply_bar, false);
        }
    });
}

// ---------------------------------------------------------------------------
// Encaminhar uma mensagem para outra conversa
// ---------------------------------------------------------------------------

thread_local! {
    /// Mensagem sendo encaminhada (painel "Encaminhar para" aberto).
    static FORWARD: RefCell<Option<Line>> = const { RefCell::new(None) };
    /// Destinos na ordem da lista do painel.
    static FORWARD_ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Busca do painel (o que já foi aplicado à lista).
    static FORWARD_FILTER: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Arquivos cifrados baixados para encaminhar: (destino, arquivo ou erro).
static FORWARD_FILES: std::sync::Mutex<Vec<(String, Result<std::path::PathBuf, String>)>> = std::sync::Mutex::new(Vec::new());

/// Começo do aviso que o app põe no lugar de uma mensagem OMEMO que não abriu.
const UNDECRYPTED_PREFIX: &str = "\u{1F512} Mensagem cifrada que não veio";

fn can_forward(line: &Line) -> bool {
    !line.body.trim().is_empty() && !line.body.starts_with(UNDECRYPTED_PREFIX)
}

fn on_menu_forward() {
    let Some((_, line)) = menu_line() else { return };
    close_message_menu();
    if !can_forward(&line) {
        return;
    }
    let preview = format!("{}: {}", line_author(&line), summary(&line.body).replace('\n', " "));
    FORWARD.with(|f| *f.borrow_mut() = Some(line));
    FORWARD_FILTER.with(|f| f.borrow_mut().clear());
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.forward_preview, &preview);
            let _ = xaml::set_text_box_text(&ui.forward_search, "");
            let _ = xaml::set_visible(&ui.forward_panel, true);
        }
    });
    refresh_forward_list();
}

fn close_forward() {
    FORWARD.with(|f| *f.borrow_mut() = None);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.forward_panel, false);
            let _ = xaml::set_list_elements(&ui.forward_list, &[]);
        }
    });
}

/// Destinos: conversas recentes primeiro, depois contatos e salas.
fn refresh_forward_list() {
    let filter = FORWARD_FILTER.with(|f| f.borrow().clone());
    let mut order: Vec<String> = Vec::new();
    STATE.with(|s| {
        let s = s.borrow();
        let mut recent: Vec<(String, i64)> = s
            .conversations
            .iter()
            .filter_map(|(p, c)| c.last_message().map(|l| (p.clone(), l.stamp)))
            .collect();
        recent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        order.extend(recent.into_iter().map(|(p, _)| p));
        let mut contacts: Vec<String> = s.contacts.iter().map(|c| c.jid.clone()).collect();
        contacts.sort_by_key(|j| display_name(j).to_lowercase());
        let mut rooms: Vec<String> = s.rooms.iter().map(|r| r.jid.clone()).collect();
        rooms.sort_by_key(|j| display_name(j).to_lowercase());
        for jid in contacts.into_iter().chain(rooms) {
            if !order.contains(&jid) {
                order.push(jid);
            }
        }
    });
    order.retain(|jid| {
        filter.is_empty() || jid.to_lowercase().contains(&filter) || display_name(jid).to_lowercase().contains(&filter)
    });
    let items: Vec<String> = order
        .iter()
        .map(|jid| {
            let name = display_name(jid);
            let group = room_info(jid).is_some();
            let state = contact_state(jid);
            format!(
                r##"<Grid {XMLNS} Padding="12,6">
                     <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
                     {avatar}
                     <StackPanel Grid.Column="1" VerticalAlignment="Center">
                       <TextBlock Text="{name}" FontSize="16" FontWeight="SemiBold" Foreground="White" TextTrimming="CharacterEllipsis"/>
                       <TextBlock Text="{jid}" FontSize="12" Foreground="#A0A0A0" TextTrimming="CharacterEllipsis"/>
                     </StackPanel>
                   </Grid>"##,
                avatar = list_avatar(jid, &name, group, state.as_deref()),
                name = escape(&name),
                jid = escape(jid),
            )
        })
        .collect();
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            if let Err(e) = xaml::set_list_elements(&ui.forward_list, &items) {
                log(&format!("lista de encaminhar: {e}"));
            }
        }
    });
    FORWARD_ORDER.with(|o| *o.borrow_mut() = order);
}

/// No timer: aplica a busca do painel e envia os arquivos cifrados que
/// acabaram de baixar.
fn poll_forward() {
    let ready: Vec<_> = FORWARD_FILES.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    for (peer, result) in ready {
        match result {
            Ok(path) => send_forwarded_file(&peer, &path),
            Err(e) => notice(&format!("não encaminhei o arquivo: {e}")),
        }
    }
    if FORWARD.with(|f| f.borrow().is_none()) {
        return;
    }
    let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.forward_search).ok())).unwrap_or_default();
    let text = text.trim().to_lowercase();
    if FORWARD_FILTER.with(|f| *f.borrow() != text) {
        FORWARD_FILTER.with(|f| *f.borrow_mut() = text);
        refresh_forward_list();
    }
}

fn on_forward_selected() {
    let peer = STATE.with(|s| {
        let s = s.borrow();
        let ui = s.ui.as_ref()?;
        let i = usize::try_from(xaml::selected_index(&ui.forward_list).ok()?).ok()?;
        FORWARD_ORDER.with(|o| o.borrow().get(i).cloned())
    });
    let Some(peer) = peer else { return };
    let Some(line) = FORWARD.with(|f| f.borrow().clone()) else { return };
    close_forward();
    if !is_online() {
        notice("sem conexão: a mensagem não foi encaminhada");
        return;
    }
    open_conversation(&peer);
    forward_to(&peer, &line);
}

/// Manda de novo o conteúdo da mensagem em `peer`. Arquivo cifrado
/// (aesgcm://) não vai como link, porque o link leva a chave: o arquivo
/// aberto é enviado de novo como anexo (cifrado se o destino tiver OMEMO).
fn forward_to(peer: &str, line: &Line) {
    let body = line.body.trim();
    if body.starts_with("aesgcm://") && !body.contains(char::is_whitespace) {
        let url = body.to_string();
        let address = url.split('#').next().unwrap_or(&url);
        let name = percent_decode(address.rsplit('/').next().unwrap_or("arquivo"));
        let name = if name.is_empty() { "arquivo".to_string() } else { name };
        let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        let target = data_dir().join("Arquivos").join(format!("{ATTACH_PREFIX}{name}"));
        let cached = media_cache_path(&url, &ext);
        if cached.exists() && std::fs::copy(&cached, &target).is_ok() {
            send_forwarded_file(peer, &target);
            return;
        }
        notice("baixando o arquivo para encaminhar...");
        let peer = peer.to_string();
        let _ = std::thread::Builder::new().name("encaminhar".into()).spawn(move || {
            let result = (|| {
                let (address, fragment) = url.split_once('#').ok_or("endereço sem chave")?;
                let data = upload::get(&format!("https://{}", address.trim_start_matches("aesgcm://")))?;
                let plain = upload::decrypt(fragment, &data)?;
                std::fs::create_dir_all(target.parent().ok_or("pasta")?).map_err(|e| e.to_string())?;
                std::fs::write(&target, &plain).map_err(|e| e.to_string())?;
                Ok::<_, String>(target)
            })();
            if let Ok(mut v) = FORWARD_FILES.lock() {
                v.push((peer, result));
            }
        });
        return;
    }
    let text = quotes_as_markdown(&line.body);
    let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(peer).is_none();
    if with_session(|sess| sess.send_message(peer, &text, encrypt_new)) {
        log(&format!("mensagem encaminhada para {peer}"));
    } else {
        notice("sem conexão: a mensagem não foi encaminhada");
    }
}

fn send_forwarded_file(peer: &str, path: &std::path::Path) {
    let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(peer).is_none();
    if is_online() && with_session(|sess| sess.send_file(peer, path, encrypt_new)) {
        log(&format!("arquivo encaminhado para {peer}"));
        notice("encaminhando o arquivo...");
    } else {
        notice("sem conexão: o arquivo não foi encaminhado");
    }
}

/// O Prose lê o texto como Markdown: uma citação "> " seguida direto de
/// texto engoliria o texto. Põe uma linha em branco onde a citação acaba.
fn quotes_as_markdown(body: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut in_quote = false;
    for line in body.lines() {
        let quoted = line.starts_with('>');
        if in_quote && !quoted && !line.trim().is_empty() {
            out.push("");
        }
        in_quote = quoted;
        out.push(line);
    }
    out.join("\n")
}

fn on_menu_copy() {
    let Some((_, line)) = menu_line() else { return };
    close_message_menu();
    match xaml::copy_text(&line.body) {
        Ok(()) => set_status("Mensagem copiada."),
        Err(e) => log(&format!("copiar: {e}")),
    }
}

fn on_menu_retract() {
    let Some((peer, line)) = menu_line() else { return };
    close_message_menu();
    if !line.mine || line.id.is_empty() {
        return;
    }
    if line.pending {
        // Ainda na fila de envio: só sai da fila (e o anexo, da pasta dela).
        if let Some(item) = outqueue_here().remove(&line.id) {
            if let outqueue::Kind::File(p) = &item.kind {
                let _ = std::fs::remove_file(p);
            }
            log("fila de envio: item tirado da fila pela pessoa");
        }
        remove_bubble(&peer, &line.id);
        notice("tirada da fila de envio");
        return;
    }
    if !(is_online() && with_session(|sess| sess.retract(&peer, &line.id))) {
        notice("sem conexão: a mensagem não foi retirada");
    }
}

fn set_status(text: &str) {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.status, text);
        }
    });
}

/// Cada erro do Prose vai ao log uma vez só. A cada reconexão ele relê o
/// histórico e repete as mesmas centenas de linhas (OMEMO de mensagens velhas,
/// salas que não reconectaram); no log 14 eram a maior parte do arquivo.
fn first_time(text: &str) -> bool {
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);
    let Ok(mut seen) = SEEN.lock() else { return true };
    let seen = seen.get_or_insert_with(Default::default);
    if seen.len() > 2000 {
        seen.clear();
    }
    seen.insert(text.to_string())
}

/// Leva os avisos e erros do Prose (só os dele) para o nosso log, em uma
/// linha curta cada (por exemplo, por que uma mensagem OMEMO não abriu).
fn prose_log() {
    use tracing_subscriber::prelude::*;
    struct ProseWriter;
    impl std::io::Write for ProseWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let text = String::from_utf8_lossy(buf);
            let text: String = text.trim().chars().take(400).collect();
            if !text.is_empty() && first_time(&text) {
                log(&format!("prose: {text}"));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .without_time()
        .with_writer(|| ProseWriter)
        .with_filter(tracing_subscriber::filter::filter_fn(|m| {
            m.target().starts_with("prose") && *m.level() <= tracing::Level::WARN
        }));
    let _ = tracing_subscriber::registry().with(layer).try_init();
}

pub(crate) fn log(text: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let path = std::env::temp_dir().join("redstone-chat.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}

// ---------------------------------------------------------------------------
// Figurinhas: biblioteca deste aparelho (XEP-0449, como o isaCloud)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum StickerMode {
    Send,
    Favorite,
    Delete,
}

thread_local! {
    static STICKERS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STICKER_MODE: std::cell::Cell<StickerMode> = const { std::cell::Cell::new(StickerMode::Send) };
    /// Ids das figurinhas na ordem da grade.
    static STICKER_ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// "Salvar figurinha" de uma recebida em https (baixa numa thread): o resultado.
static STICKER_SAVES: std::sync::Mutex<Vec<Result<bool, String>>> = std::sync::Mutex::new(Vec::new());

fn open_stickers() {
    if open_peer().is_none() {
        return;
    }
    STICKER_MODE.with(|m| m.set(StickerMode::Send));
    STICKERS_OPEN.with(|o| o.set(true));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.sticker_panel, true);
        }
    });
    refresh_stickers();
}

fn close_stickers() {
    STICKERS_OPEN.with(|o| o.set(false));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.sticker_panel, false);
            let _ = xaml::set_list_elements(&ui.sticker_grid, &[]);
        }
    });
}

/// ☆ e lixeira: tocar de novo volta a "tocar para enviar".
fn toggle_sticker_mode(mode: StickerMode) {
    STICKER_MODE.with(|m| m.set(if m.get() == mode { StickerMode::Send } else { mode }));
    refresh_stickers();
}

fn refresh_stickers() {
    let list = sticker::library();
    let mode = STICKER_MODE.with(|m| m.get());
    let hint = if list.is_empty() {
        "Nenhuma figurinha ainda. Segure uma figurinha recebida e toque em \u{201C}Salvar figurinha\u{201D}.".to_string()
    } else {
        match mode {
            StickerMode::Send => "Toque para enviar. \u{2606} favorita; lixeira apaga.".to_string(),
            StickerMode::Favorite => "Toque para marcar ou desmarcar como favorita (\u{2606} de novo para voltar).".to_string(),
            StickerMode::Delete => "Toque para apagar desta biblioteca (lixeira de novo para voltar).".to_string(),
        }
    };
    let items: Vec<String> = list
        .iter()
        .map(|e| {
            let src = local_uri(&e.path()).unwrap_or_default();
            let star = if e.favorite {
                r##"<TextBlock Text="&#x2605;" FontSize="14" Foreground="#FFD54F" HorizontalAlignment="Right" VerticalAlignment="Top" Margin="0,2,4,0"/>"##
            } else {
                ""
            };
            let border = if mode == StickerMode::Delete { "#E8566E" } else { "Transparent" };
            format!(
                r##"<Grid {XMLNS} Width="80" Height="80" Background="#1F1F1F" BorderBrush="{border}" BorderThickness="1">
                     <Image Source="{}" Stretch="Uniform" Margin="4"/>
                     {star}
                   </Grid>"##,
                escape(&src)
            )
        })
        .collect();
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.sticker_hint, &hint);
            if let Err(e) = xaml::set_list_elements(&ui.sticker_grid, &items) {
                log(&format!("figurinhas: {e}"));
            }
        }
    });
    STICKER_ORDER.with(|o| *o.borrow_mut() = list.into_iter().map(|e| e.id).collect());
}

fn on_sticker_selected() {
    let index = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::selected_index(&ui.sticker_grid).ok()));
    let Some(index) = index.and_then(|i| usize::try_from(i).ok()) else { return };
    let Some(id) = STICKER_ORDER.with(|o| o.borrow().get(index).cloned()) else { return };
    match STICKER_MODE.with(|m| m.get()) {
        StickerMode::Send => {
            let Some(peer) = open_peer() else { return };
            let Some(entry) = sticker::library().into_iter().find(|e| e.id == id) else { return };
            close_stickers();
            let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(&peer).is_none();
            send_reply_quote(&peer, encrypt_new);
            if can_send_now() && with_session(|sess| sess.send_sticker(&peer, &entry.path(), encrypt_new)) {
                sticker::mark_used(&id);
                notice("enviando a figurinha...");
            } else if can_queue() {
                sticker::mark_used(&id);
                queue_sticker(&peer, &entry.path(), encrypt_new);
                notice("sem conexão: a figurinha vai quando a conexão voltar");
            } else {
                notice("sem conexão: a figurinha não foi enviada");
            }
        }
        StickerMode::Favorite => {
            sticker::toggle_favorite(&id);
            refresh_stickers();
        }
        StickerMode::Delete => {
            if sticker::delete(&id) {
                notice("figurinha apagada da biblioteca");
            }
            refresh_stickers();
        }
    }
}

fn on_menu_save_sticker() {
    let Some((_, line)) = menu_line() else { return };
    close_message_menu();
    if !line.sticker {
        return;
    }
    let url = line.body.trim().to_string();
    if url.starts_with("aesgcm://") {
        // Já baixada e decifrada para aparecer na conversa.
        match std::fs::read(sticker_cache_path(&url)) {
            Ok(data) => report_sticker_save(sticker::add_to_library(&data).map(|(_, new)| new)),
            Err(_) => notice("a figurinha ainda está baixando; tente de novo daqui a pouco"),
        }
        return;
    }
    notice("salvando a figurinha...");
    let _ = std::thread::Builder::new().name("figurinha".into()).spawn(move || {
        let result = upload::get(&url).and_then(|data| sticker::add_to_library(&data).map(|(_, new)| new));
        if let Ok(mut v) = STICKER_SAVES.lock() {
            v.push(result);
        }
    });
}

fn report_sticker_save(result: Result<bool, String>) {
    match result {
        Ok(true) => notice("Figurinha salva"),
        Ok(false) => notice("Figurinha salva (já estava na biblioteca)"),
        Err(e) => {
            log(&format!("salvar figurinha: {e}"));
            notice("Não foi possível salvar a figurinha");
        }
    }
}

/// No timer: avisa o resultado de "Salvar figurinha" que baixou numa thread.
fn poll_sticker_saves() {
    let done: Vec<_> = STICKER_SAVES.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    let any = !done.is_empty();
    for result in done {
        report_sticker_save(result);
    }
    if any && STICKERS_OPEN.with(|o| o.get()) {
        refresh_stickers();
    }
}

// ---------------------------------------------------------------------------
// GIFs: GIPHY ou KLIPY (src/gif.rs)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct GifState {
    open: bool,
    provider: Option<gif::Provider>,
    /// Busca confirmada ("" = "em alta").
    query: String,
    items: Vec<gif::Item>,
    /// Páginas já carregadas da lista atual.
    pages: usize,
    more: bool,
    loading: bool,
    /// Muda a cada lista nova: resposta de uma lista antiga é jogada fora.
    generation: u64,
    /// Interruptor "Figurinha": desligado toda vez que o seletor abre.
    as_sticker: bool,
}

thread_local! {
    static GIF: RefCell<GifState> = RefCell::new(GifState::default());
}

/// Uma página que chegou da rede: (lista, provedor, página, resultado).
type GifPageResult = (u64, gif::Provider, usize, Result<gif::Page, String>);
static GIF_PAGES: std::sync::Mutex<Vec<GifPageResult>> = std::sync::Mutex::new(Vec::new());

/// GIF tocado e já baixado: (conversa, arquivo, é figurinha) ou erro.
static GIF_READY: std::sync::Mutex<Vec<Result<(String, std::path::PathBuf, bool), String>>> = std::sync::Mutex::new(Vec::new());

fn open_gifs() {
    let providers = gif::available();
    if providers.is_empty() {
        notice("este pacote foi compilado sem as chaves do GIPHY e do KLIPY");
        return;
    }
    close_stickers();
    let wanted = if load_setting("gif_klipy", false) { gif::Provider::Klipy } else { gif::Provider::Giphy };
    let provider = if providers.contains(&wanted) { wanted } else { providers[0] };
    GIF.with(|g| {
        let mut g = g.borrow_mut();
        let generation = g.generation + 1;
        *g = GifState { open: true, provider: Some(provider), generation, ..GifState::default() };
    });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.gif_search, "");
            let _ = xaml::set_visible(&ui.gif_panel, true);
        }
    });
    load_gifs(true);
}

fn close_gifs() {
    GIF.with(|g| {
        let mut g = g.borrow_mut();
        g.open = false;
        g.generation += 1;
        g.items.clear();
    });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.gif_panel, false);
            let _ = xaml::set_list_elements(&ui.gif_grid, &[]);
        }
    });
}

/// Troca GIPHY e KLIPY (só entre os que têm chave) e lembra a escolha.
fn next_gif_provider() {
    let providers = gif::available();
    let Some(current) = GIF.with(|g| g.borrow().provider) else { return };
    let i = providers.iter().position(|p| *p == current).unwrap_or(0);
    let next = providers[(i + 1) % providers.len()];
    if next == current {
        return;
    }
    save_setting("gif_klipy", next == gif::Provider::Klipy);
    GIF.with(|g| g.borrow_mut().provider = Some(next));
    load_gifs(true);
}

fn toggle_gif_sticker() {
    GIF.with(|g| {
        let mut g = g.borrow_mut();
        g.as_sticker = !g.as_sticker;
    });
    refresh_gifs();
}

/// A busca só roda ao confirmar (lupa), não a cada letra: o limite é de 100
/// chamadas por hora para a chave inteira.
fn on_gif_search() {
    let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.gif_search).ok())).unwrap_or_default();
    let text = text.trim().to_string();
    if GIF.with(|g| g.borrow().query == text && !g.borrow().items.is_empty()) {
        return;
    }
    GIF.with(|g| g.borrow_mut().query = text);
    load_gifs(true);
}

/// `reset`: lista nova (primeira página); senão, a próxima página.
fn load_gifs(reset: bool) {
    let (provider, query, page, generation) = GIF.with(|g| {
        let mut g = g.borrow_mut();
        if reset {
            g.generation += 1;
            g.items.clear();
            g.pages = 0;
            g.more = false;
            g.loading = false;
        } else if g.loading || !g.more || g.pages >= gif::MAX_PAGES {
            return (None, String::new(), 0, 0);
        }
        (g.provider, g.query.clone(), g.pages, g.generation)
    });
    let Some(provider) = provider else { return };
    // "Em alta" salvo no aparelho: sem gastar chamada.
    if query.is_empty() && page == 0 {
        if let Some(saved) = gif::saved_trending(provider) {
            log(&format!("GIF cache: {} em alta da lista salva ({} GIFs)", provider.id(), saved.items.len()));
            apply_gif_page(generation, provider, 0, Ok(saved));
            return;
        }
    }
    GIF.with(|g| g.borrow_mut().loading = true);
    refresh_gifs();
    log(&format!(
        "GIF cache: {} {} página {} pela rede",
        provider.id(),
        if query.is_empty() { "em alta" } else { "busca" },
        page + 1
    ));
    let _ = std::thread::Builder::new().name("gif".into()).spawn(move || {
        let result = gif::fetch(provider, &query, page);
        if let (Ok(p), true) = (&result, query.is_empty() && page == 0) {
            gif::save_trending(provider, p);
        }
        if let Ok(mut v) = GIF_PAGES.lock() {
            v.push((generation, provider, page, result));
        }
    });
}

fn apply_gif_page(generation: u64, provider: gif::Provider, page: usize, result: Result<gif::Page, String>) {
    let outcome = GIF.with(|g| {
        let mut g = g.borrow_mut();
        if !g.open || g.generation != generation || g.provider != Some(provider) {
            return None;
        }
        g.loading = false;
        Some(match result {
            Ok(mut p) => {
                // Cada abertura mostra o "em alta" numa ordem diferente.
                if page == 0 && g.query.is_empty() {
                    gif::shuffle(&mut p.items);
                }
                let known: std::collections::HashSet<String> = g.items.iter().map(|i| i.id.clone()).collect();
                g.items.extend(p.items.into_iter().filter(|i| !known.contains(&i.id)));
                g.pages = page + 1;
                g.more = p.more && g.pages < gif::MAX_PAGES;
                None
            }
            Err(e) => Some(e),
        })
    });
    match outcome {
        None => {}
        Some(None) => refresh_gifs(),
        Some(Some(e)) => {
            log(&format!("GIF: {e}"));
            notice(&format!("não carreguei os GIFs: {e}"));
            refresh_gifs();
        }
    }
}

fn refresh_gifs() {
    let (provider, items, more, loading, as_sticker, searching) = GIF.with(|g| {
        let g = g.borrow();
        (g.provider, g.items.clone(), g.more, g.loading, g.as_sticker, !g.query.is_empty())
    });
    let Some(provider) = provider else { return };
    let hint = if loading && items.is_empty() {
        "carregando...".to_string()
    } else if items.is_empty() {
        "Nenhum GIF encontrado.".to_string()
    } else if as_sticker {
        "Toque para mandar como figurinha (fica salva nas suas figurinhas).".to_string()
    } else if searching {
        "Toque para enviar. Apague a busca e toque na lupa para voltar ao \u{201C}em alta\u{201D}.".to_string()
    } else {
        "Em alta. Toque para enviar.".to_string()
    };
    let cells: Vec<String> = items
        .iter()
        .map(|i| {
            format!(
                r##"<Grid {XMLNS} Width="104" Height="104" Background="#1F1F1F">
                     <Image Source="{}" Stretch="UniformToFill"/>
                   </Grid>"##,
                escape(&i.preview)
            )
        })
        .collect();
    let several = gif::available().len() > 1;
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.gif_hint, &hint);
            let _ = xaml::set_content_text(&ui.gif_provider, &format!("{}{}", provider.label(), if several { " \u{25BE}" } else { "" }));
            let _ = xaml::set_content_text(&ui.gif_sticker, if as_sticker { "\u{2714} Figurinha" } else { "Figurinha" });
            let _ = xaml::set_text_block_text(&ui.gif_powered, &format!("Powered by {}", provider.label()));
            let _ = xaml::set_visible(&ui.gif_more, more && !loading);
            if let Err(e) = xaml::set_list_elements(&ui.gif_grid, &cells) {
                log(&format!("grade de GIF: {e}"));
            }
        }
    });
}

fn on_gif_selected() {
    let index = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::selected_index(&ui.gif_grid).ok()));
    let Some(index) = index.and_then(|i| usize::try_from(i).ok()) else { return };
    let Some(peer) = open_peer() else { return };
    // O interruptor vale no toque: mudar durante o download não muda o envio.
    let (item, as_sticker) = GIF.with(|g| {
        let g = g.borrow();
        (g.items.get(index).cloned(), g.as_sticker)
    });
    let Some(item) = item else { return };
    close_gifs();
    if !is_online() {
        notice("sem conexão: o GIF não foi enviado");
        return;
    }
    notice(if as_sticker { "baixando a figurinha..." } else { "baixando o GIF..." });
    let _ = std::thread::Builder::new().name("gif-envio".into()).spawn(move || {
        let result = (|| {
            let url = if as_sticker { &item.sticker } else { &item.send };
            let data = upload::get(url)?;
            if !data.starts_with(b"GIF8") {
                return Err("o provedor não mandou um GIF".to_string());
            }
            if as_sticker {
                let (entry, _) = sticker::add_to_library(&data)?;
                return Ok((peer, entry.path(), true));
            }
            let dir = data_dir().join("Arquivos");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{ATTACH_PREFIX}{}.gif", item.id));
            std::fs::write(&path, &data).map_err(|e| e.to_string())?;
            Ok((peer, path, false))
        })();
        if let Ok(mut v) = GIF_READY.lock() {
            v.push(result);
        }
    });
}

/// No timer: páginas que chegaram e GIFs prontos para enviar.
fn poll_gifs() {
    let pages: Vec<_> = GIF_PAGES.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    for (generation, provider, page, result) in pages {
        apply_gif_page(generation, provider, page, result);
    }
    let ready: Vec<_> = GIF_READY.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    for result in ready {
        match result {
            Ok((peer, path, as_sticker)) => {
                let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(&peer).is_none();
                send_reply_quote(&peer, encrypt_new);
                let sent = can_send_now()
                    && with_session(|sess| {
                        if as_sticker {
                            sess.send_sticker(&peer, &path, encrypt_new)
                        } else {
                            sess.send_file(&peer, &path, encrypt_new)
                        }
                    });
                if !sent {
                    // Baixou, mas a conexão caiu nesse meio-tempo: vai para a fila.
                    if !can_queue() {
                        notice("sem conexão: o GIF não foi enviado");
                    } else if as_sticker {
                        queue_sticker(&peer, &path, encrypt_new);
                        notice("sem conexão: a figurinha vai quando a conexão voltar");
                    } else if queue_file(&peer, &path, encrypt_new) {
                        notice("sem conexão: o GIF vai quando a conexão voltar");
                    } else {
                        notice("sem conexão: o GIF não foi enviado");
                    }
                } else if as_sticker {
                    notice("Figurinha salva");
                }
            }
            Err(e) => {
                log(&format!("GIF: {e}"));
                notice(&format!("não enviei o GIF: {e}"));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Mensagem de voz: grava M4A (AAC), como o Conversations e o Gajim
// ---------------------------------------------------------------------------

/// Gravação mais longa (depois disso termina e envia sozinha).
const VOICE_MAX: Duration = Duration::from_secs(5 * 60);

struct Recording {
    recorder: winrt::VoiceRecorder,
    peer: String,
    /// Quando começou de fato a gravar (depois de abrir o microfone).
    since: Option<std::time::Instant>,
    cancelled: bool,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

fn set_record_bar(text: Option<&str>) {
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            if let Some(t) = text {
                let _ = xaml::set_text_block_text(&ui.record_text, t);
            }
            let _ = xaml::set_visible(&ui.record_bar, text.is_some());
        }
    });
}

/// Microfone (ou ➤ da barra de gravação): começa a gravar; gravando, termina e envia.
fn on_mic() {
    let recording = RECORDING.with(|r| r.borrow().is_some());
    if recording {
        RECORDING.with(|r| {
            if let Some(rec) = r.borrow_mut().as_mut() {
                if let Err(e) = rec.recorder.stop() {
                    log(&format!("voz: parar: {e}"));
                }
            }
        });
        set_record_bar(Some("terminando..."));
        return;
    }
    let Some(peer) = open_peer() else { return };
    let stamp = now_local().format("%Y%m%d-%H%M%S");
    let name = format!("{ATTACH_PREFIX}voz-{stamp}.m4a");
    match winrt::VoiceRecorder::start(&name) {
        Ok(recorder) => {
            RECORDING.with(|r| *r.borrow_mut() = Some(Recording { recorder, peer, since: None, cancelled: false }));
            set_record_bar(Some("abrindo o microfone..."));
        }
        Err(e) => {
            log(&format!("voz: {e}"));
            notice(&mic_error(&e.to_string()));
        }
    }
}

fn cancel_recording() {
    RECORDING.with(|r| {
        if let Some(rec) = r.borrow_mut().as_mut() {
            rec.cancelled = true;
            let _ = rec.recorder.cancel();
        }
    });
    set_record_bar(Some("cancelando..."));
}

/// Erro do microfone em palavras (acesso negado: o Windows pergunta só uma vez).
fn mic_error(e: &str) -> String {
    if e.contains("80070005") || e.to_lowercase().contains("access") {
        "o Windows não deixou usar o microfone: ative em Configurações > Privacidade > Microfone".to_string()
    } else {
        format!("não consegui gravar: {e}")
    }
}

/// No timer: tempo da gravação e o fim (envia o arquivo).
fn poll_recording() {
    let Some(state) = RECORDING.with(|r| r.borrow_mut().as_mut().map(|rec| rec.recorder.poll())) else { return };
    match state {
        Ok(winrt::RecordState::Opening) => {}
        Ok(winrt::RecordState::Recording) => {
            let elapsed = RECORDING.with(|r| {
                let mut r = r.borrow_mut();
                let rec = r.as_mut()?;
                let since = *rec.since.get_or_insert_with(std::time::Instant::now);
                Some(since.elapsed())
            });
            if let Some(elapsed) = elapsed {
                let secs = elapsed.as_secs();
                set_record_bar(Some(&format!("\u{25CF} Gravando {}:{:02}  (toque ➤ para enviar)", secs / 60, secs % 60)));
                if elapsed >= VOICE_MAX {
                    on_mic();
                }
            }
        }
        Ok(winrt::RecordState::Finished(path)) => {
            let rec = RECORDING.with(|r| r.borrow_mut().take());
            set_record_bar(None);
            let Some(rec) = rec else { return };
            match path {
                Some(path) if !rec.cancelled => {
                    let short = rec.since.is_none_or(|s| s.elapsed() < Duration::from_millis(700));
                    if short || std::fs::metadata(&path).map(|m| m.len() < 512).unwrap_or(true) {
                        let _ = std::fs::remove_file(&path);
                        notice("gravação curta demais: toque no microfone, fale e toque em ➤");
                        return;
                    }
                    let encrypt_new = load_setting(OMEMO_DEFAULT, true) && room_info(&rec.peer).is_none();
                    send_reply_quote(&rec.peer, encrypt_new);
                    if can_send_now() && with_session(|sess| sess.send_file(&rec.peer, &path, encrypt_new)) {
                        log("voz: mensagem gravada, enviando");
                        notice("enviando a mensagem de voz...");
                    } else if can_queue() && queue_file(&rec.peer, &path, encrypt_new) {
                        notice("sem conexão: a mensagem de voz vai quando a conexão voltar");
                    } else {
                        notice("sem conexão: a mensagem de voz não foi enviada");
                    }
                }
                Some(path) => {
                    let _ = std::fs::remove_file(path);
                }
                None => {
                    if !rec.cancelled {
                        notice("a gravação não começou (o microfone está em uso?)");
                    }
                }
            }
        }
        Err(e) => {
            RECORDING.with(|r| r.borrow_mut().take());
            set_record_bar(None);
            log(&format!("voz: {e}"));
            notice(&mic_error(&e.to_string()));
        }
    }
}

// ---------------------------------------------------------------------------
// Figurinha a partir de uma foto: recorte quadrado no centro, PNG 512x512
// com a foto em 88% (margem transparente), como o editor do isaCloud
// ---------------------------------------------------------------------------

thread_local! {
    static STICKER_PICK: RefCell<Option<winrt::PendingImagePick>> = const { RefCell::new(None) };
}

fn on_sticker_from_photo() {
    match winrt::PendingImagePick::start("figurinha-foto") {
        Ok(pick) => STICKER_PICK.with(|p| *p.borrow_mut() = Some(pick)),
        Err(e) => notice(&format!("não abri as fotos: {e}")),
    }
}

fn poll_sticker_pick() {
    let Some(result) = STICKER_PICK.with(|p| p.borrow_mut().as_mut().map(|pick| pick.poll())) else { return };
    let path = match result {
        Ok(None) => return,
        Ok(Some(path)) => path,
        Err(e) => {
            log(&format!("figurinha de foto: {e}"));
            None
        }
    };
    STICKER_PICK.with(|p| p.borrow_mut().take());
    let Some(path) = path else { return };
    notice("criando a figurinha...");
    let _ = std::thread::Builder::new().name("figurinha-foto".into()).spawn(move || {
        let result = sticker_png_from_photo(&path).and_then(|png| sticker::add_to_library(&png).map(|(_, new)| new));
        let _ = std::fs::remove_file(&path);
        if let Ok(mut v) = STICKER_SAVES.lock() {
            v.push(result);
        }
    });
}

/// Foto (girada pela EXIF) -> quadrado do centro -> PNG 512x512 transparente.
fn sticker_png_from_photo(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let side = img.width().min(img.height());
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let inner = (512.0 * 0.88) as u32;
    let photo = square.resize_exact(inner, inner, image::imageops::FilterType::Lanczos3).to_rgba8();
    let mut canvas = image::RgbaImage::new(512, 512);
    let offset = i64::from((512 - inner) / 2);
    image::imageops::overlay(&mut canvas, &photo, offset, offset);
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(canvas).write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

// ---------------------------------------------------------------------------
// Editar mensagem enviada (XEP-0308) e aviso de leitura (XEP-0333)
// ---------------------------------------------------------------------------

thread_local! {
    /// Corrigindo: (conversa, id da mensagem no Prose).
    static EDITING: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// Última mensagem avisada como lida, por conversa (não repete o aviso).
    static READ_SENT: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Só texto nosso: arquivo, figurinha e mensagem de voz não se corrigem.
fn can_edit(line: &Line) -> bool {
    let body = line.body.trim();
    let media = !body.contains(char::is_whitespace) && (body.starts_with("https://") || body.starts_with("http://") || body.starts_with("aesgcm://"));
    line.mine && !line.id.is_empty() && !line.sticker && !media && !body.is_empty()
}

fn on_menu_edit() {
    let Some((peer, line)) = menu_line() else { return };
    close_message_menu();
    if !can_edit(&line) {
        return;
    }
    // Com correção na fila, o texto a corrigir é o dela.
    let line = outqueue_here().overlay(&line).map(|l| Line { pending: line.pending, ..l }).unwrap_or(line);
    REPLY.with(|r| *r.borrow_mut() = None);
    EDITING.with(|e| *e.borrow_mut() = Some((peer, line.id.clone())));
    let excerpt: String = summary(&line.body).chars().take(120).collect();
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_block_text(&ui.reply_title, "Editando a mensagem");
            let _ = xaml::set_text_block_text(&ui.reply_text, &excerpt);
            let _ = xaml::set_visible(&ui.reply_bar, true);
            let _ = xaml::set_text_box_text(&ui.input, &line.body);
        }
    });
}

/// Avisa que lemos a conversa até `id` (só uma vez por mensagem). Nas salas o
/// Prose só sincroniza a leitura entre os nossos aparelhos.
fn send_read(peer: &str, id: &str) {
    if !load_setting("avisar_leitura", true) {
        return;
    }
    let repeated = READ_SENT.with(|r| r.borrow().get(peer).is_some_and(|last| last == id));
    if repeated || !is_online() {
        return;
    }
    if with_session(|sess| sess.mark_read(peer, id)) {
        READ_SENT.with(|r| r.borrow_mut().insert(peer.to_string(), id.to_string()));
    }
}

// ---------------------------------------------------------------------------
// Procurar nesta conversa
// ---------------------------------------------------------------------------

thread_local! {
    static SEARCH_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Termo aplicado à conversa (minúsculas).
    static SEARCH_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn toggle_search() {
    if SEARCH_OPEN.with(|o| o.get()) {
        close_search();
        return;
    }
    SEARCH_OPEN.with(|o| o.set(true));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_text_box_text(&ui.search_box, "");
            let _ = xaml::set_visible(&ui.search_bar, true);
        }
    });
}

fn close_search() {
    SEARCH_OPEN.with(|o| o.set(false));
    let had = SEARCH_TEXT.with(|f| !std::mem::take(&mut *f.borrow_mut()).is_empty());
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.search_bar, false);
        }
    });
    if had {
        render_conversation();
    }
}

/// No timer: aplica o que foi digitado na busca (a partir de 2 letras).
fn poll_search() {
    if !SEARCH_OPEN.with(|o| o.get()) {
        return;
    }
    let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.search_box).ok())).unwrap_or_default();
    let text = text.trim().to_lowercase();
    let text = if text.chars().count() >= 2 { text } else { String::new() };
    if SEARCH_TEXT.with(|f| *f.borrow() != text) {
        SEARCH_TEXT.with(|f| *f.borrow_mut() = text);
        render_conversation();
    }
}

/// Só as mensagens com o termo (no texto ou no autor), da mais antiga à mais nova.
fn search_results_xaml(conv: &Conversation, filter: &str) -> Vec<String> {
    let mut items = Vec::new();
    for (index, entry) in conv.entries.iter().enumerate() {
        if let Entry::Message(line) = entry {
            let author = line.author.as_deref().unwrap_or_default().to_lowercase();
            if line.body.to_lowercase().contains(filter) || author.contains(filter) {
                items.push(separator_xaml(&day_label(line.stamp)));
                items.push(bubble_xaml(line, index));
            }
        }
    }
    let count = items.len() / 2;
    let head = match count {
        0 => "nenhuma mensagem com esse termo (só as já carregadas nesta conversa)".to_string(),
        1 => "1 mensagem encontrada".to_string(),
        n => format!("{n} mensagens encontradas"),
    };
    items.insert(0, separator_xaml(&head));
    items
}

// ---------------------------------------------------------------------------
// Silenciar uma conversa ou sala (a vigia e o app não avisam; o bloco conta)
// ---------------------------------------------------------------------------

fn muted_file() -> std::path::PathBuf {
    data_dir().join("silenciadas.txt")
}

pub(crate) fn is_muted(peer: &str) -> bool {
    let peer = peer.trim().to_lowercase();
    std::fs::read_to_string(muted_file()).unwrap_or_default().lines().any(|l| l.trim() == peer)
}

fn set_muted(peer: &str, on: bool) {
    let peer = peer.trim().to_lowercase();
    let mut list: Vec<String> = std::fs::read_to_string(muted_file())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && *l != peer)
        .collect();
    if on {
        list.push(peer);
    }
    let text: String = list.iter().map(|l| format!("{l}\n")).collect();
    if let Err(e) = std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(muted_file(), text)) {
        log(&format!("silenciadas.txt: {e}"));
    }
}

fn mute_label(peer: &str) -> &'static str {
    if is_muted(peer) {
        "\u{1F514} Voltar a avisar desta conversa"
    } else {
        "\u{1F515} Silenciar avisos desta conversa"
    }
}

/// Botão dos dados da sala: mostra os avisos dela e troca a cada toque
/// (menções, todas, nenhum), no lugar do comando /avisos.
fn alerts_label(peer: &str) -> String {
    let (what, own) = match load_alerts().get(peer).copied() {
        Some(a) => (a, true),
        None => (default_room_alerts(), false),
    };
    let text = alerts_text(what);
    let from = if own { "" } else { " (padrão)" };
    format!("\u{1F514} Avisos desta sala: {text}{from}\nToque para mudar")
}

fn cycle_room_alerts() {
    let Some(peer) = open_peer() else { return };
    if room_info(&peer).is_none() {
        return;
    }
    let next = match room_alerts(&peer) {
        Alerts::Mentions => Alerts::All,
        Alerts::All => Alerts::None,
        Alerts::None => Alerts::Mentions,
    };
    set_room_alerts(&peer, next);
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_content_text(&ui.info_alerts, &alerts_label(&peer));
        }
    });
    refresh_lists();
}

fn toggle_mute() {
    let Some(peer) = open_peer() else { return };
    let on = !is_muted(&peer);
    set_muted(&peer, on);
    notice(if on { "conversa silenciada: sem avisos (o bloco ainda conta)" } else { "avisos desta conversa ligados de novo" });
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_content_text(&ui.info_mute, mute_label(&peer));
        }
    });
    refresh_lists();
}

// ---------------------------------------------------------------------------
// Menções nas salas: "@" sugere quem está na sala
// ---------------------------------------------------------------------------

thread_local! {
    /// Apelidos sugeridos agora (na ordem da lista).
    static MENTIONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// O "@algo" que está sendo digitado no fim do texto.
fn mention_prefix(text: &str) -> Option<&str> {
    let word = text.rsplit(char::is_whitespace).next()?;
    word.strip_prefix('@')
}

fn poll_mentions() {
    let Some(peer) = open_peer() else { return };
    let candidates: Vec<String> = room_info(&peer)
        .map(|room| {
            let text = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::text_box_text(&ui.input).ok())).unwrap_or_default();
            let Some(prefix) = mention_prefix(&text).map(str::to_lowercase) else { return Vec::new() };
            let mut names: Vec<String> = room
                .participants
                .iter()
                .filter(|p| !p.contains("(você)"))
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty() && *p != room.nick && p.to_lowercase().starts_with(&prefix))
                .collect();
            names.sort_by_key(|n| n.to_lowercase());
            names.dedup();
            names.truncate(6);
            names
        })
        .unwrap_or_default();
    if MENTIONS.with(|m| *m.borrow() == candidates) {
        return;
    }
    let items: Vec<String> = candidates
        .iter()
        .map(|n| {
            format!(
                r##"<TextBlock {XMLNS} Text="@{}" FontSize="15" Foreground="{}" Padding="4,6"/>"##,
                escape(n),
                author_color(n)
            )
        })
        .collect();
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_list_elements(&ui.mention_list, &items);
            let _ = xaml::set_visible(&ui.mention_bar, !items.is_empty());
        }
    });
    MENTIONS.with(|m| *m.borrow_mut() = candidates);
}

/// Tocou num apelido: troca o "@..." do fim do texto por "@apelido ".
fn on_mention_selected() {
    let index = STATE.with(|s| s.borrow().ui.as_ref().and_then(|ui| xaml::selected_index(&ui.mention_list).ok()));
    let Some(index) = index.and_then(|i| usize::try_from(i).ok()) else { return };
    let Some(nick) = MENTIONS.with(|m| m.borrow().get(index).cloned()) else { return };
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let text = xaml::text_box_text(&ui.input).unwrap_or_default();
            if let Some(prefix) = mention_prefix(&text) {
                let keep = &text[..text.len() - prefix.len() - 1];
                let _ = xaml::set_text_box_text(&ui.input, &format!("{keep}@{nick} "));
            }
            let _ = xaml::set_visible(&ui.mention_bar, false);
        }
    });
    MENTIONS.with(|m| m.borrow_mut().clear());
}

// ---------------------------------------------------------------------------
// Prévia de link: título, descrição e foto da página (Open Graph ou <title>)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct LinkPreview {
    title: String,
    description: String,
    image: String,
}

/// endereço -> None (buscando) ou Some(prévia; título vazio = sem prévia).
static PREVIEWS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Option<LinkPreview>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Primeiro endereço de página no texto (arquivo e foto já têm desenho próprio).
fn first_page_link(body: &str) -> Option<String> {
    let url = body
        .split(char::is_whitespace)
        .map(|w| w.trim_end_matches(['.', ',', ')', ']', '!', '?', ';', ':', '"', '\'']))
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))?;
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next().unwrap_or_default();
    let ext = last.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let file = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "pdf", "zip", "mp4", "3gp", "txt"].contains(&ext.as_str())
        || AUDIO_EXTS.contains(&ext.as_str());
    (!file && url.len() > 10).then(|| url.to_string())
}

fn preview_cache_path(url: &str) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    data_dir().join("Previas").join(format!("{:016x}.json", hasher.finish()))
}

fn link_preview_xaml(body: &str) -> String {
    if !load_setting("previa_links", true) {
        return String::new();
    }
    let Some(url) = first_page_link(body) else { return String::new() };
    let known = PREVIEWS.lock().ok().and_then(|p| p.get(&url).cloned());
    let preview = match known {
        Some(Some(p)) => p,
        Some(None) => return String::new(),
        None => {
            // Já buscada antes (arquivo), ou buscar agora numa thread.
            if let Some(p) = std::fs::read_to_string(preview_cache_path(&url)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
                let p = LinkPreview {
                    title: p["title"].as_str().unwrap_or_default().into(),
                    description: p["description"].as_str().unwrap_or_default().into(),
                    image: p["image"].as_str().unwrap_or_default().into(),
                };
                if let Ok(mut m) = PREVIEWS.lock() {
                    m.insert(url.clone(), Some(p.clone()));
                }
                p
            } else {
                start_preview(url);
                return String::new();
            }
        }
    };
    if preview.title.is_empty() {
        return String::new();
    }
    let image = if preview.image.starts_with("https://") {
        format!(r##"<Image Source="{}" MaxHeight="140" Stretch="UniformToFill" Margin="0,0,0,4"/>"##, escape(&preview.image))
    } else {
        String::new()
    };
    let description = if preview.description.is_empty() {
        String::new()
    } else {
        format!(
            r##"<TextBlock Text="{}" FontSize="12" Foreground="#C8C8C8" TextWrapping="Wrap" MaxLines="2" TextTrimming="CharacterEllipsis"/>"##,
            escape(&preview.description)
        )
    };
    let card = format!(
        r##"<Border BorderBrush="#9A9A9A" BorderThickness="2,0,0,0" Padding="8,2,0,2" Margin="0,6,0,0">
             <StackPanel>
               {image}
               <TextBlock Text="{}" FontSize="13" FontWeight="SemiBold" Foreground="White" TextWrapping="Wrap" MaxLines="2" TextTrimming="CharacterEllipsis"/>
               {description}
             </StackPanel>
           </Border>"##,
        escape(&preview.title)
    );
    // Tocar na prévia abre a página (o mesmo filtro dos links do texto).
    if linked_inlines(&url).is_some() {
        format!(
            r##"<HyperlinkButton NavigateUri="{}" Padding="0" HorizontalAlignment="Stretch" HorizontalContentAlignment="Stretch">{card}</HyperlinkButton>"##,
            escape(&url)
        )
    } else {
        card
    }
}

fn start_preview(url: String) {
    if let Ok(mut m) = PREVIEWS.lock() {
        if m.contains_key(&url) {
            return;
        }
        m.insert(url.clone(), None);
    }
    let _ = std::thread::Builder::new().name("previa".into()).spawn(move || {
        let preview = upload::get_page(&url, 256 * 1024).map(|html| parse_preview(&html, &url)).unwrap_or_default();
        let path = preview_cache_path(&url);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let value = serde_json::json!({ "title": preview.title, "description": preview.description, "image": preview.image });
        let _ = std::fs::write(&path, value.to_string());
        let found = !preview.title.is_empty();
        if let Ok(mut m) = PREVIEWS.lock() {
            m.insert(url, Some(preview));
        }
        if found {
            MEDIA_READY.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    });
}

/// og:title / <title>, og:description / description, og:image (endereço absoluto).
fn parse_preview(html: &str, url: &str) -> LinkPreview {
    let lower = html.to_lowercase();
    let meta = |names: &[&str]| -> String {
        for name in names {
            for attr in ["property", "name"] {
                for quote in ['"', '\''] {
                    let needle = format!("{attr}={quote}{name}{quote}");
                    let Some(at) = lower.find(&needle) else { continue };
                    let start = lower[..at].rfind('<').unwrap_or(at);
                    let end = lower[at..].find('>').map(|e| at + e).unwrap_or(lower.len());
                    let tag = &html[start..end];
                    let tag_lower = &lower[start..end];
                    for q in ['"', '\''] {
                        let key = format!("content={q}");
                        if let Some(c) = tag_lower.find(&key) {
                            let rest = &tag[c + key.len()..];
                            if let Some(close) = rest.find(q) {
                                return decode_entities(&rest[..close]);
                            }
                        }
                    }
                }
            }
        }
        String::new()
    };
    let mut title = meta(&["og:title", "twitter:title"]);
    if title.is_empty() {
        if let (Some(a), Some(b)) = (lower.find("<title"), lower.find("</title>")) {
            if let Some(gt) = lower[a..].find('>') {
                if a + gt + 1 <= b {
                    title = decode_entities(html[a + gt + 1..b].trim());
                }
            }
        }
    }
    let description = meta(&["og:description", "description", "twitter:description"]);
    let mut image = meta(&["og:image", "twitter:image"]);
    if image.starts_with("//") {
        image = format!("https:{image}");
    } else if image.starts_with('/') {
        let origin: String = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        image = format!("{origin}{image}");
    }
    let clip = |s: String, n: usize| -> String { s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect() };
    LinkPreview { title: clip(title, 140), description: clip(description, 220), image }
}

fn decode_entities(text: &str) -> String {
    let mut out = text
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    // &#NNN; e &#xHH;
    while let Some(start) = out.find("&#") {
        let Some(end) = out[start..].find(';').map(|e| start + e) else { break };
        let code = &out[start + 2..end];
        let value = if let Some(hex) = code.strip_prefix(['x', 'X']) { u32::from_str_radix(hex, 16).ok() } else { code.parse().ok() };
        match value.and_then(char::from_u32) {
            Some(c) => out.replace_range(start..=end, &c.to_string()),
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod extras_tests {
    use super::*;

    #[test]
    fn codigo_entre_crases() {
        for t in ["`código`", "veja `código` aqui", "`a b`."] {
            let out = rich_inlines(t).unwrap_or_default();
            assert!(out.contains(CODE_FONT) && !out.contains('`'), "{t}: {out}");
        }
    }

    #[test]
    fn data_ao_rolar() {
        let now = Utc::now().timestamp();
        assert!(scroll_label(now).starts_with("Hoje \u{2022} "));
        assert!(scroll_label(now - 10 * 86400).contains('/'));
    }

    #[test]
    fn changelog_do_app() {
        assert!(CHANGELOG.starts_with("Em teste"), "{}", &CHANGELOG[..60]);
        assert!(CHANGELOG.contains("\n2026-11-15\n") && CHANGELOG.lines().count() > 100);
        for bad in ["**", "](", "`", "🧪", "CLAUDE", "<img", "Testes no aparelho em fotos"] {
            assert!(!CHANGELOG.contains(bad), "sobrou {bad}");
        }
    }

    #[test]
    fn saslprep_da_senha() {
        // ASCII fica igual; espaço especial vira espaço; acento separado junta.
        assert_eq!(stringprep::saslprep("1234 Ab!").unwrap(), "1234 Ab!");
        assert_eq!(stringprep::saslprep("a\u{00A0}b").unwrap(), "a b");
        assert_eq!(stringprep::saslprep("e\u{0301}").unwrap(), "\u{00E9}");
        assert_eq!(stringprep::saslprep("a\u{00AD}b").unwrap(), "ab");
        let s = password_shape(" x\u{00E9}", "x");
        assert!(s.contains("3 caracteres") && s.contains("1 fora") && s.contains("pontas: sim") && s.contains("mudou: sim"));
    }

    #[test]
    fn previa_le_open_graph_e_title() {
        let html = r#"<html><head><title>Página &amp; teste</title>
            <meta property="og:title" content="Título OG &#233;">
            <meta name="description" content='Descrição aqui'>
            <meta property="og:image" content="/img/capa.png"></head></html>"#;
        let p = parse_preview(html, "https://exemplo.org/artigo/1");
        assert_eq!(p.title, "Título OG é");
        assert_eq!(p.description, "Descrição aqui");
        assert_eq!(p.image, "https://exemplo.org/img/capa.png");
        let p = parse_preview("<title>Só título</title>", "https://x.org");
        assert_eq!(p.title, "Só título");
    }

    #[test]
    fn link_de_pagina_e_nao_de_arquivo() {
        assert_eq!(first_page_link("olha isso https://xmpp.org/extensions/ legal").as_deref(), Some("https://xmpp.org/extensions/"));
        assert_eq!(first_page_link("https://up.x/foto.jpg"), None);
        assert_eq!(first_page_link("https://up.x/voz.m4a"), None);
        assert_eq!(first_page_link("sem link"), None);
    }

    #[test]
    fn mencao_no_fim_do_texto() {
        assert_eq!(mention_prefix("oi @an"), Some("an"));
        assert_eq!(mention_prefix("@"), Some(""));
        assert_eq!(mention_prefix("oi ana"), None);
    }
}

// ---------------------------------------------------------------------------
// Barra de digitar: clipe com os anexos em grade; microfone vira enviar
// ---------------------------------------------------------------------------

thread_local! {
    static ATTACH_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Último estado mostrado: true = botão de enviar, false = microfone.
    static SEND_SHOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn toggle_attach() {
    if ATTACH_OPEN.with(|o| o.get()) {
        close_attach();
        return;
    }
    if open_peer().is_none() {
        return;
    }
    close_stickers();
    close_gifs();
    ATTACH_OPEN.with(|o| o.set(true));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.attach_panel, true);
        }
    });
}

fn close_attach() {
    ATTACH_OPEN.with(|o| o.set(false));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.attach_panel, false);
        }
    });
}

/// Campo vazio: microfone; com texto (ou corrigindo uma mensagem): enviar.
fn poll_compose() {
    let recording = RECORDING.with(|r| r.borrow().is_some());
    let editing = EDITING.with(|e| e.borrow().is_some());
    let show_send = STATE.with(|s| {
        s.borrow().ui.as_ref().map(|ui| {
            let text = xaml::text_box_text(&ui.input).unwrap_or_default();
            editing || (!recording && !text.trim().is_empty())
        })
    });
    let Some(show_send) = show_send else { return };
    if SEND_SHOWN.with(|v| v.get()) == Some(show_send) {
        return;
    }
    SEND_SHOWN.with(|v| v.set(Some(show_send)));
    STATE.with(|s| {
        if let Some(ui) = s.borrow().ui.as_ref() {
            let _ = xaml::set_visible(&ui.send_button, show_send);
            let _ = xaml::set_visible(&ui.mic_button, !show_send);
        }
    });
}
