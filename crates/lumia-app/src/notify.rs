// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Live tile, contador (badge) e notificações (toast) pela ABI do WinRT.
//!
//! Tradução do `TileService` em C# de `Layout/C para atualizar a live tile.txt`:
//! o mesmo XML adaptativo (blocos médio, largo e grande), a fila de
//! notificações (o bloco gira pelas últimas mensagens) e o número no canto.
//! Todo texto vindo de fora passa por [`escape_xml`] antes de entrar no XML.

use crate::winrt::{activate, check, factory, ComPtr, HString, Result, GUID, HRESULT, HSTRING, Ptr};
use std::ptr::null_mut;

const IID_IXMLDOCUMENT: GUID = GUID::from_u128(0xf7f3a506_1e87_42d6_bcfb_b8c809fa5494);
const IID_IXMLDOCUMENTIO: GUID = GUID::from_u128(0x6cd0e74e_ee65_4489_9ebf_ca43e87ba637);
const IXMLDOCUMENTIO_LOADXML: usize = 6;

const IID_ITILENOTIFICATIONFACTORY: GUID = GUID::from_u128(0xc6abdd6e_4928_46c8_bdbf_81a047dea0d4);
const IID_ITILEUPDATEMANAGERSTATICS: GUID = GUID::from_u128(0xda159e5d_3ea9_4986_8d84_b09d5e12276d);
const ITILEUPDATER_UPDATE: usize = 6;
const ITILEUPDATER_CLEAR: usize = 7;
const ITILEUPDATER_ENABLENOTIFICATIONQUEUE: usize = 8;

const IID_IBADGENOTIFICATIONFACTORY: GUID = GUID::from_u128(0xedf255ce_0618_4d59_948a_5a61040c52f9);
const IID_IBADGEUPDATEMANAGERSTATICS: GUID = GUID::from_u128(0x33400faa_6dd5_4105_aebc_9b50fca492da);
const IBADGEUPDATER_UPDATE: usize = 6;
const IBADGEUPDATER_CLEAR: usize = 7;

const IID_ITOASTNOTIFICATIONFACTORY: GUID = GUID::from_u128(0x04124b20_82c6_4229_b109_fd9ed4662b53);
const IID_ITOASTNOTIFICATIONMANAGERSTATICS: GUID = GUID::from_u128(0x50ac103f_d235_4598_bbef_98fe4d1a3ad4);
const ITOASTNOTIFIER_SHOW: usize = 6;
const IID_ITOASTNOTIFICATIONMANAGERSTATICS2: GUID = GUID::from_u128(0x7ab93c52_0e48_4750_ba9d_1a4113981847);
const ITOASTNOTIFICATIONMANAGERSTATICS2_GET_HISTORY: usize = 6;
const ITOASTNOTIFICATIONHISTORY_CLEAR: usize = 11;

/// Todas as fábricas e "managers" acima ficam na posição 6.
const FIRST_METHOD: usize = 6;

/// Escapa texto para dentro de um XML de notificação (o equivalente ao
/// `SecurityElement.Escape` do C#; essencial com mensagens XMPP).
pub fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Windows.Data.Xml.Dom.XmlDocument com o texto carregado.
fn xml_document(xml: &str) -> Result<ComPtr> {
    let doc = activate("Windows.Data.Xml.Dom.XmlDocument", &IID_IXMLDOCUMENT)?;
    let io = doc.cast(&IID_IXMLDOCUMENTIO, "IXmlDocumentIO")?;
    let load: extern "system" fn(Ptr, HSTRING) -> HRESULT = unsafe { std::mem::transmute(io.slot(IXMLDOCUMENTIO_LOADXML)) };
    let text = HString::new(xml)?;
    check(load(io.0, text.0), "XmlDocument.LoadXml")?;
    Ok(doc)
}

