// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! O mínimo de WinRT para um app UWP sem XAML, chamado direto pela ABI (COM).
//!
//! Sem crates de bindings de propósito: `windows`/`windows-sys` não geram tudo
//! para ARM32, e cada dependência nova precisa ser testada no Lumia antes.
//!
//! GUIDs e posições na vtable conferidos contra os headers do Windows SDK
//! 10.0.22621 (Include/.../winrt/windows.applicationmodel.core.h,
//! windows.ui.core.h, windows.ui.popups.h). As posições 0-5 são sempre
//! IUnknown (QueryInterface, AddRef, Release) e IInspectable (GetIids,
//! GetRuntimeClassName, GetTrustLevel).

#![allow(clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::ptr::null_mut;

pub type HRESULT = i32;
pub type HSTRING = *mut c_void;
pub type Ptr = *mut c_void;

pub const S_OK: HRESULT = 0;
pub const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
pub const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

impl GUID {
    pub const fn from_u128(v: u128) -> Self {
        Self {
            d1: (v >> 96) as u32,
            d2: (v >> 80) as u16,
            d3: (v >> 64) as u16,
            d4: (v as u64).to_be_bytes(),
        }
    }

    pub const fn to_u128(self) -> u128 {
        ((self.d1 as u128) << 96) | ((self.d2 as u128) << 80) | ((self.d3 as u128) << 64) | u64::from_be_bytes(self.d4) as u128
    }
}

impl std::fmt::Debug for GUID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:032x}", self.to_u128())
    }
}

pub const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
pub const IID_IINSPECTABLE: GUID = GUID::from_u128(0xaf86e2e0_b12d_4c6a_9c5a_d7aa65101e90);
pub const IID_IAGILEOBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
pub const IID_IFRAMEWORKVIEWSOURCE: GUID = GUID::from_u128(0xcd770614_65c4_426c_9494_34fc43554862);
pub const IID_IFRAMEWORKVIEW: GUID = GUID::from_u128(0xfaab5cd0_8924_45ac_ad0f_a08fae5d0324);
pub const IID_ICOREAPPLICATION: GUID = GUID::from_u128(0x0aacf7a4_5e1d_49df_8034_fb6a68bc5ed1);
pub const IID_ICOREWINDOWSTATIC: GUID = GUID::from_u128(0x4d239005_3c2a_41b1_9022_536bb9cf93b1);
pub const IID_IMESSAGEDIALOGFACTORY: GUID = GUID::from_u128(0x2d161777_a66f_4ea5_bb87_793ffa4941f2);
// windows.security.credentials.ui.h / windows.security.credentials.h / asyncinfo.h
pub const IID_ICREDENTIALPICKERSTATICS: GUID = GUID::from_u128(0xaa3a5c73_c9ea_4782_99fb_e6d7e938e12d);
pub const IID_ICREDENTIALPICKEROPTIONS: GUID = GUID::from_u128(0x965a0b4c_95fa_467f_992b_0b22e5859bf6);
pub const IID_IPASSWORDVAULT: GUID = GUID::from_u128(0x61fd2c0b_c8d4_48c1_a54f_bc5a64205af2);
pub const IID_ICREDENTIALFACTORY: GUID = GUID::from_u128(0x54ef13a1_bf26_47b5_97dd_de779b7cad58);
pub const IID_IASYNCINFO: GUID = GUID::from_u128(0x00000036_0000_0000_c000_000000000046);

// Posições na vtable (ver o cabeçalho do arquivo).
const ICOREAPPLICATION_RUN: usize = 13;
const ICOREWINDOWSTATIC_GETFORCURRENTTHREAD: usize = 6;
const ICOREWINDOW_GET_DISPATCHER: usize = 9;
const ICOREWINDOW_ACTIVATE: usize = 18;
const ICOREDISPATCHER_PROCESSEVENTS: usize = 7;
const IMESSAGEDIALOGFACTORY_CREATEWITHTITLE: usize = 7;
const IMESSAGEDIALOG_SHOWASYNC: usize = 15;
const IUNKNOWN_QUERYINTERFACE: usize = 0;
const IUNKNOWN_RELEASE: usize = 2;
const ICREDENTIALPICKERSTATICS_PICKWITHOPTIONSASYNC: usize = 6;
const ICREDENTIALPICKEROPTIONS_PUT_CAPTION: usize = 6;
const ICREDENTIALPICKEROPTIONS_PUT_MESSAGE: usize = 8;
const ICREDENTIALPICKEROPTIONS_PUT_TARGETNAME: usize = 12;
const ICREDENTIALPICKEROPTIONS_PUT_AUTHENTICATIONPROTOCOL: usize = 14;
const ICREDENTIALPICKEROPTIONS_PUT_ALWAYSDISPLAYDIALOG: usize = 20;
const ICREDENTIALPICKEROPTIONS_PUT_CALLERSAVESCREDENTIAL: usize = 22;
const ICREDENTIALPICKEROPTIONS_PUT_CREDENTIALSAVEOPTION: usize = 24;
/// AuthenticationProtocol.Basic: a senha volta como foi digitada. Com o padrão
/// (Negotiate) o Windows pode devolvê-la protegida (CredProtect, começa com "@@").
const AUTHENTICATION_PROTOCOL_BASIC: i32 = 0;
/// CredentialSaveOption.Hidden: o app guarda no próprio cofre, sem a opção do sistema.
const CREDENTIAL_SAVE_OPTION_HIDDEN: i32 = 2;
const ICREDENTIALPICKERRESULTS_GET_ERRORCODE: usize = 6;
const ICREDENTIALPICKERRESULTS_GET_DOMAINNAME: usize = 10;
const ICREDENTIALPICKERRESULTS_GET_USERNAME: usize = 11;
const ICREDENTIALPICKERRESULTS_GET_PASSWORD: usize = 12;
const IASYNCINFO_GET_STATUS: usize = 7;
const IASYNCINFO_GET_ERRORCODE: usize = 8;
/// IAsyncOperation<T>: put_Completed 6, get_Completed 7, GetResults 8.
const IASYNCOPERATION_GETRESULTS: usize = 8;
const IPASSWORDVAULT_ADD: usize = 6;
const IPASSWORDVAULT_REMOVE: usize = 7;
const IPASSWORDVAULT_FINDALLBYRESOURCE: usize = 9;
const IPASSWORDCREDENTIAL_GET_USERNAME: usize = 8;
const IPASSWORDCREDENTIAL_GET_PASSWORD: usize = 10;
const IPASSWORDCREDENTIAL_RETRIEVEPASSWORD: usize = 12;
const ICREDENTIALFACTORY_CREATEPASSWORDCREDENTIAL: usize = 6;
/// IVectorView<T>: GetAt 6, get_Size 7.
const IVECTORVIEW_GETAT: usize = 6;
const IVECTORVIEW_GET_SIZE: usize = 7;

/// CoreProcessEventsOption.ProcessAllIfPresent / ProcessUntilQuit
const PROCESS_ALL_IF_PRESENT: i32 = 0;
const PROCESS_UNTIL_QUIT: i32 = 2;
/// AsyncStatus
const ASYNC_STARTED: i32 = 0;
const ASYNC_COMPLETED: i32 = 1;
const ASYNC_CANCELED: i32 = 2;
/// HRESULT_FROM_WIN32(ERROR_NOT_FOUND): o cofre não tem nada para o recurso.
pub const E_NOT_FOUND: HRESULT = 0x8007_0490_u32 as i32;
/// RO_INIT_MULTITHREADED (o que o C++/WinRT usa antes de CoreApplication::Run).
const RO_INIT_MULTITHREADED: i32 = 1;

#[link(name = "windowsapp")]
extern "system" {
    fn RoInitialize(init_type: i32) -> HRESULT;
    fn RoGetActivationFactory(class_id: HSTRING, iid: *const GUID, factory: *mut Ptr) -> HRESULT;
    fn RoActivateInstance(class_id: HSTRING, instance: *mut Ptr) -> HRESULT;
    fn WindowsCreateString(source: *const u16, length: u32, string: *mut HSTRING) -> HRESULT;
    fn WindowsDeleteString(string: HSTRING) -> HRESULT;
    fn WindowsGetStringRawBuffer(string: HSTRING, length: *mut u32) -> *const u16;
    fn GetRestrictedErrorInfo(info: *mut Ptr) -> HRESULT;
    fn SysFreeString(s: *mut u16);
}

/// Texto que o Windows anexou ao último erro desta thread (ex.: o
/// XamlReader diz linha e coluna do XAML recusado). Consome a informação.
pub fn last_error_details() -> Option<String> {
    unsafe {
        let mut info: Ptr = std::ptr::null_mut();
        if GetRestrictedErrorInfo(&mut info) < 0 || info.is_null() {
            return None;
        }
        let vtbl = *(info as *const *const usize);
        // IRestrictedErrorInfo: QueryInterface, AddRef, Release, GetErrorDetails, GetReference.
        let details: extern "system" fn(Ptr, *mut *mut u16, *mut HRESULT, *mut *mut u16, *mut *mut u16) -> HRESULT =
            std::mem::transmute(*vtbl.add(3));
        let release: extern "system" fn(Ptr) -> u32 = std::mem::transmute(*vtbl.add(2));
        let (mut desc, mut hr, mut restricted, mut sid) = (std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut());
        let ok = details(info, &mut desc, &mut hr, &mut restricted, &mut sid) >= 0;
        let read = |p: *mut u16| -> String {
            if p.is_null() {
                return String::new();
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            SysFreeString(p);
            s
        };
        let (desc, restricted) = (read(desc), read(restricted));
        let _ = read(sid);
        release(info);
        let text = [restricted.trim(), desc.trim()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" | ");
        (ok && !text.is_empty()).then_some(text)
    }
}

#[derive(Debug)]
pub struct Error {
    pub hr: HRESULT,
    pub what: &'static str,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} falhou: HRESULT 0x{:08X}", self.what, self.hr as u32)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn check(hr: HRESULT, what: &'static str) -> Result<()> {
    if hr < 0 {
        Err(Error { hr, what })
    } else {
        Ok(())
    }
}

/// HSTRING com liberação automática.
pub struct HString(pub(crate) HSTRING);

impl HString {
    pub fn new(s: &str) -> Result<Self> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut h = null_mut();
        check(
            unsafe { WindowsCreateString(wide.as_ptr(), wide.len() as u32, &mut h) },
            "WindowsCreateString",
        )?;
        Ok(Self(h))
    }
}

impl Drop for HString {
    fn drop(&mut self) {
        unsafe { WindowsDeleteString(self.0) };
    }
}

/// Toma posse de um HSTRING devolvido pela WinRT e converte para String.
pub(crate) fn take_hstring(h: HSTRING) -> String {
    if h.is_null() {
        return String::new(); // HSTRING nulo = string vazia
    }
    let owned = HString(h);
    let mut len = 0u32;
    let ptr = unsafe { WindowsGetStringRawBuffer(owned.0, &mut len) };
    let wide = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    String::from_utf16_lossy(wide)
}

/// Ponteiro de interface COM com Release automático.
pub struct ComPtr(pub(crate) Ptr);

impl ComPtr {
    pub(crate) fn slot(&self, index: usize) -> *const c_void {
        unsafe { *(*(self.0 as *const *const *const c_void)).add(index) }
    }

    /// QueryInterface.
    pub(crate) fn cast(&self, iid: &GUID, what: &'static str) -> Result<ComPtr> {
        let qi: extern "system" fn(Ptr, *const GUID, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(IUNKNOWN_QUERYINTERFACE)) };
        let mut out = null_mut();
        check(qi(self.0, iid, &mut out), what)?;
        Ok(ComPtr(out))
    }

    /// Chama um método sem argumentos que devolve uma interface.
    pub(crate) fn get_ptr(&self, index: usize, what: &'static str) -> Result<ComPtr> {
        let f: extern "system" fn(Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        let mut out = null_mut();
        check(f(self.0, &mut out), what)?;
        Ok(ComPtr(out))
    }

    /// Chama um método sem argumentos que devolve um HSTRING.
    pub(crate) fn get_string(&self, index: usize, what: &'static str) -> Result<String> {
        let f: extern "system" fn(Ptr, *mut HSTRING) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        let mut out = null_mut();
        check(f(self.0, &mut out), what)?;
        Ok(take_hstring(out))
    }

    /// Chama um método com um argumento u32 que devolve um HSTRING.
    pub(crate) fn get_string_with_u32(&self, index: usize, arg: u32, what: &'static str) -> Result<String> {
        let f: extern "system" fn(Ptr, u32, *mut HSTRING) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        let mut out = null_mut();
        check(f(self.0, arg, &mut out), what)?;
        Ok(take_hstring(out))
    }

    pub(crate) fn put_string(&self, index: usize, value: &str, what: &'static str) -> Result<()> {
        let f: extern "system" fn(Ptr, HSTRING) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        let h = HString::new(value)?;
        check(f(self.0, h.0), what)
    }

    /// Enums WinRT são int32 na ABI.
    pub(crate) fn put_i32(&self, index: usize, value: i32, what: &'static str) -> Result<()> {
        let f: extern "system" fn(Ptr, i32) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        check(f(self.0, value), what)
    }

    /// `boolean` da WinRT é 1 byte.
    pub(crate) fn put_bool(&self, index: usize, value: bool, what: &'static str) -> Result<()> {
        let f: extern "system" fn(Ptr, u8) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        check(f(self.0, u8::from(value)), what)
    }

    pub(crate) fn get_i32(&self, index: usize, what: &'static str) -> Result<i32> {
        let f: extern "system" fn(Ptr, *mut i32) -> HRESULT =
            unsafe { std::mem::transmute(self.slot(index)) };
        let mut out = 0;
        check(f(self.0, &mut out), what)?;
        Ok(out)
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let release: extern "system" fn(Ptr) -> u32 =
                unsafe { std::mem::transmute(self.slot(IUNKNOWN_RELEASE)) };
            release(self.0);
        }
    }
}

/// MEMORYSTATUSEX do Windows (só o que interessa é a memória física total).
#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[link(name = "windowsapp")]
extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
}