/// Chama `Create*(xml)` de uma fábrica de notificação.
fn create_notification(class: &str, iid: &GUID, xml: &str) -> Result<ComPtr> {
    let doc = xml_document(xml)?;
    let f = factory(class, iid)?;
    let create: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(f.slot(FIRST_METHOD)) };
    let mut out = null_mut();
    check(create(f.0, doc.0, &mut out), "Create*Notification")?;
    Ok(ComPtr(out))
}

/// `Create*UpdaterForApplication()` / `CreateToastNotifier()`.
fn updater(class: &str, iid: &GUID) -> Result<ComPtr> {
    factory(class, iid)?.get_ptr(FIRST_METHOD, "Create*Updater")
}

fn call_with(target: &ComPtr, index: usize, arg: &ComPtr, what: &'static str) -> Result<()> {
    let f: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(target.slot(index)) };
    check(f(target.0, arg.0), what)
}

fn call(target: &ComPtr, index: usize, what: &'static str) -> Result<()> {
    let f: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(target.slot(index)) };
    check(f(target.0), what)
}

const IID_ITOASTNOTIFICATION2: GUID = GUID::from_u128(0x9dfb9fd1_143a_490e_90bf_b9fba7132de7);
const ITOASTNOTIFICATION2_PUT_TAG: usize = 6;
const ITOASTNOTIFICATION2_PUT_GROUP: usize = 8;
const ITOASTNOTIFICATION2_PUT_SUPPRESSPOPUP: usize = 10;

/// Live tile com a última mensagem (blocos médio, largo e grande) e o número
/// de mensagens não lidas no canto. Com a fila ligada, o bloco gira pelas
/// últimas cinco mensagens.
pub fn update_tile(sender: &str, message: &str, unread: u32) -> Result<()> {
    update_tile_for(sender, message, unread, None)
}

/// Como [`update_tile`]; tocar no bloco abre o app com `launch` como
/// argumento (ex.: a conversa da mensagem). Windows 10 1607+.
pub fn update_tile_for(sender: &str, message: &str, unread: u32, launch: Option<&str>) -> Result<()> {
    let sender = escape_xml(&crate::emoji::displayable(sender));
    let message = escape_xml(&crate::emoji::displayable(message));
    let args = launch.map(|l| format!(" arguments='{}'", escape_xml(l))).unwrap_or_default();
    let xml = format!(
        "<tile><visual branding='nameAndLogo'>\
           <binding template='TileMedium' hint-textStacking='center'{args}>\
             <text hint-style='base' hint-maxLines='1'>{sender}</text>\
             <text hint-style='captionSubtle' hint-wrap='true' hint-maxLines='2'>{message}</text>\
           </binding>\
           <binding template='TileWide' hint-textStacking='center'{args}>\
             <text hint-style='subtitle' hint-maxLines='1'>{sender}</text>\
             <text hint-style='bodySubtle' hint-wrap='true' hint-maxLines='2'>{message}</text>\
           </binding>\
           <binding template='TileLarge' hint-textStacking='center'{args}>\
             <text hint-style='subtitle' hint-maxLines='1'>{sender}</text>\
             <text hint-style='bodySubtle' hint-wrap='true' hint-maxLines='4'>{message}</text>\
           </binding>\
         </visual></tile>"
    );
    let notification = create_notification("Windows.UI.Notifications.TileNotification", &IID_ITILENOTIFICATIONFACTORY, &xml)?;
    let tile = updater("Windows.UI.Notifications.TileUpdateManager", &IID_ITILEUPDATEMANAGERSTATICS)?;
    tile.put_bool(ITILEUPDATER_ENABLENOTIFICATIONQUEUE, true, "TileUpdater.EnableNotificationQueue")?;
    call_with(&tile, ITILEUPDATER_UPDATE, &notification, "TileUpdater.Update")?;
    set_badge(unread)
}