/// Versão do pacote instalado (ex.: 0.1.1129.1128). O nome completo é
/// `Nome_Versão_arquitetura__editor`. None fora de um pacote.
pub fn package_version() -> Option<String> {
    // 128 = PACKAGE_FULL_NAME_MAX_LENGTH (127) mais o zero do fim.
    let mut buffer = [0u16; 128];
    let mut length = buffer.len() as u32;
    if unsafe { GetCurrentPackageFullName(&mut length, buffer.as_mut_ptr()) } != 0 {
        return None;
    }
    let end = buffer.iter().position(|c| *c == 0)?;
    String::from_utf16_lossy(&buffer[..end]).split('_').nth(1).map(str::to_string)
}

/// Memória RAM do aparelho em MB (`None` se o Windows não informar).
/// Um Lumia de 1 GB informa um pouco menos que 1024 (parte fica reservada
/// para o vídeo e o rádio).
pub fn total_memory_mb() -> Option<u64> {
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    (ok && status.total_phys > 0).then(|| status.total_phys / (1024 * 1024))
}

pub fn init_apartment() -> Result<()> {
    check(unsafe { RoInitialize(RO_INIT_MULTITHREADED) }, "RoInitialize")
}

pub(crate) fn factory(class: &str, iid: &GUID) -> Result<ComPtr> {
    let name = HString::new(class)?;
    let mut p = null_mut();
    check(
        unsafe { RoGetActivationFactory(name.0, iid, &mut p) },
        "RoGetActivationFactory",
    )?;
    Ok(ComPtr(p))
}

/// Cria uma instância de uma classe WinRT (construtor sem argumentos) e pede `iid`.
pub(crate) fn activate(class: &str, iid: &GUID) -> Result<ComPtr> {
    let name = HString::new(class)?;
    let mut p = null_mut();
    check(unsafe { RoActivateInstance(name.0, &mut p) }, "RoActivateInstance")?;
    ComPtr(p).cast(iid, "QueryInterface")
}

/// CoreApplication.Run(viewSource): só volta quando o app fecha.
pub fn core_application_run(view_source: Ptr) -> Result<()> {
    let app = factory("Windows.ApplicationModel.Core.CoreApplication", &IID_ICOREAPPLICATION)?;
    let run: extern "system" fn(Ptr, Ptr) -> HRESULT =
        unsafe { std::mem::transmute(app.slot(ICOREAPPLICATION_RUN)) };
    check(run(app.0, view_source), "CoreApplication.Run")
}

/// Janela da thread atual (válido dentro de IFrameworkView::Run).
pub struct CoreWindow(ComPtr);

impl CoreWindow {
    pub fn for_current_thread() -> Result<Self> {
        let statics = factory("Windows.UI.Core.CoreWindow", &IID_ICOREWINDOWSTATIC)?;
        let get: extern "system" fn(Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(statics.slot(ICOREWINDOWSTATIC_GETFORCURRENTTHREAD)) };
        let mut w = null_mut();
        check(get(statics.0, &mut w), "CoreWindow.GetForCurrentThread")?;
        if w.is_null() {
            return Err(Error { hr: E_POINTER, what: "CoreWindow.GetForCurrentThread" });
        }
        Ok(Self(ComPtr(w)))
    }

    pub fn activate(&self) -> Result<()> {
        let f: extern "system" fn(Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(ICOREWINDOW_ACTIVATE)) };
        check(f(self.0 .0), "CoreWindow.Activate")
    }

    fn process_events(&self, option: i32) -> Result<()> {
        let dispatcher = self.0.get_ptr(ICOREWINDOW_GET_DISPATCHER, "CoreWindow.Dispatcher")?;
        let process: extern "system" fn(Ptr, i32) -> HRESULT =
            unsafe { std::mem::transmute(dispatcher.slot(ICOREDISPATCHER_PROCESSEVENTS)) };
        check(process(dispatcher.0, option), "CoreDispatcher.ProcessEvents")
    }

    /// Processa eventos até o app ser fechado.
    pub fn run_event_loop(&self) -> Result<()> {
        self.process_events(PROCESS_UNTIL_QUIT)
    }

    /// Processa os eventos pendentes e volta logo (para manter a interface viva
    /// enquanto outra thread trabalha).
    pub fn pump(&self) -> Result<()> {
        self.process_events(PROCESS_ALL_IF_PRESENT)
    }

    /// Mostra uma MessageDialog; se outra ainda estiver aberta (o Windows só
    /// permite uma por vez), espera ela fechar, processando eventos, por até `max`.
    pub fn show_message_when_possible(&self, title: &str, content: &str, max: std::time::Duration) -> Result<()> {
        let start = std::time::Instant::now();
        loop {
            match show_message(title, content) {
                Ok(()) => return Ok(()),
                Err(_) if start.elapsed() < max => {
                    self.pump()?;
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Espera uma operação assíncrona terminar sem travar a interface: processa os
    /// eventos da janela (a caixa de login precisa disso) e consulta o estado.
    /// Devolve false se a operação foi cancelada.
    fn wait(&self, op: &ComPtr) -> Result<bool> {
        let info = op.cast(&IID_IASYNCINFO, "IAsyncInfo")?;
        loop {
            match info.get_i32(IASYNCINFO_GET_STATUS, "IAsyncInfo.Status")? {
                ASYNC_STARTED => {
                    self.process_events(PROCESS_ALL_IF_PRESENT)?;
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                ASYNC_COMPLETED => return Ok(true),
                ASYNC_CANCELED => return Ok(false),
                _ => {
                    let hr = info.get_i32(IASYNCINFO_GET_ERRORCODE, "IAsyncInfo.ErrorCode")?;
                    return Err(Error { hr, what: "operação assíncrona" });
                }
            }
        }
    }

    /// Abre a caixa de login do Windows (CredentialPicker). `None` se o usuário cancelar.
    /// Devolve (usuário, senha, domínio que a caixa separou, se algum).
    pub fn pick_credentials(
        &self,
        target: &str,
        message: &str,
        caption: &str,
    ) -> Result<Option<(String, String, String)>> {
        let pick = PendingPick::start(target, message, caption)?;
        if !self.wait(&pick.0)? {
            return Ok(None);
        }
        pick_results(&pick.0)
    }
}

/// Caixa de login do Windows aberta, ainda sem resposta. Para telas que não
/// podem esperar paradas (XAML): consulte `poll()` de tempos em tempos.
pub struct PendingPick(ComPtr);

impl PendingPick {
    /// Abre a caixa (protocolo Basic: a senha volta como digitada; no padrão
    /// Negotiate o Windows a devolve protegida e o SCRAM falha).
    pub fn start(target: &str, message: &str, caption: &str) -> Result<Self> {
        let options = activate(
            "Windows.Security.Credentials.UI.CredentialPickerOptions",
            &IID_ICREDENTIALPICKEROPTIONS,
        )?;
        options.put_string(ICREDENTIALPICKEROPTIONS_PUT_CAPTION, caption, "Options.Caption")?;
        options.put_string(ICREDENTIALPICKEROPTIONS_PUT_MESSAGE, message, "Options.Message")?;
        options.put_string(ICREDENTIALPICKEROPTIONS_PUT_TARGETNAME, target, "Options.TargetName")?;
        options.put_i32(
            ICREDENTIALPICKEROPTIONS_PUT_AUTHENTICATIONPROTOCOL,
            AUTHENTICATION_PROTOCOL_BASIC,
            "Options.AuthenticationProtocol",
        )?;
        options.put_bool(ICREDENTIALPICKEROPTIONS_PUT_ALWAYSDISPLAYDIALOG, true, "Options.AlwaysDisplayDialog")?;
        options.put_bool(ICREDENTIALPICKEROPTIONS_PUT_CALLERSAVESCREDENTIAL, true, "Options.CallerSavesCredential")?;
        options.put_i32(
            ICREDENTIALPICKEROPTIONS_PUT_CREDENTIALSAVEOPTION,
            CREDENTIAL_SAVE_OPTION_HIDDEN,
            "Options.CredentialSaveOption",
        )?;

        let statics = factory(
            "Windows.Security.Credentials.UI.CredentialPicker",
            &IID_ICREDENTIALPICKERSTATICS,
        )?;
        let pick: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(statics.slot(ICREDENTIALPICKERSTATICS_PICKWITHOPTIONSASYNC)) };
        let mut op = null_mut();
        check(pick(statics.0, options.0, &mut op), "CredentialPicker.PickAsync")?;
        Ok(Self(ComPtr(op)))
    }

    /// `None`: ainda aberta. `Some(None)`: cancelada. `Some(Some((usuário, senha, domínio)))`.
    #[allow(clippy::type_complexity)]
    pub fn poll(&self) -> Result<Option<Option<(String, String, String)>>> {
        let info = self.0.cast(&IID_IASYNCINFO, "IAsyncInfo")?;
        match info.get_i32(IASYNCINFO_GET_STATUS, "IAsyncInfo.Status")? {
            ASYNC_STARTED => Ok(None),
            ASYNC_COMPLETED => pick_results(&self.0).map(Some),
            ASYNC_CANCELED => Ok(Some(None)),
            _ => {
                let hr = info.get_i32(IASYNCINFO_GET_ERRORCODE, "IAsyncInfo.ErrorCode")?;
                Err(Error { hr, what: "caixa de login" })
            }
        }
    }
}

const IID_IFILEOPENPICKER: GUID = GUID::from_u128(0x2CA8278A_12C5_4C5F_8977_94547793C241);
const IID_ISTORAGEFILE: GUID = GUID::from_u128(0xFA3F6186_4214_428C_A64C_14C9AC7315EA);
const IID_IAPPLICATIONDATASTATICS: GUID = GUID::from_u128(0x5612147B_E843_45E3_94D8_06169E3C8E17);
// IFileOpenPicker: ViewMode 6/7, SettingsIdentifier 8/9, SuggestedStartLocation
// 10/11, CommitButtonText 12/13, FileTypeFilter 14, PickSingleFileAsync 15.
const IFILEOPENPICKER_PUT_VIEWMODE: usize = 7;
const IFILEOPENPICKER_PUT_SUGGESTEDSTARTLOCATION: usize = 11;
const IFILEOPENPICKER_GET_FILETYPEFILTER: usize = 14;
const IFILEOPENPICKER_PICKSINGLEFILEASYNC: usize = 15;
/// IVector<HSTRING>: GetAt 6, Size 7, GetView 8, IndexOf 9, SetAt 10, InsertAt 11, RemoveAt 12, Append 13.
const IVECTOR_APPEND: usize = 13;
/// IStorageFile: FileType 6 ... CopyAsync(pasta, nome, opção) 12.
const ISTORAGEFILE_GET_FILETYPE: usize = 6;
/// Windows.Storage.IStorageItem (o IStorageFile também é um): get_Name.
const IID_ISTORAGEITEM: GUID = GUID::from_u128(0x4207A996_CA2F_42F7_BDE8_8B10457A7F30);
const ISTORAGEITEM_GET_NAME: usize = 11;
/// Windows.Media.Capture.ICameraCaptureUI: a câmera do Windows (sem
/// capacidade de webcam no manifesto; quem fotografa é o próprio sistema).
const IID_ICAMERACAPTUREUI: GUID = GUID::from_u128(0x48587540_6F93_4BB4_B8F3_E89E48948C91);
const ICAMERACAPTUREUI_CAPTUREFILEASYNC: usize = 8;
/// CameraCaptureUIMode.Photo
const CAMERA_MODE_PHOTO: i32 = 0;
const ISTORAGEFILE_COPYOVERLOAD: usize = 12;
const IAPPLICATIONDATASTATICS_GET_CURRENT: usize = 6;
const IAPPLICATIONDATA_GET_LOCALFOLDER: usize = 12;
const PICKER_VIEWMODE_THUMBNAIL: i32 = 1;
const PICKER_LOCATION_PICTURES: i32 = 6;
const NAME_COLLISION_REPLACE: i32 = 1;

/// Escolha de uma imagem pelo seletor do Windows, em duas etapas sem travar
/// a tela (consulte `poll()` pelo timer): o usuário escolhe; depois a cópia
/// vai para a pasta do app (LocalState), onde o app lê com arquivos normais
/// (no W10M 1703 o caminho do arquivo escolhido não abre direto).
pub struct PendingImagePick {
    stage: PickStage,
    /// Nome base da cópia em LocalState (sem extensão).
    name: String,
    /// A cópia leva o nome original do arquivo depois de `name` (anexos).
    keep_name: bool,
}

enum PickStage {
    Picking(ComPtr),
    Copying(ComPtr, String),
    Done,
}

/// Estado de uma operação assíncrona: `None` ainda rodando, `Some(true)`
/// concluída, `Some(false)` cancelada.
fn async_state(op: &ComPtr, what: &'static str) -> Result<Option<bool>> {
    let info = op.cast(&IID_IASYNCINFO, "IAsyncInfo")?;
    match info.get_i32(IASYNCINFO_GET_STATUS, "IAsyncInfo.Status")? {
        ASYNC_STARTED => Ok(None),
        ASYNC_COMPLETED => Ok(Some(true)),
        ASYNC_CANCELED => Ok(Some(false)),
        _ => {
            let hr = info.get_i32(IASYNCINFO_GET_ERRORCODE, "IAsyncInfo.ErrorCode")?;
            Err(Error { hr, what })
        }
    }
}

/// GetResults de um IAsyncOperation<T> que devolve uma interface (pode ser nula).
fn async_result_ptr(op: &ComPtr, what: &'static str) -> Result<Option<ComPtr>> {
    let f: extern "system" fn(Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(op.slot(IASYNCOPERATION_GETRESULTS)) };
    let mut out = null_mut();
    check(f(op.0, &mut out), what)?;
    Ok((!out.is_null()).then_some(ComPtr(out)))
}

impl PendingImagePick {
    /// Abre o seletor nas Imagens (JPEG e PNG). `name`: nome base da cópia.
    pub fn start(name: &str) -> Result<Self> {
        Self::start_with(name, &[".jpg", ".jpeg", ".png"], false)
    }

    /// Qualquer arquivo (fotos e documentos). A cópia fica em LocalState
    /// como `prefixo` + nome original.
    pub fn start_any(prefix: &str) -> Result<Self> {
        Self::start_with(prefix, &["*"], true)
    }

    /// Abre a câmera para tirar uma foto. A cópia fica em LocalState como
    /// `nome` + ".jpg"; cancelar volta `Some(None)` no `poll()`.
    pub fn start_camera(name: &str) -> Result<Self> {
        let camera = activate("Windows.Media.Capture.CameraCaptureUI", &IID_ICAMERACAPTUREUI)?;
        let capture: extern "system" fn(Ptr, i32, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(camera.slot(ICAMERACAPTUREUI_CAPTUREFILEASYNC)) };
        let mut op = null_mut();
        check(capture(camera.0, CAMERA_MODE_PHOTO, &mut op), "CameraCaptureUI.CaptureFileAsync")?;
        Ok(Self { stage: PickStage::Picking(ComPtr(op)), name: name.to_string(), keep_name: false })
    }

    fn start_with(name: &str, filters: &[&str], keep_name: bool) -> Result<Self> {
        let picker = activate("Windows.Storage.Pickers.FileOpenPicker", &IID_IFILEOPENPICKER)?;
        picker.put_i32(IFILEOPENPICKER_PUT_VIEWMODE, PICKER_VIEWMODE_THUMBNAIL, "FileOpenPicker.ViewMode")?;
        picker.put_i32(
            IFILEOPENPICKER_PUT_SUGGESTEDSTARTLOCATION,
            PICKER_LOCATION_PICTURES,
            "FileOpenPicker.SuggestedStartLocation",
        )?;
        let filter = picker.get_ptr(IFILEOPENPICKER_GET_FILETYPEFILTER, "FileOpenPicker.FileTypeFilter")?;
        let append: extern "system" fn(Ptr, HSTRING) -> HRESULT = unsafe { std::mem::transmute(filter.slot(IVECTOR_APPEND)) };
        for ext in filters {
            let h = HString::new(ext)?;
            check(append(filter.0, h.0), "FileTypeFilter.Append")?;
        }
        let op = picker.get_ptr(IFILEOPENPICKER_PICKSINGLEFILEASYNC, "FileOpenPicker.PickSingleFileAsync")?;
        Ok(Self { stage: PickStage::Picking(op), name: name.to_string(), keep_name })
    }

    /// `None`: ainda escolhendo ou copiando. `Some(None)`: cancelado.
    /// `Some(Some(caminho))`: a cópia em LocalState.
    pub fn poll(&mut self) -> Result<Option<Option<std::path::PathBuf>>> {
        match &self.stage {
            PickStage::Done => Ok(Some(None)),
            PickStage::Picking(op) => match async_state(op, "seletor de imagem")? {
                None => Ok(None),
                Some(false) => {
                    self.stage = PickStage::Done;
                    Ok(Some(None))
                }
                Some(true) => {
                    let Some(file) = async_result_ptr(op, "PickSingleFileAsync.GetResults")? else {
                        self.stage = PickStage::Done;
                        return Ok(Some(None)); // tocou em cancelar
                    };
                    let file = file.cast(&IID_ISTORAGEFILE, "IStorageFile")?;
                    let ext = file.get_string(ISTORAGEFILE_GET_FILETYPE, "StorageFile.FileType")?.to_lowercase();
                    let name = if self.keep_name {
                        let item = file.cast(&IID_ISTORAGEITEM, "IStorageItem")?;
                        let original = item.get_string(ISTORAGEITEM_GET_NAME, "StorageItem.Name")?;
                        format!("{}{}", self.name, original.replace(['/', '\\'], "_"))
                    } else {
                        format!("{}{}", self.name, if ext.is_empty() { ".jpg" } else { ext.as_str() })
                    };
                    let statics = factory("Windows.Storage.ApplicationData", &IID_IAPPLICATIONDATASTATICS)?;
                    let data = statics.get_ptr(IAPPLICATIONDATASTATICS_GET_CURRENT, "ApplicationData.Current")?;
                    let folder = data.get_ptr(IAPPLICATIONDATA_GET_LOCALFOLDER, "ApplicationData.LocalFolder")?;
                    let copy: extern "system" fn(Ptr, Ptr, HSTRING, i32, *mut Ptr) -> HRESULT =
                        unsafe { std::mem::transmute(file.slot(ISTORAGEFILE_COPYOVERLOAD)) };
                    let h = HString::new(&name)?;
                    let mut op2 = null_mut();
                    check(copy(file.0, folder.0, h.0, NAME_COLLISION_REPLACE, &mut op2), "StorageFile.CopyAsync")?;
                    self.stage = PickStage::Copying(ComPtr(op2), name);
                    Ok(None)
                }
            },
            PickStage::Copying(op, name) => match async_state(op, "cópia da imagem")? {
                None => Ok(None),
                Some(false) => {
                    self.stage = PickStage::Done;
                    Ok(Some(None))
                }
                Some(true) => {
                    // temp_dir() é ...\Packages\<app>\AC\Temp; LocalState fica em ...\Packages\<app>\LocalState.
                    let path = std::env::temp_dir()
                        .parent()
                        .and_then(|ac| ac.parent())
                        .map(|package| package.join("LocalState").join(name));
                    self.stage = PickStage::Done;
                    Ok(Some(path))
                }
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Gravação de áudio (mensagem de voz): Windows.Media.Capture.MediaCapture
// gravando M4A (AAC), o formato do Conversations e do Gajim.
// GUIDs e posições conferidos no Windows SDK 10.0.22621
// (windows.media.capture.h, windows.media.mediaproperties.h, windows.storage.h).
// ---------------------------------------------------------------------------

const IID_IMEDIACAPTURE: GUID = GUID::from_u128(0xc61afbb4_fb10_4a34_ac18_ca80d9c8e7ee);
const IMEDIACAPTURE_INITIALIZEWITHSETTINGSASYNC: usize = 7;
const IMEDIACAPTURE_STARTRECORDTOSTORAGEFILEASYNC: usize = 8;
const IMEDIACAPTURE_STOPRECORDASYNC: usize = 12;
const IID_IMEDIACAPTUREINITIALIZATIONSETTINGS: GUID = GUID::from_u128(0x9782ba70_ea65_4900_9356_8ca887726884);
const IMEDIACAPTUREINITIALIZATIONSETTINGS_PUT_STREAMINGCAPTUREMODE: usize = 10;
/// StreamingCaptureMode.Audio
const STREAMING_CAPTURE_AUDIO: i32 = 1;
const IID_IMEDIAENCODINGPROFILESTATICS: GUID = GUID::from_u128(0x197f352c_2ede_4a45_a896_817a4854f8fe);
const IMEDIAENCODINGPROFILESTATICS_CREATEM4A: usize = 6;
/// AudioEncodingQuality.Medium (voz: arquivo pequeno, som claro).
const AUDIO_QUALITY_MEDIUM: i32 = 2;
const IID_ISTORAGEFOLDER: GUID = GUID::from_u128(0x72d1cb78_b3ef_4f75_a80b_6fd9dae2944b);
const ISTORAGEFOLDER_CREATEFILEASYNC: usize = 7;

enum RecordStage {
    /// Pedindo o microfone (a primeira vez o Windows pergunta) e criando o arquivo.
    Opening { init: ComPtr, file: ComPtr },
    Starting(ComPtr),
    Recording,
    Stopping(ComPtr),
    Done,
}

/// Uma gravação de voz em `LocalState\<nome>` (M4A). Consulte `poll()` pelo
/// timer; `stop()` termina e o `poll()` devolve o caminho; `cancel()` descarta.
pub struct VoiceRecorder {
    capture: ComPtr,
    stage: RecordStage,
    file: Option<ComPtr>,
    name: String,
    /// Terminar assim que começar (tocou em parar ainda abrindo).
    stop_when_ready: bool,
    cancelled: bool,
}

/// O que a gravação está fazendo agora.
#[derive(Debug, PartialEq, Eq)]
pub enum RecordState {
    Opening,
    Recording,
    /// Terminou: o arquivo gravado (ou `None` se cancelada).
    Finished(Option<std::path::PathBuf>),
}

impl VoiceRecorder {
    pub fn start(name: &str) -> Result<Self> {
        let capture = activate("Windows.Media.Capture.MediaCapture", &IID_IMEDIACAPTURE)?;
        let settings = activate("Windows.Media.Capture.MediaCaptureInitializationSettings", &IID_IMEDIACAPTUREINITIALIZATIONSETTINGS)?;
        settings.put_i32(
            IMEDIACAPTUREINITIALIZATIONSETTINGS_PUT_STREAMINGCAPTUREMODE,
            STREAMING_CAPTURE_AUDIO,
            "MediaCaptureInitializationSettings.StreamingCaptureMode",
        )?;
        let init_fn: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(capture.slot(IMEDIACAPTURE_INITIALIZEWITHSETTINGSASYNC)) };
        let mut init = null_mut();
        check(init_fn(capture.0, settings.0, &mut init), "MediaCapture.InitializeAsync")?;
        let statics = factory("Windows.Storage.ApplicationData", &IID_IAPPLICATIONDATASTATICS)?;
        let data = statics.get_ptr(IAPPLICATIONDATASTATICS_GET_CURRENT, "ApplicationData.Current")?;
        let folder = data
            .get_ptr(IAPPLICATIONDATA_GET_LOCALFOLDER, "ApplicationData.LocalFolder")?
            .cast(&IID_ISTORAGEFOLDER, "IStorageFolder")?;
        let create: extern "system" fn(Ptr, HSTRING, i32, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(folder.slot(ISTORAGEFOLDER_CREATEFILEASYNC)) };
        let h = HString::new(name)?;
        let mut file = null_mut();
        check(create(folder.0, h.0, NAME_COLLISION_REPLACE, &mut file), "StorageFolder.CreateFileAsync")?;
        Ok(Self {
            capture,
            stage: RecordStage::Opening { init: ComPtr(init), file: ComPtr(file) },
            file: None,
            name: name.to_string(),
            stop_when_ready: false,
            cancelled: false,
        })
    }

    /// Termina a gravação (o arquivo sai no `poll()`).
    pub fn stop(&mut self) -> Result<()> {
        match self.stage {
            RecordStage::Recording => {
                let op = self.capture.get_ptr(IMEDIACAPTURE_STOPRECORDASYNC, "MediaCapture.StopRecordAsync")?;
                self.stage = RecordStage::Stopping(op);
            }
            RecordStage::Opening { .. } | RecordStage::Starting(_) => self.stop_when_ready = true,
            _ => {}
        }
        Ok(())
    }

    /// Para e descarta o arquivo.
    pub fn cancel(&mut self) -> Result<()> {
        self.cancelled = true;
        self.stop()
    }

    fn path(&self) -> Option<std::path::PathBuf> {
        std::env::temp_dir().parent().and_then(|ac| ac.parent()).map(|package| package.join("LocalState").join(&self.name))
    }

    pub fn poll(&mut self) -> Result<RecordState> {
        loop {
            match &self.stage {
                RecordStage::Done => {
                    return Ok(RecordState::Finished(if self.cancelled { None } else { self.path() }));
                }
                RecordStage::Opening { init, file } => {
                    let (Some(i), Some(f)) = (async_state(init, "microfone")?, async_state(file, "arquivo de áudio")?) else {
                        return Ok(RecordState::Opening);
                    };
                    if !i || !f {
                        self.stage = RecordStage::Done;
                        self.cancelled = true;
                        continue;
                    }
                    let file = async_result_ptr(file, "CreateFileAsync.GetResults")?
                        .ok_or(Error { hr: E_POINTER, what: "arquivo de áudio" })?
                        .cast(&IID_ISTORAGEFILE, "IStorageFile")?;
                    if self.stop_when_ready {
                        self.stage = RecordStage::Done;
                        self.cancelled = true;
                        continue;
                    }
                    let statics = factory("Windows.Media.MediaProperties.MediaEncodingProfile", &IID_IMEDIAENCODINGPROFILESTATICS)?;
                    let create: extern "system" fn(Ptr, i32, *mut Ptr) -> HRESULT =
                        unsafe { std::mem::transmute(statics.slot(IMEDIAENCODINGPROFILESTATICS_CREATEM4A)) };
                    let mut profile = null_mut();
                    check(create(statics.0, AUDIO_QUALITY_MEDIUM, &mut profile), "MediaEncodingProfile.CreateM4a")?;
                    let profile = ComPtr(profile);
                    let record: extern "system" fn(Ptr, Ptr, Ptr, *mut Ptr) -> HRESULT =
                        unsafe { std::mem::transmute(self.capture.slot(IMEDIACAPTURE_STARTRECORDTOSTORAGEFILEASYNC)) };
                    let mut op = null_mut();
                    check(record(self.capture.0, profile.0, file.0, &mut op), "MediaCapture.StartRecordToStorageFileAsync")?;
                    self.file = Some(file);
                    self.stage = RecordStage::Starting(ComPtr(op));
                }
                RecordStage::Starting(op) => match async_state(op, "começar a gravar")? {
                    None => return Ok(RecordState::Opening),
                    Some(false) => {
                        self.stage = RecordStage::Done;
                        self.cancelled = true;
                    }
                    Some(true) => {
                        self.stage = RecordStage::Recording;
                        if self.stop_when_ready {
                            self.stop()?;
                        }
                    }
                },
                RecordStage::Recording => return Ok(RecordState::Recording),
                RecordStage::Stopping(op) => match async_state(op, "terminar a gravação")? {
                    None => return Ok(RecordState::Recording),
                    Some(_) => self.stage = RecordStage::Done,
                },
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Hora local pelo calendário do Windows (Windows.Globalization.Calendar).
// O chrono pergunta o fuso por GetTimeZoneInformationForYear, que no Windows
// 10 Mobile pode falhar (e a hora sai em UTC). Posições conferidas no
// windows.globalization.h do SDK 10.0.22621.
// ---------------------------------------------------------------------------

const IID_ICALENDAR: GUID = GUID::from_u128(0xca30221d_86d9_40fb_a26b_d44eb7cf08ea);
const ICALENDAR_CHANGECLOCK: usize = 15;
const ICALENDAR_SETTONOW: usize = 18;
const ICALENDAR_GET_YEAR: usize = 30;
const ICALENDAR_GET_MONTH: usize = 39;
const ICALENDAR_GET_DAY: usize = 52;
const ICALENDAR_GET_HOUR: usize = 73;
const ICALENDAR_GET_MINUTE: usize = 78;

/// Agora no fuso do aparelho: (ano, mês, dia, hora 0-23, minuto).
pub fn local_now() -> Result<(i32, i32, i32, i32, i32)> {
    let calendar = activate("Windows.Globalization.Calendar", &IID_ICALENDAR)?;
    calendar.put_string(ICALENDAR_CHANGECLOCK, "24HourClock", "Calendar.ChangeClock")?;
    let now: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(calendar.slot(ICALENDAR_SETTONOW)) };
    check(now(calendar.0), "Calendar.SetToNow")?;
    Ok((
        calendar.get_i32(ICALENDAR_GET_YEAR, "Calendar.Year")?,
        calendar.get_i32(ICALENDAR_GET_MONTH, "Calendar.Month")?,
        calendar.get_i32(ICALENDAR_GET_DAY, "Calendar.Day")?,
        calendar.get_i32(ICALENDAR_GET_HOUR, "Calendar.Hour")?,
        calendar.get_i32(ICALENDAR_GET_MINUTE, "Calendar.Minute")?,
    ))
}

/// Lê o resultado de uma caixa de login já concluída.
fn pick_results(op: &ComPtr) -> Result<Option<(String, String, String)>> {
    let results = op.get_ptr(IASYNCOPERATION_GETRESULTS, "CredentialPicker.GetResults")?;
    // ErrorCode != 0: ex.: ERROR_CANCELLED (1223) quando o usuário toca em Cancelar.
    if results.get_i32(ICREDENTIALPICKERRESULTS_GET_ERRORCODE, "CredentialPickerResults.ErrorCode")? != 0 {
        return Ok(None);
    }
    let user = results.get_string(ICREDENTIALPICKERRESULTS_GET_USERNAME, "CredentialUserName")?;
    let pass = results.get_string(ICREDENTIALPICKERRESULTS_GET_PASSWORD, "CredentialPassword")?;
    let domain = results
        .get_string(ICREDENTIALPICKERRESULTS_GET_DOMAINNAME, "CredentialDomainName")
        .unwrap_or_default();
    Ok(Some((user, pass, domain)))
}

/// Cofre de senhas do Windows (Windows.Security.Credentials.PasswordVault).
/// Guarda a senha cifrada para o usuário do aparelho; nada vai para arquivo.
pub struct PasswordVault(ComPtr);

impl PasswordVault {
    pub fn open() -> Result<Self> {
        Ok(Self(activate("Windows.Security.Credentials.PasswordVault", &IID_IPASSWORDVAULT)?))
    }

    /// Credenciais guardadas para `resource`, se houver.
    fn find(&self, resource: &str) -> Result<Vec<ComPtr>> {
        let f: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(IPASSWORDVAULT_FINDALLBYRESOURCE)) };
        let r = HString::new(resource)?;
        let mut list = null_mut();
        let hr = f(self.0 .0, r.0, &mut list);
        if hr == E_NOT_FOUND {
            return Ok(Vec::new());
        }
        check(hr, "PasswordVault.FindAllByResource")?;
        let list = ComPtr(list);
        let size = list.get_i32(IVECTORVIEW_GET_SIZE, "IVectorView.Size")? as u32;
        let get_at: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(list.slot(IVECTORVIEW_GETAT)) };
        let mut out = Vec::new();
        for i in 0..size {
            let mut c = null_mut();
            check(get_at(list.0, i, &mut c), "IVectorView.GetAt")?;
            out.push(ComPtr(c));
        }
        Ok(out)
    }

    /// Usuário e senha guardados para `resource`, se houver.
    pub fn load(&self, resource: &str) -> Result<Option<(String, String)>> {
        let Some(cred) = self.find(resource)?.into_iter().next() else {
            return Ok(None);
        };
        // FindAllByResource devolve sem a senha; RetrievePassword a preenche.
        let retrieve: extern "system" fn(Ptr) -> HRESULT =
            unsafe { std::mem::transmute(cred.slot(IPASSWORDCREDENTIAL_RETRIEVEPASSWORD)) };
        check(retrieve(cred.0), "PasswordCredential.RetrievePassword")?;
        let user = cred.get_string(IPASSWORDCREDENTIAL_GET_USERNAME, "PasswordCredential.UserName")?;
        let pass = cred.get_string(IPASSWORDCREDENTIAL_GET_PASSWORD, "PasswordCredential.Password")?;
        Ok(Some((user, pass)))
    }

    pub fn save(&self, resource: &str, user: &str, password: &str) -> Result<()> {
        self.remove_all(resource)?;
        let fac = factory("Windows.Security.Credentials.PasswordCredential", &IID_ICREDENTIALFACTORY)?;
        let create: extern "system" fn(Ptr, HSTRING, HSTRING, HSTRING, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(fac.slot(ICREDENTIALFACTORY_CREATEPASSWORDCREDENTIAL)) };
        let (r, u, p) = (HString::new(resource)?, HString::new(user)?, HString::new(password)?);
        let mut cred = null_mut();
        check(create(fac.0, r.0, u.0, p.0, &mut cred), "PasswordCredential.Create")?;
        let cred = ComPtr(cred);
        let add: extern "system" fn(Ptr, Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(IPASSWORDVAULT_ADD)) };
        check(add(self.0 .0, cred.0), "PasswordVault.Add")
    }

    pub fn remove_all(&self, resource: &str) -> Result<()> {
        let remove: extern "system" fn(Ptr, Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(IPASSWORDVAULT_REMOVE)) };
        for cred in self.find(resource)? {
            check(remove(self.0 .0, cred.0), "PasswordVault.Remove")?;
        }
        Ok(())
    }
}

/// Mostra uma caixa de mensagem (Windows.UI.Popups.MessageDialog). Não espera fechar.
pub fn show_message(title: &str, content: &str) -> Result<()> {
    let fac = factory("Windows.UI.Popups.MessageDialog", &IID_IMESSAGEDIALOGFACTORY)?;
    let create: extern "system" fn(Ptr, HSTRING, HSTRING, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(fac.slot(IMESSAGEDIALOGFACTORY_CREATEWITHTITLE)) };
    let (c, t) = (HString::new(content)?, HString::new(title)?);
    let mut dlg = null_mut();
    check(create(fac.0, c.0, t.0, &mut dlg), "MessageDialog.CreateWithTitle")?;
    let dialog = ComPtr(dlg);
    let show: extern "system" fn(Ptr, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(dialog.slot(IMESSAGEDIALOG_SHOWASYNC)) };
    let mut op = null_mut();
    check(show(dialog.0, &mut op), "MessageDialog.ShowAsync")?;
    drop(ComPtr(op)); // não precisamos do resultado (qual botão foi tocado)
    Ok(())
}

// ---------------------------------------------------------------------------
// Objetos COM implementados aqui: IFrameworkViewSource e IFrameworkView.
// São estáticos (vivem o app inteiro), então AddRef/Release não contam nada.
// ---------------------------------------------------------------------------

#[repr(C)]
pub(crate) struct InspectableVtbl {
    pub(crate) query_interface: unsafe extern "system" fn(Ptr, *const GUID, *mut Ptr) -> HRESULT,
    pub(crate) add_ref: unsafe extern "system" fn(Ptr) -> u32,
    pub(crate) release: unsafe extern "system" fn(Ptr) -> u32,
    pub(crate) get_iids: unsafe extern "system" fn(Ptr, *mut u32, *mut *mut GUID) -> HRESULT,
    pub(crate) get_runtime_class_name: unsafe extern "system" fn(Ptr, *mut HSTRING) -> HRESULT,
    pub(crate) get_trust_level: unsafe extern "system" fn(Ptr, *mut i32) -> HRESULT,
}

#[repr(C)]
struct ViewSourceVtbl {
    base: InspectableVtbl,
    create_view: unsafe extern "system" fn(Ptr, *mut Ptr) -> HRESULT,
}

#[repr(C)]
struct ViewVtbl {
    base: InspectableVtbl,
    initialize: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    set_window: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    load: unsafe extern "system" fn(Ptr, HSTRING) -> HRESULT,
    run: unsafe extern "system" fn(Ptr) -> HRESULT,
    uninitialize: unsafe extern "system" fn(Ptr) -> HRESULT,
}

#[repr(C)]
pub(crate) struct StaticObject<V: 'static> {
    pub(crate) vtbl: &'static V,
}

// Os objetos só guardam uma referência para uma vtable estática (ponteiros de função).
unsafe impl<V> Sync for StaticObject<V> {}

pub(crate) unsafe extern "system" fn add_ref(_: Ptr) -> u32 {
    1
}
pub(crate) unsafe extern "system" fn release(_: Ptr) -> u32 {
    1
}
pub(crate) unsafe extern "system" fn get_iids(_: Ptr, count: *mut u32, iids: *mut *mut GUID) -> HRESULT {
    *count = 0;
    *iids = null_mut();
    S_OK
}
pub(crate) unsafe extern "system" fn get_runtime_class_name(_: Ptr, name: *mut HSTRING) -> HRESULT {
    *name = null_mut(); // HSTRING nulo = string vazia
    S_OK
}
pub(crate) unsafe extern "system" fn get_trust_level(_: Ptr, level: *mut i32) -> HRESULT {
    *level = 0; // BaseTrust
    S_OK
}

pub(crate) unsafe fn qi(this: Ptr, iid: *const GUID, out: *mut Ptr, own: &GUID) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if iid == own || *iid == IID_IUNKNOWN || *iid == IID_IINSPECTABLE || *iid == IID_IAGILEOBJECT {
        *out = this;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn source_qi(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    qi(this, iid, out, &IID_IFRAMEWORKVIEWSOURCE)
}
unsafe extern "system" fn view_qi(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    qi(this, iid, out, &IID_IFRAMEWORKVIEW)
}

unsafe extern "system" fn create_view(_: Ptr, out: *mut Ptr) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    *out = &VIEW as *const _ as Ptr;
    S_OK
}

unsafe extern "system" fn ok_with_ptr(_: Ptr, _: Ptr) -> HRESULT {
    S_OK
}
unsafe extern "system" fn ok_no_args(_: Ptr) -> HRESULT {
    S_OK
}

/// O que o IFrameworkView::Run executa (registrado em `view_source`).
static VIEW_RUN: std::sync::OnceLock<fn() -> Result<()>> = std::sync::OnceLock::new();

unsafe extern "system" fn view_run(_: Ptr) -> HRESULT {
    let Some(run) = VIEW_RUN.get() else {
        return E_POINTER;
    };
    match run() {
        Ok(()) => S_OK,
        Err(e) => e.hr,
    }
}

static VIEW_SOURCE_VTBL: ViewSourceVtbl = ViewSourceVtbl {
    base: InspectableVtbl {
        query_interface: source_qi,
        add_ref,
        release,
        get_iids,
        get_runtime_class_name,
        get_trust_level,
    },
    create_view,
};

static VIEW_VTBL: ViewVtbl = ViewVtbl {
    base: InspectableVtbl {
        query_interface: view_qi,
        add_ref,
        release,
        get_iids,
        get_runtime_class_name,
        get_trust_level,
    },
    initialize: ok_with_ptr,
    set_window: ok_with_ptr,
    load: ok_with_ptr,
    run: view_run,
    uninitialize: ok_no_args,
};

static VIEW_SOURCE: StaticObject<ViewSourceVtbl> = StaticObject { vtbl: &VIEW_SOURCE_VTBL };
static VIEW: StaticObject<ViewVtbl> = StaticObject { vtbl: &VIEW_VTBL };

/// Ponteiro para o IFrameworkViewSource estático, para passar ao CoreApplication.Run.
/// `run` é chamado no IFrameworkView::Run, na thread da interface.
pub fn view_source(run: fn() -> Result<()>) -> Ptr {
    let _ = VIEW_RUN.set(run);
    &VIEW_SOURCE as *const _ as Ptr
}

#[cfg(test)]
mod tests {
    #[test]
    fn le_a_memoria_do_aparelho() {
        let mb = super::total_memory_mb().expect("o Windows informa a memória");
        assert!(mb > 256, "{mb} MB");
    }

    use super::*;

    /// Layout em memória igual ao GUID do Windows (little-endian nos 3 primeiros campos).
    #[test]
    fn guid_layout_matches_windows() {
        let g = GUID::from_u128(0xcd770614_65c4_426c_9494_34fc43554862);
        let bytes: [u8; 16] = unsafe { std::mem::transmute(g) };
        assert_eq!(
            bytes,
            [
                0x14, 0x06, 0x77, 0xcd, 0xc4, 0x65, 0x6c, 0x42, 0x94, 0x94, 0x34, 0xfc, 0x43, 0x55,
                0x48, 0x62
            ]
        );
        let unk: [u8; 16] = unsafe { std::mem::transmute(IID_IUNKNOWN) };
        assert_eq!(unk[8..], [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    }

    /// Grava, lê e apaga uma entrada de teste no cofre de senhas do Windows.
    /// Ignorado por padrão porque mexe no Gerenciador de Credenciais do usuário:
    /// `cargo test -p lumia-app -- --ignored`.
    #[test]
    #[ignore]
    fn password_vault_roundtrip() {
        init_apartment().unwrap();
        let resource = "xmpp-lumia-probe-TESTE-AUTOMATICO";
        let vault = PasswordVault::open().unwrap();
        vault.remove_all(resource).unwrap();
        assert_eq!(vault.load(resource).unwrap(), None);

        vault.save(resource, "teste@lumia.test", "senha com espaço e acentuação").unwrap();
        assert_eq!(
            vault.load(resource).unwrap(),
            Some(("teste@lumia.test".into(), "senha com espaço e acentuação".into()))
        );
        // Salvar de novo substitui (não acumula).
        vault.save(resource, "outro@lumia.test", "x").unwrap();
        assert_eq!(vault.load(resource).unwrap(), Some(("outro@lumia.test".into(), "x".into())));

        vault.remove_all(resource).unwrap();
        assert_eq!(vault.load(resource).unwrap(), None);
    }

    /// QueryInterface do objeto estático responde às interfaces certas.
    #[test]
    fn view_source_query_interface() {
        let this = view_source(|| Ok(()));
        let mut out = null_mut();
        unsafe {
            assert_eq!(source_qi(this, &IID_IFRAMEWORKVIEWSOURCE, &mut out), S_OK);
            assert_eq!(out, this);
            assert_eq!(source_qi(this, &IID_IFRAMEWORKVIEW, &mut out), E_NOINTERFACE);
            assert!(out.is_null());
            let mut view = null_mut();
            assert_eq!(create_view(this, &mut view), S_OK);
            assert_eq!(view_qi(view, &IID_IFRAMEWORKVIEW, &mut out), S_OK);
        }
    }
}