/// Número no canto do bloco (0 apaga).
pub fn set_badge(count: u32) -> Result<()> {
    let badge = updater("Windows.UI.Notifications.BadgeUpdateManager", &IID_IBADGEUPDATEMANAGERSTATICS)?;
    if count == 0 {
        return call(&badge, IBADGEUPDATER_CLEAR, "BadgeUpdater.Clear");
    }
    let xml = format!("<badge value='{count}'/>");
    let notification = create_notification("Windows.UI.Notifications.BadgeNotification", &IID_IBADGENOTIFICATIONFACTORY, &xml)?;
    call_with(&badge, IBADGEUPDATER_UPDATE, &notification, "BadgeUpdater.Update")
}

/// Volta o bloco ao normal (logo) e apaga o número.
pub fn clear_tile() -> Result<()> {
    let tile = updater("Windows.UI.Notifications.TileUpdateManager", &IID_ITILEUPDATEMANAGERSTATICS)?;
    call(&tile, ITILEUPDATER_CLEAR, "TileUpdater.Clear")?;
    set_badge(0)
}

/// Tira da central de ações as notificações do app (ex.: depois de lidas).
pub fn clear_toasts() -> Result<()> {
    let statics = factory("Windows.UI.Notifications.ToastNotificationManager", &IID_ITOASTNOTIFICATIONMANAGERSTATICS2)?;
    let history = statics.get_ptr(ITOASTNOTIFICATIONMANAGERSTATICS2_GET_HISTORY, "ToastNotificationManager.History")?;
    call(&history, ITOASTNOTIFICATIONHISTORY_CLEAR, "ToastNotificationHistory.Clear")
}

/// Notificação na tela (toast): título e texto. Tocar abre o app.
pub fn show_toast(title: &str, body: &str) -> Result<()> {
    show_toast_for(title, body, None)
}

/// Como [`show_toast`]; tocar abre o app com `launch` como argumento.
pub fn show_toast_for(title: &str, body: &str, launch: Option<&str>) -> Result<()> {
    show_toast_tagged(title, body, launch, None, false)
}

/// Toast com etiqueta: um novo com a mesma `tag` substitui o anterior na
/// central de ações. `quiet`: sem banner (só atualiza a central), para uma
/// rajada de mensagens não virar uma fila de banners lentos.
pub fn show_toast_tagged(title: &str, body: &str, launch: Option<&str>, tag: Option<&str>, quiet: bool) -> Result<()> {
    let launch = launch.map(|l| format!(" launch='{}'", escape_xml(l))).unwrap_or_default();
    let xml = format!(
        "<toast{launch}><visual><binding template='ToastGeneric'>\
           <text>{}</text><text>{}</text>\
         </binding></visual></toast>",
        escape_xml(&crate::emoji::displayable(title)),
        escape_xml(&crate::emoji::displayable(body))
    );
    let notification = create_notification("Windows.UI.Notifications.ToastNotification", &IID_ITOASTNOTIFICATIONFACTORY, &xml)?;
    if tag.is_some() || quiet {
        // IToastNotification2 (1511+): Tag, Group, SuppressPopup. Se falhar,
        // o toast sai do jeito normal.
        if let Ok(t2) = notification.cast(&IID_ITOASTNOTIFICATION2, "IToastNotification2") {
            if let Some(tag) = tag {
                let _ = t2.put_string(ITOASTNOTIFICATION2_PUT_TAG, tag, "ToastNotification.Tag");
                let _ = t2.put_string(ITOASTNOTIFICATION2_PUT_GROUP, "mensagens", "ToastNotification.Group");
            }
            if quiet {
                let _ = t2.put_bool(ITOASTNOTIFICATION2_PUT_SUPPRESSPOPUP, true, "ToastNotification.SuppressPopup");
            }
        }
    }
    let notifier = updater("Windows.UI.Notifications.ToastNotificationManager", &IID_ITOASTNOTIFICATIONMANAGERSTATICS)?;
    call_with(&notifier, ITOASTNOTIFIER_SHOW, &notification, "ToastNotifier.Show")
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_xml_from_messages() {
        assert_eq!(super::escape_xml("<b>Ana & 'Bia'</b>"), "&lt;b&gt;Ana &amp; &apos;Bia&apos;&lt;/b&gt;");
    }
}
