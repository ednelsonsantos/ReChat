// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tela XAML chamando a WinRT direto pela ABI, sem projeção nem .xbf.
//!
//! Como um app XAML nasce:
//! 1. `Application.Start(callback)` cria a thread da interface e chama o callback;
//! 2. no callback criamos o objeto `Application` por **agregação COM**: o sistema
//!    cria o objeto interno e nós damos o externo, que responde por
//!    `IApplicationOverrides` (OnLaunched etc.) e repassa as outras interfaces
//!    ao interno;
//! 3. o sistema chama `OnLaunched`; ali a tela é montada a partir de um texto
//!    XAML (`XamlReader.Load`), colocada na janela e a janela é ativada.
//!
//! Eventos (clique de botão) chegam por objetos "delegate": um IUnknown com um
//! método `Invoke`, implementado aqui.
//!
//! GUIDs e posições conferidos nos headers do SDK 10.0.22621
//! (windows.ui.xaml.h, windows.ui.xaml.markup.h, windows.ui.xaml.controls.h,
//! windows.ui.xaml.controls.primitives.h).

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::OnceLock;

use crate::winrt::{
    activate, add_ref, check, factory, get_iids, get_runtime_class_name, get_trust_level, release,
    ComPtr, Error, HString, InspectableVtbl, Ptr, Result, StaticObject, E_NOINTERFACE,
    E_POINTER, GUID, HRESULT, HSTRING, IID_IAGILEOBJECT, IID_IINSPECTABLE, IID_IUNKNOWN, S_OK,
};

const IID_IAPPLICATIONSTATICS: GUID = GUID::from_u128(0x06499997_f7b4_45fe_b763_7577d1d3cb4a);
const IID_IAPPLICATIONFACTORY: GUID = GUID::from_u128(0x93bbe361_be5a_4ee3_b4a3_95118dc97a89);
const IID_IAPPLICATIONOVERRIDES: GUID = GUID::from_u128(0x25f99ff7_9347_459a_9fac_b2d0e11c1a0f);
const IID_IAPPLICATIONINITIALIZATIONCALLBACK: GUID =
    GUID::from_u128(0xb6351c55_c284_46e4_8310_fb0967fab76f);
const IID_IWINDOWSTATICS: GUID = GUID::from_u128(0x93328409_4ea1_4afa_83dc_0c4e73e88bb1);
const IID_IUIELEMENT: GUID = GUID::from_u128(0x676d0be9_b65c_41c6_ba40_58cf87f201c1);
const IID_IFRAMEWORKELEMENT: GUID = GUID::from_u128(0xa391d09b_4a99_4b7c_9d8d_6fa5d01f6fbf);
const IID_IROUTEDEVENTHANDLER: GUID = GUID::from_u128(0xa856e674_b0b6_4bc3_bba8_1ba06e40d4b5);
const IID_IXAMLREADERSTATICS: GUID = GUID::from_u128(0x9891c6bd_534f_4955_b85a_8a8dc0dca602);
const IID_IBUTTONBASE: GUID = GUID::from_u128(0xfa002c1a_494e_46cf_91d4_e14a8d798674);
const IID_ITEXTBOX: GUID = GUID::from_u128(0xe48f5a8b_1dff_4352_a1f4_e516514ec882);
const IID_ITEXTBLOCK: GUID = GUID::from_u128(0xae2d9271_3b4a_45fc_8468_f7949548f4d5);

// windows.ui.viewmanagement.h
const IID_IAPPLICATIONVIEWSTATICS2: GUID = GUID::from_u128(0xaf338ae5_cf64_423c_85e5_f3e72448fb23);
const IID_IAPPLICATIONVIEW2: GUID = GUID::from_u128(0xe876b196_a545_40dc_b594_450cba68cc00);
const IAPPLICATIONVIEWSTATICS2_GETFORCURRENTVIEW: usize = 6;
const IAPPLICATIONVIEW2_GET_VISIBLEBOUNDS: usize = 8;
const IAPPLICATIONVIEW2_SETDESIREDBOUNDSMODE: usize = 11;
const IAPPLICATIONVIEW2_GET_DESIREDBOUNDSMODE: usize = 12;
/// ApplicationViewBoundsMode.UseVisible: o conteúdo fica fora das barras do
/// sistema (barra de status em cima, botões de navegação na tela embaixo).
const BOUNDS_MODE_USE_VISIBLE: i32 = 0;
const IWINDOW_GET_BOUNDS: usize = 6;
const IWINDOW_ADD_SIZECHANGED: usize = 16;
const IWINDOW_ADD_ACTIVATED: usize = 12;
const IWINDOW_ADD_VISIBILITYCHANGED: usize = 18;
/// Windows.UI.Xaml.WindowActivatedEventHandler e WindowVisibilityChangedEventHandler
/// (conferidos em windows.ui.xaml.h do SDK 10.0.22621).
const IID_IWINDOWACTIVATEDEVENTHANDLER: GUID = GUID::from_u128(0x18026348_8619_4c7b_b534_ced45d9de219);
const IID_IWINDOWVISIBILITYCHANGEDEVENTHANDLER: GUID = GUID::from_u128(0x10406ad6_b090_4a4a_b2ad_d682df27130f);
/// Windows.UI.Core.WindowActivatedEventArgs e VisibilityChangedEventArgs.
const IID_IWINDOWACTIVATEDEVENTARGS: GUID = GUID::from_u128(0x179d65e7_4658_4cb6_aa13_41d094ea255e);
const IID_IVISIBILITYCHANGEDEVENTARGS: GUID = GUID::from_u128(0xbf9918ea_d801_4564_a495_b1e84f8ad085);
const IWINDOWACTIVATEDEVENTARGS_GET_STATE: usize = 6;
const IVISIBILITYCHANGEDEVENTARGS_GET_VISIBLE: usize = 6;
/// IApplicationView2.add_VisibleBoundsChanged e o TypedEventHandler<ApplicationView, IInspectable>
/// (windows.ui.viewmanagement.h).
const IAPPLICATIONVIEW2_ADD_VISIBLEBOUNDSCHANGED: usize = 9;
const IID_TYPEDEVENTHANDLER_APPLICATIONVIEW: GUID = GUID::from_u128(0x00c1f983_c836_565c_8bbf_7053055bdb4c);
const IID_IWINDOWSIZECHANGEDEVENTHANDLER: GUID = GUID::from_u128(0x5c21c742_2ced_4fd9_ba38_7118d40e966b);
const IFRAMEWORKELEMENT_GET_MARGIN: usize = 31;
const IFRAMEWORKELEMENT_PUT_MARGIN: usize = 32;
const IUIELEMENT_UPDATELAYOUT: usize = 101;
const IUIELEMENT_PUT_VISIBILITY: usize = 22;
// Listas (ListView): itens, seleção e o evento de seleção.
const IID_IITEMSCONTROL: GUID = GUID::from_u128(0xf4a91dd8_d979_4381_8652_bda0342a765e);
const IITEMSCONTROL_GET_ITEMS: usize = 8;
/// IVector<IInspectable> (uuid da especialização em windows.ui.xaml.controls.h).
const IID_IVECTOR_INSPECTABLE: GUID = GUID::from_u128(0xb32bdca4_5e52_5b27_bc5d_d66a1a268c2a);
const IVECTOR_APPEND: usize = 13;
const IVECTOR_CLEAR: usize = 15;
const IID_ISELECTOR: GUID = GUID::from_u128(0xe30eb3a5_b36b_42dc_8527_cd25136c083c);
const ISELECTOR_GET_SELECTEDINDEX: usize = 6;
const ISELECTOR_PUT_SELECTEDINDEX: usize = 7;
const ISELECTOR_ADD_SELECTIONCHANGED: usize = 16;
const IID_ISELECTIONCHANGEDEVENTHANDLER: GUID = GUID::from_u128(0xe1a05352_5aa0_42ca_9cd9_068a14db6e68);
const IPROPERTYVALUESTATICS_CREATESTRING: usize = 18;
const IID_IPASSWORDBOX: GUID = GUID::from_u128(0x02b9aa11_0b47_4e7d_ad91_3a4168ed230d);
const IPASSWORDBOX_GET_PASSWORD: usize = 6;
const IPASSWORDBOX_PUT_PASSWORD: usize = 7;
const IID_ICONTROL: GUID = GUID::from_u128(0xa8912263_2951_4f58_a9c5_5a134eaa7f07);
const ICONTROL_PUT_ISENABLED: usize = 23;
const IID_ICONTENTCONTROL: GUID = GUID::from_u128(0xa26dd1dc_cd44_435c_be94_01d6241c231c);
const ICONTENTCONTROL_PUT_CONTENT: usize = 7;
// Botão voltar do aparelho.
const IID_ITOGGLESWITCH: GUID = GUID::from_u128(0x331d8f00_c5f9_46a5_b6c8_ede539304567);
const ITOGGLESWITCH_GET_ISON: usize = 6;
const ITOGGLESWITCH_PUT_ISON: usize = 7;
const ITOGGLESWITCH_ADD_TOGGLED: usize = 21;
const IID_IPANEL: GUID = GUID::from_u128(0xa50a4bbd_8361_469c_90da_e9a40c7474df);
const IPANEL_PUT_BACKGROUND: usize = 8;
const IID_ISYSTEMNAVIGATIONMANAGERSTATICS: GUID = GUID::from_u128(0xdc52b5ce_bee0_4305_8c54_68228ed683b5);
const ISYSTEMNAVIGATIONMANAGERSTATICS_GETFORCURRENTVIEW: usize = 6;
const ISYSTEMNAVIGATIONMANAGER_ADD_BACKREQUESTED: usize = 6;
/// EventHandler<BackRequestedEventArgs> (uuid da especialização em windows.ui.core.h).
const IID_EVENTHANDLER_BACKREQUESTED: GUID = GUID::from_u128(0xca821060_002b_526d_8122_982630d7cdbe);
const IID_IBACKREQUESTEDEVENTARGS: GUID = GUID::from_u128(0xd603d28a_e411_4a4e_ba41_6a327a8675bc);
const IBACKREQUESTEDEVENTARGS_PUT_HANDLED: usize = 7;
// Teclado (InputPane)
const IID_IINPUTPANESTATICS: GUID = GUID::from_u128(0x95f4af3a_ef47_424a_9741_fd2815eba2bd);
const IINPUTPANESTATICS_GETFORCURRENTVIEW: usize = 6;
const IINPUTPANE_ADD_SHOWING: usize = 6;
const IINPUTPANE_ADD_HIDING: usize = 8;
const IID_IINPUTPANEVISIBILITYEVENTARGS: GUID = GUID::from_u128(0xd243e016_d907_4fcc_bb8d_f77baa5028f1);
const IINPUTPANEVISIBILITYEVENTARGS_GET_OCCLUDEDRECT: usize = 6;
const IINPUTPANEVISIBILITYEVENTARGS_PUT_ENSUREDFOCUSEDELEMENTINVIEW: usize = 7;
/// TypedEventHandler<InputPane, InputPaneVisibilityEventArgs> (uuid da especialização no header).
const IID_TYPEDEVENTHANDLER_INPUTPANE: GUID = GUID::from_u128(0xb813d684_d953_5a8a_9b30_78b79fb9147b);
// Rolagem (ScrollViewer.ChangeView com IReference<double>)
const IID_ISCROLLVIEWER2: GUID = GUID::from_u128(0x64e9be10_4dd1_494d_abf7_cbd3c577491d);
const ISCROLLVIEWER2_CHANGEVIEW: usize = 14;
const IID_IPROPERTYVALUESTATICS: GUID = GUID::from_u128(0x629bdbc8_d932_4ff4_96b9_8d96c5c1e858);
const IPROPERTYVALUESTATICS_CREATEDOUBLE: usize = 15;
const IID_IREFERENCE_DOUBLE: GUID = GUID::from_u128(0x2f2d6c29_5473_5f3e_92e7_96572bb990e2);
// Temporizador (DispatcherTimer)
const IID_IDISPATCHERTIMER: GUID = GUID::from_u128(0xd160ce46_cd22_4f5f_8c97_40e61da3e2dc);
const IDISPATCHERTIMER_PUT_INTERVAL: usize = 7;
const IDISPATCHERTIMER_ADD_TICK: usize = 9;
const IDISPATCHERTIMER_START: usize = 11;
/// EventHandler<IInspectable> (uuid da especialização em windows.foundation).
const IID_EVENTHANDLER_INSPECTABLE: GUID = GUID::from_u128(0xc50898f6_c536_5f47_8583_8b2c2438a13b);

const IAPPLICATIONSTATICS_START: usize = 7;
const IAPPLICATIONFACTORY_CREATEINSTANCE: usize = 6;
const IWINDOWSTATICS_GET_CURRENT: usize = 6;
const IWINDOW_GET_VISIBLE: usize = 7;
const IWINDOW_PUT_CONTENT: usize = 9;
const IWINDOW_ACTIVATE: usize = 20;
const IXAMLREADERSTATICS_LOAD: usize = 6;
const IFRAMEWORKELEMENT_FINDNAME: usize = 51;
const IBUTTONBASE_ADD_CLICK: usize = 14;
const ITEXTBOX_GET_TEXT: usize = 6;
const ITEXTBOX_PUT_TEXT: usize = 7;
const ITEXTBLOCK_GET_TEXT: usize = 26;
const ITEXTBLOCK_PUT_TEXT: usize = 27;

// ---------------------------------------------------------------------------
// Application: Start, agregação e OnLaunched
// ---------------------------------------------------------------------------

static ON_LAUNCHED: OnceLock<fn() -> Result<()>> = OnceLock::new();
/// Objeto interno criado pelo sistema na agregação (recebe as interfaces que não são nossas).
static APP_INNER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// O Application composto; precisa ficar vivo enquanto o app roda.
static APP_INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Inicia o app XAML. Só volta quando o app fecha. `on_launched` roda na thread
/// da interface quando o app abre: é onde a tela deve ser montada.
pub fn start(on_launched: fn() -> Result<()>) -> Result<()> {
    let _ = ON_LAUNCHED.set(on_launched);
    let statics = factory("Windows.UI.Xaml.Application", &IID_IAPPLICATIONSTATICS)?;
    let start: extern "system" fn(Ptr, Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IAPPLICATIONSTATICS_START)) };
    check(start(statics.0, &INIT_CALLBACK as *const _ as Ptr), "Application.Start")
}

/// Delegate com base IUnknown: QueryInterface, AddRef, Release, Invoke.
#[repr(C)]
struct DelegateVtbl<F> {
    query_interface: unsafe extern "system" fn(Ptr, *const GUID, *mut Ptr) -> HRESULT,
    add_ref: unsafe extern "system" fn(Ptr) -> u32,
    release: unsafe extern "system" fn(Ptr) -> u32,
    invoke: F,
}

type InitInvoke = unsafe extern "system" fn(Ptr, Ptr) -> HRESULT;

unsafe extern "system" fn init_qi(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    delegate_qi(this, iid, out, &IID_IAPPLICATIONINITIALIZATIONCALLBACK)
}

/// Delegates respondem por IUnknown, pela própria interface e por IAgileObject.
unsafe fn delegate_qi(this: Ptr, iid: *const GUID, out: *mut Ptr, own: &GUID) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if iid == own || *iid == IID_IUNKNOWN || *iid == IID_IAGILEOBJECT {
        *out = this;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}

/// ApplicationInitializationCallback: cria o Application por agregação.
unsafe extern "system" fn init_invoke(_this: Ptr, _params: Ptr) -> HRESULT {
    let result = (|| -> Result<()> {
        let fac = factory("Windows.UI.Xaml.Application", &IID_IAPPLICATIONFACTORY)?;
        let create: extern "system" fn(Ptr, Ptr, *mut Ptr, *mut Ptr) -> HRESULT =
            std::mem::transmute(fac.slot(IAPPLICATIONFACTORY_CREATEINSTANCE));
        let mut inner = null_mut();
        let mut instance = null_mut();
        check(
            create(fac.0, &APP_OUTER as *const _ as Ptr, &mut inner, &mut instance),
            "Application.CreateInstance",
        )?;
        APP_INNER.store(inner, Ordering::SeqCst);
        APP_INSTANCE.store(instance, Ordering::SeqCst);
        Ok(())
    })();
    match result {
        Ok(()) => S_OK,
        Err(e) => e.hr,
    }
}

static INIT_CALLBACK_VTBL: DelegateVtbl<InitInvoke> = DelegateVtbl {
    query_interface: init_qi,
    add_ref,
    release,
    invoke: init_invoke,
};
static INIT_CALLBACK: StaticObject<DelegateVtbl<InitInvoke>> =
    StaticObject { vtbl: &INIT_CALLBACK_VTBL };

#[repr(C)]
struct ApplicationOverridesVtbl {
    base: InspectableVtbl,
    on_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_launched: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_file_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_search_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_share_target_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_file_open_picker_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_file_save_picker_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_cached_file_updater_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
    on_window_created: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
}

/// QueryInterface do objeto externo: responde por IApplicationOverrides,
/// IUnknown e IInspectable; o resto vai para o objeto interno do sistema.
unsafe extern "system" fn outer_qi(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let id = &*iid;
    if *id == IID_IAPPLICATIONOVERRIDES || *id == IID_IUNKNOWN || *id == IID_IINSPECTABLE {
        *out = this;
        return S_OK;
    }
    if *id == IID_IAPPLICATIONOVERRIDES2 && ON_BACKGROUND.get().is_some() {
        *out = &APP_OUTER2 as *const _ as Ptr;
        return S_OK;
    }
    let inner = APP_INNER.load(Ordering::SeqCst);
    if inner.is_null() {
        *out = null_mut();
        return E_NOINTERFACE;
    }
    let inner_qi: unsafe extern "system" fn(Ptr, *const GUID, *mut Ptr) -> HRESULT =
        std::mem::transmute(*(*(inner as *const *const *const c_void)));
    inner_qi(inner, iid, out)
}

unsafe extern "system" fn override_ok(_: Ptr, _: Ptr) -> HRESULT {
    S_OK
}

/// A tela já foi montada? O Windows chama `OnLaunched` de novo quando o app,
/// ainda na memória, é aberto pelo bloco ou pela lista de apps (ex.: depois de
/// apagar e acender a tela). Visto no Lumia: montar de novo apagava a conversa
/// e trocava a conexão. Como no modelo do Visual Studio, aí só ativamos a janela.
static LAUNCHED: AtomicBool = AtomicBool::new(false);

/// Argumento da última abertura (bloco ou notificação), até o app pegar.
static LAUNCH_ARGUMENT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Windows.ApplicationModel.Activation.ILaunchActivatedEventArgs: get_Arguments.
const IID_ILAUNCHACTIVATEDEVENTARGS: GUID = GUID::from_u128(0xfbc93e26_a14a_4b4f_82b0_33bed920af52);
const ILAUNCHACTIVATEDEVENTARGS_GET_ARGUMENTS: usize = 6;
/// IToastNotificationActivatedEventArgs: get_Argument (o "launch" do toast).
const IID_ITOASTNOTIFICATIONACTIVATEDEVENTARGS: GUID = GUID::from_u128(0x92a86f82_5290_431d_be85_c4aaeeb8685f);
const ITOASTNOTIFICATIONACTIVATEDEVENTARGS_GET_ARGUMENT: usize = 6;
/// Toque no bloco (1607+): o argumento vem em TileActivatedInfo, na lista
/// das notificações que o bloco estava mostrando (a primeira é a da vez).
const IID_ILAUNCHACTIVATEDEVENTARGS2: GUID = GUID::from_u128(0x0fd37ebc_9dc9_46b5_9ace_bd95d4565345);
const ILAUNCHACTIVATEDEVENTARGS2_GET_TILEACTIVATEDINFO: usize = 6;
const ITILEACTIVATEDINFO_GET_RECENTLYSHOWNNOTIFICATIONS: usize = 6;
const IID_ISHOWNTILENOTIFICATION: GUID = GUID::from_u128(0x342d8988_5af2_481a_a6a3_f2fdc78de88e);
const ISHOWNTILENOTIFICATION_GET_ARGUMENTS: usize = 6;
const IVECTORVIEW_GETAT: usize = 6;
const IVECTORVIEW_GET_SIZE: usize = 7;

/// O argumento com que o app foi aberto pela última vez (o `launch` do toast
/// ou o `arguments` do bloco), uma vez só.
pub fn take_launch_argument() -> Option<String> {
    LAUNCH_ARGUMENT.lock().ok()?.take()
}

/// Guarda o argumento de `args` (ponteiro emprestado), se houver.
fn keep_argument(args: Ptr, iid: &GUID, slot: usize, what: &'static str) {
    if args.is_null() {
        return;
    }
    let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
    let Ok(typed) = borrowed.cast(iid, what) else { return };
    if let Ok(text) = typed.get_string(slot, what) {
        if !text.trim().is_empty() {
            if let Ok(mut a) = LAUNCH_ARGUMENT.lock() {
                *a = Some(text);
            }
        }
    }
}

/// Toque numa notificação (Windows 10): o sistema chama OnActivated, não
/// OnLaunched. Monta a tela se o app ainda não estava aberto.
unsafe extern "system" fn on_activated(this: Ptr, args: Ptr) -> HRESULT {
    keep_argument(
        args,
        &IID_ITOASTNOTIFICATIONACTIVATEDEVENTARGS,
        ITOASTNOTIFICATIONACTIVATEDEVENTARGS_GET_ARGUMENT,
        "ToastNotificationActivatedEventArgs.Argument",
    );
    launch_or_activate(this)
}

unsafe extern "system" fn on_launched(this: Ptr, args: Ptr) -> HRESULT {
    keep_argument(args, &IID_ILAUNCHACTIVATEDEVENTARGS, ILAUNCHACTIVATEDEVENTARGS_GET_ARGUMENTS, "LaunchActivatedEventArgs.Arguments");
    if let Some(text) = tile_argument(args) {
        if let Ok(mut a) = LAUNCH_ARGUMENT.lock() {
            *a = Some(text);
        }
    }
    launch_or_activate(this)
}

/// O `arguments` da notificação que o bloco mostrava quando foi tocado.
fn tile_argument(args: Ptr) -> Option<String> {
    if args.is_null() {
        return None;
    }
    let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
    let args2 = borrowed.cast(&IID_ILAUNCHACTIVATEDEVENTARGS2, "ILaunchActivatedEventArgs2").ok()?;
    let info = args2.get_ptr(ILAUNCHACTIVATEDEVENTARGS2_GET_TILEACTIVATEDINFO, "TileActivatedInfo").ok()?;
    if info.0.is_null() {
        return None;
    }
    let shown = info.get_ptr(ITILEACTIVATEDINFO_GET_RECENTLYSHOWNNOTIFICATIONS, "RecentlyShownNotifications").ok()?;
    if shown.0.is_null() {
        return None;
    }
    let size: extern "system" fn(Ptr, *mut u32) -> HRESULT = unsafe { std::mem::transmute(shown.slot(IVECTORVIEW_GET_SIZE)) };
    let mut n = 0u32;
    check(size(shown.0, &mut n), "RecentlyShownNotifications.Size").ok()?;
    if n == 0 {
        return None;
    }
    let get_at: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(shown.slot(IVECTORVIEW_GETAT)) };
    let mut item = std::ptr::null_mut();
    check(get_at(shown.0, 0, &mut item), "RecentlyShownNotifications.GetAt").ok()?;
    let item = ComPtr(item);
    let notification = item.cast(&IID_ISHOWNTILENOTIFICATION, "IShownTileNotification").ok()?;
    let text = notification.get_string(ISHOWNTILENOTIFICATION_GET_ARGUMENTS, "ShownTileNotification.Arguments").ok()?;
    (!text.trim().is_empty()).then_some(text)
}

unsafe fn launch_or_activate(_: Ptr) -> HRESULT {
    let Some(f) = ON_LAUNCHED.get() else {
        return E_POINTER;
    };
    if LAUNCHED.swap(true, Ordering::SeqCst) {
        return match activate_window() {
            Ok(()) => S_OK,
            Err(e) => e.hr,
        };
    }
    match f() {
        Ok(()) => S_OK,
        Err(e) => e.hr,
    }
}

static APP_OUTER_VTBL: ApplicationOverridesVtbl = ApplicationOverridesVtbl {
    base: InspectableVtbl {
        query_interface: outer_qi,
        add_ref,
        release,
        get_iids,
        get_runtime_class_name,
        get_trust_level,
    },
    on_activated,
    on_launched,
    on_file_activated: override_ok,
    on_search_activated: override_ok,
    on_share_target_activated: override_ok,
    on_file_open_picker_activated: override_ok,
    on_file_save_picker_activated: override_ok,
    on_cached_file_updater_activated: override_ok,
    on_window_created: override_ok,
};
static APP_OUTER: StaticObject<ApplicationOverridesVtbl> = StaticObject { vtbl: &APP_OUTER_VTBL };

// --- IApplicationOverrides2: OnBackgroundActivated (Windows 10 1607+) -------
//
// No modelo de processo único, uma tarefa de fundo registrada sem EntryPoint
// roda dentro do próprio app: o Windows chama OnBackgroundActivated (com o app
// aberto, pausado ou até sem processo, que ele então inicia). O objeto externo
// responde por esta interface com um segundo objeto estático.

const IID_IAPPLICATIONOVERRIDES2: GUID = GUID::from_u128(0xdb5cd2b9_d3b4_558c_c64e_0434fd1bd889);

#[repr(C)]
struct ApplicationOverrides2Vtbl {
    base: InspectableVtbl,
    on_background_activated: unsafe extern "system" fn(Ptr, Ptr) -> HRESULT,
}

static ON_BACKGROUND: OnceLock<fn(Ptr)> = OnceLock::new();

/// Registra quem trata as ativações em segundo plano. `callback` recebe o
/// ponteiro emprestado de IBackgroundActivatedEventArgs (veja
/// `background::Activation`). Chame antes de `start`.
pub fn on_background_activated(callback: fn(Ptr)) {
    let _ = ON_BACKGROUND.set(callback);
}

unsafe extern "system" fn outer2_qi(_this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    // A identidade (IUnknown/IInspectable) é a do objeto externo principal.
    outer_qi(&APP_OUTER as *const _ as Ptr, iid, out)
}

unsafe extern "system" fn on_background_activated_thunk(_: Ptr, args: Ptr) -> HRESULT {
    if let Some(f) = ON_BACKGROUND.get() {
        f(args);
    }
    S_OK
}

static APP_OUTER2_VTBL: ApplicationOverrides2Vtbl = ApplicationOverrides2Vtbl {
    base: InspectableVtbl {
        query_interface: outer2_qi,
        add_ref,
        release,
        get_iids,
        get_runtime_class_name,
        get_trust_level,
    },
    on_background_activated: on_background_activated_thunk,
};
static APP_OUTER2: StaticObject<ApplicationOverrides2Vtbl> = StaticObject { vtbl: &APP_OUTER2_VTBL };

// ---------------------------------------------------------------------------
// Montar a tela e mexer nos controles
// ---------------------------------------------------------------------------

/// Cria a árvore de controles a partir de um texto XAML (só controles do sistema).
pub fn load(xaml: &str) -> Result<ComPtr> {
    let statics = factory("Windows.UI.Xaml.Markup.XamlReader", &IID_IXAMLREADERSTATICS)?;
    let load: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IXAMLREADERSTATICS_LOAD)) };
    let text = HString::new(xaml)?;
    let mut root = null_mut();
    check(load(statics.0, text.0, &mut root), "XamlReader.Load")?;
    Ok(ComPtr(root))
}

/// Põe `root` como conteúdo da janela e ativa a janela (tira a tela de abertura).
pub fn show(root: &ComPtr) -> Result<()> {
    let statics = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?;
    let window = statics.get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
    let element = root.cast(&IID_IUIELEMENT, "IUIElement")?;
    let put: extern "system" fn(Ptr, Ptr) -> HRESULT =
        unsafe { std::mem::transmute(window.slot(IWINDOW_PUT_CONTENT)) };
    check(put(window.0, element.0), "Window.Content")?;
    activate_window()
}

/// A janela do app está na tela? Falso com o app pausado, minimizado ou
/// iniciado só em segundo plano (sem janela).
pub fn window_visible() -> bool {
    let visible = || -> Result<bool> {
        let statics = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?;
        let window = statics.get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
        if window.0.is_null() {
            return Ok(false);
        }
        let get: extern "system" fn(Ptr, *mut u8) -> HRESULT = unsafe { std::mem::transmute(window.slot(IWINDOW_GET_VISIBLE)) };
        let mut v = 0u8;
        check(get(window.0, &mut v), "Window.Visible")?;
        Ok(v != 0)
    };
    visible().unwrap_or(false)
}

/// Ativa a janela atual (tira a tela de abertura / traz o app para a frente).
fn activate_window() -> Result<()> {
    let statics = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?;
    let window = statics.get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
    let activate: extern "system" fn(Ptr) -> HRESULT =
        unsafe { std::mem::transmute(window.slot(IWINDOW_ACTIVATE)) };
    check(activate(window.0), "Window.Activate")
}

/// Windows.Foundation.Rect (em pixels efetivos).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.0}x{:.0} em ({:.0},{:.0})", self.width, self.height, self.x, self.y)
    }
}

/// Medidas da tela para diagnóstico.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub window: Rect,
    pub visible: Rect,
    /// Modo antes de pedirmos UseVisible (0 = UseVisible, 1 = UseCoreWindow).
    pub mode_before: i32,
    /// Se o sistema aceitou o pedido.
    pub applied: bool,
}

/// Pede que o conteúdo use só a área visível (sem ficar por baixo da barra de
/// status e dos botões de navegação na tela) e devolve as medidas.
pub fn use_visible_bounds() -> Result<Bounds> {
    let statics = factory("Windows.UI.ViewManagement.ApplicationView", &IID_IAPPLICATIONVIEWSTATICS2)?;
    let view = statics
        .get_ptr(IAPPLICATIONVIEWSTATICS2_GETFORCURRENTVIEW, "ApplicationView.GetForCurrentView")?
        .cast(&IID_IAPPLICATIONVIEW2, "IApplicationView2")?;
    let mode_before = view.get_i32(IAPPLICATIONVIEW2_GET_DESIREDBOUNDSMODE, "DesiredBoundsMode")?;
    let set: extern "system" fn(Ptr, i32, *mut u8) -> HRESULT =
        unsafe { std::mem::transmute(view.slot(IAPPLICATIONVIEW2_SETDESIREDBOUNDSMODE)) };
    let mut ok = 0u8;
    check(set(view.0, BOUNDS_MODE_USE_VISIBLE, &mut ok), "SetDesiredBoundsMode")?;
    let get_rect = |obj: &ComPtr, index: usize, what: &'static str| -> Result<Rect> {
        let f: extern "system" fn(Ptr, *mut Rect) -> HRESULT = unsafe { std::mem::transmute(obj.slot(index)) };
        let mut r = Rect::default();
        check(f(obj.0, &mut r), what)?;
        Ok(r)
    };
    let visible = get_rect(&view, IAPPLICATIONVIEW2_GET_VISIBLEBOUNDS, "VisibleBounds")?;
    let window = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?
        .get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
    let window = get_rect(&window, IWINDOW_GET_BOUNDS, "Window.Bounds")?;
    Ok(Bounds { window, visible, mode_before, applied: ok != 0 })
}

/// Acha um controle pelo `x:Name`.
pub fn find(root: &ComPtr, name: &str) -> Result<ComPtr> {
    let fe = root.cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement")?;
    let find: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_FINDNAME)) };
    let n = HString::new(name)?;
    let mut found = null_mut();
    check(find(fe.0, n.0, &mut found), "FrameworkElement.FindName")?;
    if found.is_null() {
        return Err(Error { hr: E_POINTER, what: "FindName: controle não encontrado" });
    }
    Ok(ComPtr(found))
}

pub fn text_box_text(text_box: &ComPtr) -> Result<String> {
    text_box.cast(&IID_ITEXTBOX, "ITextBox")?.get_string(ITEXTBOX_GET_TEXT, "TextBox.Text")
}

pub fn set_text_box_text(text_box: &ComPtr, text: &str) -> Result<()> {
    text_box.cast(&IID_ITEXTBOX, "ITextBox")?.put_string(ITEXTBOX_PUT_TEXT, text, "TextBox.Text")
}

pub fn text_block_text(text_block: &ComPtr) -> Result<String> {
    text_block.cast(&IID_ITEXTBLOCK, "ITextBlock")?.get_string(ITEXTBLOCK_GET_TEXT, "TextBlock.Text")
}

pub fn set_text_block_text(text_block: &ComPtr, text: &str) -> Result<()> {
    text_block.cast(&IID_ITEXTBLOCK, "ITextBlock")?.put_string(ITEXTBLOCK_PUT_TEXT, text, "TextBlock.Text")
}

/// Texto digitado num PasswordBox. Fica só na memória de quem chamou.
pub fn password_box_text(password_box: &ComPtr) -> Result<String> {
    password_box.cast(&IID_IPASSWORDBOX, "IPasswordBox")?.get_string(IPASSWORDBOX_GET_PASSWORD, "PasswordBox.Password")
}

pub fn set_password_box_text(password_box: &ComPtr, text: &str) -> Result<()> {
    password_box
        .cast(&IID_IPASSWORDBOX, "IPasswordBox")?
        .put_string(IPASSWORDBOX_PUT_PASSWORD, text, "PasswordBox.Password")
}

/// Liga ou desliga um controle (botão, caixa de texto...).
pub fn set_enabled(control: &ComPtr, enabled: bool) -> Result<()> {
    control.cast(&IID_ICONTROL, "IControl")?.put_bool(ICONTROL_PUT_ISENABLED, enabled, "Control.IsEnabled")
}

/// Troca o conteúdo de um botão (ou outro ContentControl) por um texto.
pub fn set_content_text(control: &ComPtr, text: &str) -> Result<()> {
    let statics = factory("Windows.Foundation.PropertyValue", &IID_IPROPERTYVALUESTATICS)?;
    let create: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IPROPERTYVALUESTATICS_CREATESTRING)) };
    let text = HString::new(text)?;
    let mut boxed = null_mut();
    check(create(statics.0, text.0, &mut boxed), "PropertyValue.CreateString")?;
    let boxed = ComPtr(boxed);
    let content = control.cast(&IID_ICONTENTCONTROL, "IContentControl")?;
    let put: extern "system" fn(Ptr, Ptr) -> HRESULT =
        unsafe { std::mem::transmute(content.slot(ICONTENTCONTROL_PUT_CONTENT)) };
    check(put(content.0, boxed.0), "ContentControl.Content")
}

/// Troca os itens de uma lista (ListView/ItemsControl) por textos.
pub fn set_list_items(list: &ComPtr, items: &[String]) -> Result<()> {
    let vector = list_vector(list)?;
    let clear: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_CLEAR)) };
    check(clear(vector.0), "Items.Clear")?;
    let statics = factory("Windows.Foundation.PropertyValue", &IID_IPROPERTYVALUESTATICS)?;
    let create: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IPROPERTYVALUESTATICS_CREATESTRING)) };
    let append: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_APPEND)) };
    for item in items {
        let text = HString::new(item)?;
        let mut boxed = null_mut();
        check(create(statics.0, text.0, &mut boxed), "PropertyValue.CreateString")?;
        let boxed = ComPtr(boxed);
        check(append(vector.0, boxed.0), "Items.Append")?;
    }
    Ok(())
}

/// Índice do item selecionado na lista, ou -1.
pub fn selected_index(list: &ComPtr) -> Result<i32> {
    list.cast(&IID_ISELECTOR, "ISelector")?.get_i32(ISELECTOR_GET_SELECTEDINDEX, "Selector.SelectedIndex")
}

/// Seleciona um item (-1: nenhum). Também dispara o evento de seleção.
pub fn set_selected_index(list: &ComPtr, index: i32) -> Result<()> {
    list.cast(&IID_ISELECTOR, "ISelector")?.put_i32(ISELECTOR_PUT_SELECTEDINDEX, index, "Selector.SelectedIndex")
}

/// Coleção de itens de uma lista, como IVector<IInspectable>.
fn list_vector(list: &ComPtr) -> Result<ComPtr> {
    let control = list.cast(&IID_IITEMSCONTROL, "IItemsControl")?;
    let collection = control.get_ptr(IITEMSCONTROL_GET_ITEMS, "ItemsControl.Items")?;
    collection.cast(&IID_IVECTOR_INSPECTABLE, "IVector<IInspectable>")
}

fn vector_append(vector: &ComPtr, item: &ComPtr) -> Result<()> {
    let append: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_APPEND)) };
    check(append(vector.0, item.0), "Items.Append")
}

/// Troca os itens de uma lista por controles montados de textos XAML (cada
/// texto com o seu `xmlns`). Serve para itens com avatar, nome, horário...
pub fn set_list_elements(list: &ComPtr, items: &[String]) -> Result<()> {
    let vector = list_vector(list)?;
    let clear: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_CLEAR)) };
    check(clear(vector.0), "Items.Clear")?;
    for item in items {
        vector_append(&vector, &load(item)?)?;
    }
    Ok(())
}

/// Troca, no lugar, o item da lista cujo `x:Name` é `name` (sem redesenhar a
/// lista toda: ex. uma reação nova num balão). `Ok(false)`: não está na lista.
pub fn replace_named_element(list: &ComPtr, name: &str, item: &str) -> Result<bool> {
    const IVECTOR_GETAT: usize = 6;
    const IVECTOR_GET_SIZE: usize = 7;
    const IVECTOR_SETAT: usize = 10;
    let vector = list_vector(list)?;
    let size: extern "system" fn(Ptr, *mut u32) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_GET_SIZE)) };
    let get_at: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_GETAT)) };
    let set_at: extern "system" fn(Ptr, u32, Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_SETAT)) };
    let mut n = 0u32;
    check(size(vector.0, &mut n), "Items.Size")?;
    for i in (0..n).rev() {
        let mut out = std::ptr::null_mut();
        check(get_at(vector.0, i, &mut out), "Items.GetAt")?;
        let current = ComPtr(out);
        let found = current
            .cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement")
            .and_then(|e| e.get_string(IFRAMEWORKELEMENT_GET_NAME, "FrameworkElement.Name"))
            .is_ok_and(|n| n == name);
        if found {
            let new_item = load(item)?;
            check(set_at(vector.0, i, new_item.0), "Items.SetAt")?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// Tira `item` (um elemento já montado) dos itens de `list` (ex. uma
/// PivotItem do Pivot). `Ok(false)`: não estava lá.
pub fn remove_item(list: &ComPtr, item: &ComPtr) -> Result<bool> {
    const IVECTOR_INDEXOF: usize = 9;
    const IVECTOR_REMOVEAT: usize = 12;
    let vector = list_vector(list)?;
    let index_of: extern "system" fn(Ptr, Ptr, *mut u32, *mut u8) -> HRESULT =
        unsafe { std::mem::transmute(vector.slot(IVECTOR_INDEXOF)) };
    let remove_at: extern "system" fn(Ptr, u32) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_REMOVEAT)) };
    let (mut index, mut found) = (0u32, 0u8);
    check(index_of(vector.0, item.0, &mut index, &mut found), "Items.IndexOf")?;
    if found == 0 {
        return Ok(false);
    }
    check(remove_at(vector.0, index), "Items.RemoveAt")?;
    Ok(true)
}

/// Põe de volta, no fim de `list`, um elemento já montado (ver `remove_item`).
pub fn append_item(list: &ComPtr, item: &ComPtr) -> Result<()> {
    vector_append(&list_vector(list)?, item)
}

/// Acrescenta um item (texto XAML com `xmlns`) no fim da lista.
pub fn append_list_element(list: &ComPtr, item: &str) -> Result<()> {
    vector_append(&list_vector(list)?, &load(item)?)
}

/// Escapa texto para pôr dentro de um atributo ou elemento XAML.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if let Some(old) = crate::emoji::fallback(c) {
            out.push_str(old); // emoji que o 1703 não desenha
            continue;
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '{' if out.is_empty() => out.push_str("{}{"), // "{" no começo seria uma extensão de marcação
            c => out.push(c),
        }
    }
    out
}

thread_local! {
    static SELECTIONS: std::cell::RefCell<Vec<fn()>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Chama `callback` quando a seleção da lista muda (até 12 listas por app).
pub fn on_selection_changed(list: &ComPtr, callback: fn()) -> Result<()> {
    const SLOTS: [fn(Ptr); 12] = [
        |_| changed(0), |_| changed(1), |_| changed(2), |_| changed(3),
        |_| changed(4), |_| changed(5), |_| changed(6), |_| changed(7),
        |_| changed(8), |_| changed(9), |_| changed(10), |_| changed(11),
    ];
    fn changed(i: usize) {
        if let Some(f) = SELECTIONS.with(|c| c.borrow().get(i).copied()) {
            f();
        }
    }
    let index = SELECTIONS.with(|c| {
        let mut c = c.borrow_mut();
        c.push(callback);
        c.len() - 1
    });
    let slot = *SLOTS.get(index).ok_or(Error { hr: E_POINTER, what: "on_selection_changed: listas demais" })?;
    let selector = list.cast(&IID_ISELECTOR, "ISelector")?;
    subscribe(
        &selector,
        ISELECTOR_ADD_SELECTIONCHANGED,
        IID_ISELECTIONCHANGEDEVENTHANDLER,
        slot,
        "Selector.SelectionChanged",
    )
}

thread_local! {
    static BACK: std::cell::Cell<Option<fn() -> bool>> = const { std::cell::Cell::new(None) };
}

/// Botão voltar do aparelho. `callback` devolve `true` se tratou o voltar
/// (ex.: fechou a conversa); `false` deixa o Windows fazer o padrão (sair do app).
pub fn on_back_requested(callback: fn() -> bool) -> Result<()> {
    BACK.with(|b| b.set(Some(callback)));
    let statics = factory("Windows.UI.Core.SystemNavigationManager", &IID_ISYSTEMNAVIGATIONMANAGERSTATICS)?;
    let manager = statics.get_ptr(ISYSTEMNAVIGATIONMANAGERSTATICS_GETFORCURRENTVIEW, "SystemNavigationManager")?;
    subscribe(
        &manager,
        ISYSTEMNAVIGATIONMANAGER_ADD_BACKREQUESTED,
        IID_EVENTHANDLER_BACKREQUESTED,
        |args| {
            let handled = BACK.with(|b| b.get()).is_some_and(|f| f());
            if handled && !args.is_null() {
                // `args` é emprestado: não pode ser liberado aqui.
                let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
                if let Ok(a) = borrowed.cast(&IID_IBACKREQUESTEDEVENTARGS, "IBackRequestedEventArgs") {
                    let _ = a.put_bool(IBACKREQUESTEDEVENTARGS_PUT_HANDLED, true, "BackRequested.Handled");
                }
            }
        },
        "SystemNavigationManager.BackRequested",
    )
}

/// Mostra ou esconde um controle (Visibility: Visible = 0, Collapsed = 1).
/// Escondido, ele não ocupa espaço na tela.
pub fn set_visible(element: &ComPtr, visible: bool) -> Result<()> {
    element
        .cast(&IID_IUIELEMENT, "IUIElement")?
        .put_i32(IUIELEMENT_PUT_VISIBILITY, if visible { 0 } else { 1 }, "UIElement.Visibility")
}

// ---------------------------------------------------------------------------
// Tratadores de evento (delegates com Invoke(sender, args))
// ---------------------------------------------------------------------------

type HandlerInvoke = unsafe extern "system" fn(Ptr, Ptr, Ptr) -> HRESULT;

/// Um tratador de evento: vtable, a interface que ele implementa e a função
/// Rust a chamar (recebe o ponteiro dos argumentos do evento). Fica alocado
/// para sempre: os eventos que usamos vivem o app inteiro.
#[repr(C)]
struct Handler {
    vtbl: &'static DelegateVtbl<HandlerInvoke>,
    iid: GUID,
    callback: fn(Ptr),
}

unsafe extern "system" fn handler_qi(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    let own = (*(this as *const Handler)).iid;
    delegate_qi(this, iid, out, &own)
}

unsafe extern "system" fn handler_invoke(this: Ptr, _sender: Ptr, args: Ptr) -> HRESULT {
    let handler = &*(this as *const Handler);
    (handler.callback)(args);
    S_OK
}

static HANDLER_VTBL: DelegateVtbl<HandlerInvoke> = DelegateVtbl {
    query_interface: handler_qi,
    add_ref,
    release,
    invoke: handler_invoke,
};

fn new_handler(iid: GUID, callback: fn(Ptr)) -> Ptr {
    let h: &'static Handler = Box::leak(Box::new(Handler { vtbl: &HANDLER_VTBL, iid, callback }));
    h as *const _ as Ptr
}

/// Assina um evento: chama o método `add_*` na posição `index` de `source`.
fn subscribe(source: &ComPtr, index: usize, iid: GUID, callback: fn(Ptr), what: &'static str) -> Result<()> {
    let add: extern "system" fn(Ptr, Ptr, *mut i64) -> HRESULT =
        unsafe { std::mem::transmute(source.slot(index)) };
    let mut token = 0i64;
    check(add(source.0, new_handler(iid, callback), &mut token), what)
}

thread_local! {
    /// Funções de clique por botão (o tratador só carrega um ponteiro de função
    /// sem argumentos; a do usuário fica aqui).
    static CLICKS: std::cell::RefCell<Vec<fn()>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Chama `callback` (na thread da interface) quando o botão for tocado.
pub fn on_click(button: &ComPtr, callback: fn()) -> Result<()> {
    let base = button.cast(&IID_IBUTTONBASE, "IButtonBase")?;
    subscribe(&base, IBUTTONBASE_ADD_CLICK, IID_IROUTEDEVENTHANDLER, routed_slot(callback)?, "ButtonBase.Click")
}

/// Chama `callback` quando um ToggleSwitch muda (ligado/desligado).
pub fn on_toggled(toggle: &ComPtr, callback: fn()) -> Result<()> {
    let switch = toggle.cast(&IID_ITOGGLESWITCH, "IToggleSwitch")?;
    subscribe(&switch, ITOGGLESWITCH_ADD_TOGGLED, IID_IROUTEDEVENTHANDLER, routed_slot(callback)?, "ToggleSwitch.Toggled")
}

/// Tratador de RoutedEvent (clique, Toggled) que chama a função guardada no
/// mesmo índice. Até 96 por app, somando botões e chaves.
fn routed_slot(callback: fn()) -> Result<fn(Ptr)> {
    const SLOTS: [fn(Ptr); 96] = [
        |_| call(0), |_| call(1), |_| call(2), |_| call(3),
        |_| call(4), |_| call(5), |_| call(6), |_| call(7),
        |_| call(8), |_| call(9), |_| call(10), |_| call(11),
        |_| call(12), |_| call(13), |_| call(14), |_| call(15),
        |_| call(16), |_| call(17), |_| call(18), |_| call(19),
        |_| call(20), |_| call(21), |_| call(22), |_| call(23),
        |_| call(24), |_| call(25), |_| call(26), |_| call(27),
        |_| call(28), |_| call(29), |_| call(30), |_| call(31),
        |_| call(32), |_| call(33), |_| call(34), |_| call(35),
        |_| call(36), |_| call(37), |_| call(38), |_| call(39),
        |_| call(40), |_| call(41), |_| call(42), |_| call(43),
        |_| call(44), |_| call(45), |_| call(46), |_| call(47),
        |_| call(48), |_| call(49), |_| call(50), |_| call(51),
        |_| call(52), |_| call(53), |_| call(54), |_| call(55),
        |_| call(56), |_| call(57), |_| call(58), |_| call(59),
        |_| call(60), |_| call(61), |_| call(62), |_| call(63),
        |_| call(64), |_| call(65), |_| call(66), |_| call(67),
        |_| call(68), |_| call(69), |_| call(70), |_| call(71),
        |_| call(72), |_| call(73), |_| call(74), |_| call(75),
        |_| call(76), |_| call(77), |_| call(78), |_| call(79),
        |_| call(80), |_| call(81), |_| call(82), |_| call(83),
        |_| call(84), |_| call(85), |_| call(86), |_| call(87),
        |_| call(88), |_| call(89), |_| call(90), |_| call(91),
        |_| call(92), |_| call(93), |_| call(94), |_| call(95),
    ];
    fn call(i: usize) {
        if let Some(f) = CLICKS.with(|c| c.borrow().get(i).copied()) {
            f();
        }
    }
    let index = CLICKS.with(|c| {
        let mut c = c.borrow_mut();
        c.push(callback);
        c.len() - 1
    });
    SLOTS.get(index).copied().ok_or(Error { hr: E_POINTER, what: "botões/chaves demais" })
}

// ---------------------------------------------------------------------------
// Segurar em cima de um item (menu de mensagem) e área de transferência
// ---------------------------------------------------------------------------

// Posições conferidas nos headers do SDK 10.0.22621.
const IUIELEMENT_ADD_HOLDING: usize = 77;
const IUIELEMENT_ADD_RIGHTTAPPED: usize = 79;
const IID_IHOLDINGEVENTHANDLER: GUID = GUID::from_u128(0xecae8ccd_8e5e_4fbe_9846_30a6370afcdf);
const IID_IRIGHTTAPPEDEVENTHANDLER: GUID = GUID::from_u128(0x2532a062_f447_4950_9c46_f1e34a2c2238);
const IID_IHOLDINGROUTEDEVENTARGS: GUID = GUID::from_u128(0xc246ff23_d80d_44de_8db9_0d815e269ac0);
const IHOLDINGROUTEDEVENTARGS_GET_HOLDINGSTATE: usize = 7;
const IID_IROUTEDEVENTARGS: GUID = GUID::from_u128(0x5c985ac6_d802_4b38_a223_bf070c43fedf);
const IROUTEDEVENTARGS_GET_ORIGINALSOURCE: usize = 6;
const IID_IDEPENDENCYOBJECT: GUID = GUID::from_u128(0x5c526665_f60e_4912_af59_5fe0680f089d);
const IID_IVISUALTREEHELPERSTATICS: GUID = GUID::from_u128(0xe75758c4_d25d_4b1d_971f_596f17f12baa);
const IVISUALTREEHELPERSTATICS_GETPARENT: usize = 12;
const IFRAMEWORKELEMENT_GET_NAME: usize = 33;
const IID_IDATAPACKAGE: GUID = GUID::from_u128(0x61ebf5c7_efea_4346_9554_981d7e198ffe);
const IDATAPACKAGE_SETTEXT: usize = 16;
const IID_ICLIPBOARDSTATICS: GUID = GUID::from_u128(0xc627e291_34e2_4963_8eed_93cbb0ea3d70);
const ICLIPBOARDSTATICS_SETCONTENT: usize = 7;

thread_local! {
    /// Quem trata o "segurou em cima" (recebe o nome do elemento achado) e o
    /// começo do nome que procuramos.
    static HOLD: std::cell::RefCell<Option<(fn(String), &'static str)>> = const { std::cell::RefCell::new(None) };
}

/// Segurar o dedo (ou botão direito do mouse) em cima de algo dentro de
/// `element`: sobe da origem do toque até o primeiro elemento cujo `x:Name`
/// começa com `prefix` e chama `callback` com esse nome.
pub fn on_hold(element: &ComPtr, prefix: &'static str, callback: fn(String)) -> Result<()> {
    HOLD.with(|h| *h.borrow_mut() = Some((callback, prefix)));
    let ui = element.cast(&IID_IUIELEMENT, "IUIElement")?;
    subscribe(&ui, IUIELEMENT_ADD_HOLDING, IID_IHOLDINGEVENTHANDLER, hold_started, "UIElement.Holding")?;
    subscribe(&ui, IUIELEMENT_ADD_RIGHTTAPPED, IID_IRIGHTTAPPEDEVENTHANDLER, hold_now, "UIElement.RightTapped")
}

fn hold_started(args: Ptr) {
    if args.is_null() {
        return;
    }
    let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
    // Só no começo (Started = 0); o fim e o cancelamento também chegam aqui.
    let started = borrowed
        .cast(&IID_IHOLDINGROUTEDEVENTARGS, "IHoldingRoutedEventArgs")
        .and_then(|a| a.get_i32(IHOLDINGROUTEDEVENTARGS_GET_HOLDINGSTATE, "HoldingState"))
        .is_ok_and(|state| state == 0);
    if started {
        hold_now(args);
    }
}

fn hold_now(args: Ptr) {
    if args.is_null() {
        return;
    }
    let Some((callback, prefix)) = HOLD.with(|h| *h.borrow()) else { return };
    let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
    let Ok(routed) = borrowed.cast(&IID_IROUTEDEVENTARGS, "IRoutedEventArgs") else { return };
    let Ok(source) = routed.get_ptr(IROUTEDEVENTARGS_GET_ORIGINALSOURCE, "OriginalSource") else { return };
    if let Some(name) = find_named_ancestor(source, prefix) {
        callback(name);
    }
}

/// Sobe pela árvore visual até um elemento com nome começando por `prefix`.
fn find_named_ancestor(start: ComPtr, prefix: &str) -> Option<String> {
    let helper = factory("Windows.UI.Xaml.Media.VisualTreeHelper", &IID_IVISUALTREEHELPERSTATICS).ok()?;
    let get_parent: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(helper.slot(IVISUALTREEHELPERSTATICS_GETPARENT)) };
    let mut current = start;
    for _ in 0..40 {
        if current.0.is_null() {
            return None;
        }
        if let Ok(element) = current.cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement") {
            if let Ok(name) = element.get_string(IFRAMEWORKELEMENT_GET_NAME, "FrameworkElement.Name") {
                if name.starts_with(prefix) {
                    return Some(name);
                }
            }
        }
        let dependency = current.cast(&IID_IDEPENDENCYOBJECT, "IDependencyObject").ok()?;
        let mut parent = std::ptr::null_mut();
        if check(get_parent(helper.0, dependency.0, &mut parent), "VisualTreeHelper.GetParent").is_err() {
            return None;
        }
        current = ComPtr(parent);
    }
    None
}

/// Copia `text` para a área de transferência do Windows.
pub fn copy_text(text: &str) -> Result<()> {
    let package = activate("Windows.ApplicationModel.DataTransfer.DataPackage", &IID_IDATAPACKAGE)?;
    package.put_string(IDATAPACKAGE_SETTEXT, text, "DataPackage.SetText")?;
    let clipboard = factory("Windows.ApplicationModel.DataTransfer.Clipboard", &IID_ICLIPBOARDSTATICS)?;
    let set: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(clipboard.slot(ICLIPBOARDSTATICS_SETCONTENT)) };
    check(set(clipboard.0, package.0), "Clipboard.SetContent")
}

/// Um ToggleSwitch está ligado?
pub fn toggle_is_on(toggle: &ComPtr) -> Result<bool> {
    let switch = toggle.cast(&IID_ITOGGLESWITCH, "IToggleSwitch")?;
    let get: extern "system" fn(Ptr, *mut u8) -> HRESULT =
        unsafe { std::mem::transmute(switch.slot(ITOGGLESWITCH_GET_ISON)) };
    let mut on = 0u8;
    check(get(switch.0, &mut on), "ToggleSwitch.IsOn")?;
    Ok(on != 0)
}

/// Liga ou desliga um ToggleSwitch (dispara o Toggled).
pub fn set_toggle(toggle: &ComPtr, on: bool) -> Result<()> {
    toggle.cast(&IID_ITOGGLESWITCH, "IToggleSwitch")?.put_bool(ITOGGLESWITCH_PUT_ISON, on, "ToggleSwitch.IsOn")
}

/// Troca o fundo de um painel (Grid, StackPanel...) por uma cor "#RRGGBB".
pub fn set_background(panel: &ComPtr, color: &str) -> Result<()> {
    let brush = load(&format!(
        r#"<SolidColorBrush xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Color="{}"/>"#,
        escape(color)
    ))?;
    let panel = panel.cast(&IID_IPANEL, "IPanel")?;
    let put: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(panel.slot(IPANEL_PUT_BACKGROUND)) };
    check(put(panel.0, brush.0), "Panel.Background")
}

// ---------------------------------------------------------------------------
// Manter a tela dentro da área visível e acima do teclado
// ---------------------------------------------------------------------------

/// Windows.UI.Xaml.Thickness.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Thickness {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

thread_local! {
    static LAYOUT_ROOT: std::cell::RefCell<Option<ComPtr>> = const { std::cell::RefCell::new(None) };
    /// Topo do teclado na tela (pixels efetivos), quando ele está aberto.
    static KEYBOARD_TOP: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Margens para o conteúdo caber em `visible`, e acima de `keyboard_top` se houver.
/// No Lumia 640 XL o XAML desenha na janela inteira (731 de altura) mesmo com
/// UseVisible; a área visível exclui a barra de status (24) e os botões de
/// navegação na tela (48).
fn margins(window: Rect, visible: Rect, keyboard_top: Option<f32>) -> Thickness {
    let window_bottom = window.y + window.height;
    let mut usable_bottom = visible.y + visible.height;
    if let Some(top) = keyboard_top {
        usable_bottom = usable_bottom.min(top);
    }
    let clamp = |v: f32| f64::from(v.max(0.0));
    Thickness {
        left: clamp(visible.x - window.x),
        top: clamp(visible.y - window.y),
        right: clamp((window.x + window.width) - (visible.x + visible.width)),
        bottom: clamp(window_bottom - usable_bottom),
    }
}

/// Recalcula e aplica as margens no elemento raiz.
fn apply_margins() {
    let result = LAYOUT_ROOT.with(|r| -> Result<()> {
        let r = r.borrow();
        let Some(root) = r.as_ref() else { return Ok(()) };
        let b = use_visible_bounds()?;
        let t = margins(b.window, b.visible, KEYBOARD_TOP.with(|k| k.get()));
        let fe = root.cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement")?;
        put_margin(&fe, t)?;
        // Confere lendo de volta (get_Margin devolve por ponteiro, sem a armadilha acima).
        let get: extern "system" fn(Ptr, *mut Thickness) -> HRESULT =
            unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_GET_MARGIN)) };
        let mut back = Thickness::default();
        check(get(fe.0, &mut back), "FrameworkElement.Margin (leitura)")?;
        if back != t {
            return Err(Error { hr: E_POINTER, what: "a margem lida de volta não confere" });
        }
        Ok(())
    });
    if let Err(e) = result {
        LAST_LAYOUT_ERROR.with(|l| *l.borrow_mut() = Some(e.to_string()));
    }
}

/// FrameworkElement.Margin = t.
///
/// Armadilha do ARM32: `Thickness` são 4 doubles, um "agregado homogêneo de
/// ponto flutuante". O MSVC (lado do Windows) passa isso nos registradores
/// d0-d3, mas o rustc só usa registradores VFP para agregados quando o alvo
/// LLVM termina em "hf" - e o do Lumia é `thumbv7a-pc-windows-msvc`. Passando a
/// struct por valor, o Windows lia lixo e a tela ia parar fora da vista (tela
/// escura no 640 XL). Quatro doubles soltos vão em d0-d3, igual ao MSVC.
/// Nos outros alvos (x86/x64) a struct por valor segue a convenção certa.
fn put_margin(fe: &ComPtr, t: Thickness) -> Result<()> {
    #[cfg(target_arch = "arm")]
    {
        let put: extern "system" fn(Ptr, f64, f64, f64, f64) -> HRESULT =
            unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_PUT_MARGIN)) };
        check(put(fe.0, t.left, t.top, t.right, t.bottom), "FrameworkElement.Margin")
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let put: extern "system" fn(Ptr, Thickness) -> HRESULT =
            unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_PUT_MARGIN)) };
        check(put(fe.0, t), "FrameworkElement.Margin")
    }
}

thread_local! {
    /// Último erro ao aplicar margens (o app não tem console; quem quiser mostra).
    static LAST_LAYOUT_ERROR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Último erro ao ajustar a tela, se houve.
pub fn last_layout_error() -> Option<String> {
    LAST_LAYOUT_ERROR.with(|l| l.borrow().clone())
}

fn on_window_size_changed(_args: Ptr) {
    apply_margins();
}

/// A barra de navegação do Windows apareceu ou sumiu (a janela não muda de
/// tamanho, então o SizeChanged não vem).
fn on_visible_bounds_changed(_args: Ptr) {
    apply_margins();
}

thread_local! {
    static ON_ACTIVATED: std::cell::Cell<Option<fn(bool)>> = const { std::cell::Cell::new(None) };
    static ON_VISIBILITY: std::cell::Cell<Option<fn(bool)>> = const { std::cell::Cell::new(None) };
}

fn on_window_activated(args: Ptr) {
    let args = std::mem::ManuallyDrop::new(ComPtr(args));
    // CoreWindowActivationState: 0 CodeActivated, 1 Deactivated, 2 PointerActivated.
    let state = args
        .cast(&IID_IWINDOWACTIVATEDEVENTARGS, "WindowActivatedEventArgs")
        .and_then(|a| a.get_i32(IWINDOWACTIVATEDEVENTARGS_GET_STATE, "WindowActivationState"))
        .unwrap_or(0);
    if let Some(f) = ON_ACTIVATED.with(|c| c.get()) {
        f(state != 1);
    }
}

fn on_window_visibility(args: Ptr) {
    let args = std::mem::ManuallyDrop::new(ComPtr(args));
    let visible = args
        .cast(&IID_IVISIBILITYCHANGEDEVENTARGS, "VisibilityChangedEventArgs")
        .and_then(|a| {
            let get: extern "system" fn(Ptr, *mut u8) -> HRESULT =
                unsafe { std::mem::transmute(a.slot(IVISIBILITYCHANGEDEVENTARGS_GET_VISIBLE)) };
            let mut v = 0u8;
            check(get(a.0, &mut v), "VisibilityChangedEventArgs.Visible").map(|()| v != 0)
        })
        .unwrap_or_else(|_| window_visible());
    if let Some(f) = ON_VISIBILITY.with(|c| c.get()) {
        f(visible);
    }
}

/// Avisa quando a janela é ativada ou desativada (`activated(true)` ao voltar
/// para o app ou desbloquear o celular) e quando ela aparece ou some
/// (`visibility`). O Lumia continua dizendo "visível" com a tela bloqueada:
/// a ativação é o sinal de que a pessoa voltou.
pub fn on_window_events(activated: fn(bool), visibility: fn(bool)) -> Result<()> {
    ON_ACTIVATED.with(|c| c.set(Some(activated)));
    ON_VISIBILITY.with(|c| c.set(Some(visibility)));
    let window = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?
        .get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
    subscribe(&window, IWINDOW_ADD_ACTIVATED, IID_IWINDOWACTIVATEDEVENTHANDLER, on_window_activated, "Window.Activated")?;
    subscribe(&window, IWINDOW_ADD_VISIBILITYCHANGED, IID_IWINDOWVISIBILITYCHANGEDEVENTHANDLER, on_window_visibility, "Window.VisibilityChanged")
}

/// Confere se as margens ainda batem com a área visível e corrige se não.
/// A barra de navegação do Windows (botões na tela) pode aparecer ou sumir sem
/// mudar o tamanho da janela, e então o SizeChanged não vem: a margem de baixo
/// ficava velha e a barra cobria o campo de digitar (visto no Lumia ao trocar
/// de conta pelo aviso). Volta a margem de baixo nova quando corrigiu.
pub fn recheck_visible_area() -> Option<f64> {
    let wanted = LAYOUT_ROOT.with(|r| -> Option<Thickness> {
        let r = r.borrow();
        let root = r.as_ref()?;
        let b = use_visible_bounds().ok()?;
        let t = margins(b.window, b.visible, KEYBOARD_TOP.with(|k| k.get()));
        let fe = root.cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement").ok()?;
        let get: extern "system" fn(Ptr, *mut Thickness) -> HRESULT =
            unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_GET_MARGIN)) };
        let mut now = Thickness::default();
        (get(fe.0, &mut now) >= 0 && now != t).then_some(t)
    })?;
    apply_margins();
    Some(wanted.bottom)
}

fn on_keyboard_showing(args: Ptr) {
    // Avisamos o sistema que nós cuidamos de manter a caixa visível: assim ele
    // não empurra a tela inteira para cima (o que esconderia as mensagens).
    let args = std::mem::ManuallyDrop::new(ComPtr(args));
    if let Ok(a) = args.cast(&IID_IINPUTPANEVISIBILITYEVENTARGS, "InputPaneVisibilityEventArgs") {
        let _ = a.put_bool(IINPUTPANEVISIBILITYEVENTARGS_PUT_ENSUREDFOCUSEDELEMENTINVIEW, true, "EnsuredFocusedElementInView");
        let get: extern "system" fn(Ptr, *mut Rect) -> HRESULT =
            unsafe { std::mem::transmute(a.slot(IINPUTPANEVISIBILITYEVENTARGS_GET_OCCLUDEDRECT)) };
        let mut r = Rect::default();
        if get(a.0, &mut r) >= 0 && r.height > 0.0 {
            KEYBOARD_TOP.with(|k| k.set(Some(r.y)));
        }
    }
    apply_margins();
}

fn on_keyboard_hiding(_args: Ptr) {
    KEYBOARD_TOP.with(|k| k.set(None));
    apply_margins();
}

/// Mantém `root` dentro da área visível (fora da barra de status e dos botões
/// de navegação na tela) e acima do teclado, recalculando ao girar o celular e
/// quando o teclado abre ou fecha. Chamar depois de `show`, na thread da interface.
pub fn keep_in_visible_area(root: &ComPtr) -> Result<()> {
    let own = root.cast(&IID_IINSPECTABLE, "IInspectable")?;
    LAYOUT_ROOT.with(|r| *r.borrow_mut() = Some(own));
    apply_margins();

    let window = factory("Windows.UI.Xaml.Window", &IID_IWINDOWSTATICS)?
        .get_ptr(IWINDOWSTATICS_GET_CURRENT, "Window.Current")?;
    subscribe(&window, IWINDOW_ADD_SIZECHANGED, IID_IWINDOWSIZECHANGEDEVENTHANDLER, on_window_size_changed, "Window.SizeChanged")?;
    // Barra de navegação aparecendo ou sumindo. Se falhar, as margens ainda são
    // conferidas ao voltar para o app (`recheck_visible_area`).
    let bounds = factory("Windows.UI.ViewManagement.ApplicationView", &IID_IAPPLICATIONVIEWSTATICS2)
        .and_then(|s| s.get_ptr(IAPPLICATIONVIEWSTATICS2_GETFORCURRENTVIEW, "ApplicationView.GetForCurrentView"))
        .and_then(|v| v.cast(&IID_IAPPLICATIONVIEW2, "IApplicationView2"))
        .and_then(|v| {
            subscribe(&v, IAPPLICATIONVIEW2_ADD_VISIBLEBOUNDSCHANGED, IID_TYPEDEVENTHANDLER_APPLICATIONVIEW, on_visible_bounds_changed, "ApplicationView.VisibleBoundsChanged")
        });
    if let Err(e) = bounds {
        LAST_LAYOUT_ERROR.with(|l| *l.borrow_mut() = Some(e.to_string()));
    }

    let pane = factory("Windows.UI.ViewManagement.InputPane", &IID_IINPUTPANESTATICS)?
        .get_ptr(IINPUTPANESTATICS_GETFORCURRENTVIEW, "InputPane.GetForCurrentView")?;
    subscribe(&pane, IINPUTPANE_ADD_SHOWING, IID_TYPEDEVENTHANDLER_INPUTPANE, on_keyboard_showing, "InputPane.Showing")?;
    subscribe(&pane, IINPUTPANE_ADD_HIDING, IID_TYPEDEVENTHANDLER_INPUTPANE, on_keyboard_hiding, "InputPane.Hiding")
}

/// Chama `tick` na thread da interface a cada `interval`, enquanto o app roda.
/// É o jeito de trazer para a interface o que outras threads produzem (ex.:
/// mensagens da sessão XMPP) sem mexer nos controles fora da thread deles.
pub fn start_timer(interval: std::time::Duration, tick: fn(Ptr)) -> Result<()> {
    let timer = crate::winrt::activate("Windows.UI.Xaml.DispatcherTimer", &IID_IDISPATCHERTIMER)?;
    // TimeSpan = um i64 em unidades de 100 ns (inteiro: sem a armadilha dos doubles no ARM32).
    let ticks = i64::try_from(interval.as_nanos() / 100).unwrap_or(i64::MAX);
    let put: extern "system" fn(Ptr, i64) -> HRESULT =
        unsafe { std::mem::transmute(timer.slot(IDISPATCHERTIMER_PUT_INTERVAL)) };
    check(put(timer.0, ticks), "DispatcherTimer.Interval")?;
    subscribe(&timer, IDISPATCHERTIMER_ADD_TICK, IID_EVENTHANDLER_INSPECTABLE, tick, "DispatcherTimer.Tick")?;
    let start: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(timer.slot(IDISPATCHERTIMER_START)) };
    check(start(timer.0), "DispatcherTimer.Start")?;
    // O temporizador precisa viver o app inteiro.
    std::mem::forget(timer);
    Ok(())
}

static SUSPENDING: OnceLock<fn() -> bool> = OnceLock::new();

/// O deferral da suspensão é ágil: pode ser completado em outra thread.
struct SuspendingDeferral(ComPtr);
unsafe impl Send for SuspendingDeferral {}

/// Antes de o Windows suspender o app, `busy` diz se ainda há o que terminar.
/// Se há, o app pede tempo e olha de novo a cada 100 ms, por no máximo `limit`
/// (o Windows dá uns 5 s; passar disso fecharia o app).
pub fn on_suspending(busy: fn() -> bool, limit: std::time::Duration) -> Result<()> {
    const IID_IAPPLICATION: GUID = GUID::from_u128(0x74b861a1_7487_46a9_9a6e_c78b512726c5);
    const IAPPLICATION_ADD_SUSPENDING: usize = 13;
    const IID_ISUSPENDINGEVENTHANDLER: GUID = GUID::from_u128(0x23429465_e36a_40e2_b139_a4704602a6e1);
    static LIMIT: OnceLock<std::time::Duration> = OnceLock::new();
    fn suspending(args: Ptr) {
        const IID_ISUSPENDINGEVENTARGS: GUID = GUID::from_u128(0x96061c05_2dba_4d08_b0bd_2b30a131c6aa);
        let (Some(busy), Some(limit)) = (SUSPENDING.get().copied(), LIMIT.get().copied()) else { return };
        if args.is_null() || !busy() {
            return;
        }
        // `args` é emprestado: não pode ser liberado aqui.
        let args = std::mem::ManuallyDrop::new(ComPtr(args));
        let deferral = args
            .cast(&IID_ISUSPENDINGEVENTARGS, "ISuspendingEventArgs")
            .and_then(|a| a.get_ptr(6, "SuspendingOperation"))
            .and_then(|o| o.get_ptr(6, "SuspendingOperation.GetDeferral"));
        let Ok(deferral) = deferral else { return };
        let deferral = SuspendingDeferral(deferral);
        let wait = move || {
            let deferral = deferral;
            let start = std::time::Instant::now();
            while busy() && start.elapsed() < limit {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let complete: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(deferral.0.slot(6)) };
            let _ = complete(deferral.0 .0);
        };
        // Sem thread, o deferral é liberado e o Windows segue com a suspensão.
        let _ = std::thread::Builder::new().name("suspensao".into()).spawn(wait);
    }
    let _ = SUSPENDING.set(busy);
    let _ = LIMIT.set(limit);
    let instance = APP_INSTANCE.load(Ordering::SeqCst);
    if instance.is_null() {
        return Err(Error { hr: E_POINTER, what: "on_suspending: sem Application" });
    }
    let app = std::mem::ManuallyDrop::new(ComPtr(instance));
    let app = app.cast(&IID_IAPPLICATION, "IApplication")?;
    subscribe(&app, IAPPLICATION_ADD_SUSPENDING, IID_ISUSPENDINGEVENTHANDLER, suspending, "Application.Suspending")
}

/// Quanto o ScrollViewer já rolou e o máximo que pode rolar.
pub fn scroll_position(scroll_viewer: &ComPtr) -> Result<(f64, f64)> {
    const IID_ISCROLLVIEWER: GUID = GUID::from_u128(0x64e9be00_4dc1_493d_abe7_cbd3c577490d);
    const GET_VERTICALOFFSET: usize = 45;
    const GET_SCROLLABLEHEIGHT: usize = 47;
    let sv = scroll_viewer.cast(&IID_ISCROLLVIEWER, "IScrollViewer")?;
    let read = |slot: usize, what: &'static str| -> Result<f64> {
        let get: extern "system" fn(Ptr, *mut f64) -> HRESULT = unsafe { std::mem::transmute(sv.slot(slot)) };
        let mut value = 0.0;
        check(get(sv.0, &mut value), what)?;
        Ok(value)
    };
    Ok((read(GET_VERTICALOFFSET, "VerticalOffset")?, read(GET_SCROLLABLEHEIGHT, "ScrollableHeight")?))
}

/// Nome do primeiro item da lista que aparece (mesmo em parte) na área de
/// `scroll_viewer`, entre os que têm `x:Name` começando por `prefix`. A busca
/// é pela metade: uns 6 itens medidos em 60.
pub fn first_visible_item(list: &ComPtr, scroll_viewer: &ComPtr, prefix: &str) -> Result<Option<String>> {
    const IVECTOR_GETAT: usize = 6;
    const IVECTOR_GET_SIZE: usize = 7;
    const IUIELEMENT_TRANSFORMTOVISUAL: usize = 98;
    const IFRAMEWORKELEMENT_GET_ACTUALHEIGHT: usize = 14;
    const IID_IGENERALTRANSFORM: GUID = GUID::from_u128(0xa06798b7_a2ec_415f_ade2_eade9333f2c7);
    const IGENERALTRANSFORM_TRANSFORMPOINT: usize = 7;
    let vector = list_vector(list)?;
    let viewport = scroll_viewer.cast(&IID_IUIELEMENT, "IUIElement")?;
    let size: extern "system" fn(Ptr, *mut u32) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_GET_SIZE)) };
    let get_at: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(vector.slot(IVECTOR_GETAT)) };
    let item = |i: u32| -> Result<ComPtr> {
        let mut out = null_mut();
        check(get_at(vector.0, i, &mut out), "Items.GetAt")?;
        Ok(ComPtr(out))
    };
    // Parte de baixo do item, medida a partir do topo da área visível.
    // `None`: recolhido, o XAML não dá posição a ele.
    let measured = |i: u32| -> Result<Option<f64>> {
        let ui = item(i)?.cast(&IID_IUIELEMENT, "IUIElement")?;
        let transform: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(ui.slot(IUIELEMENT_TRANSFORMTOVISUAL)) };
        let mut out = null_mut();
        check(transform(ui.0, viewport.0, &mut out), "UIElement.TransformToVisual")?;
        let transform = ComPtr(out).cast(&IID_IGENERALTRANSFORM, "IGeneralTransform")?;
        // `Point` são 2 floats: no ARM32 vão soltos em s0 e s1 (a mesma
        // armadilha do `Thickness`, em `put_margin`).
        let point: extern "system" fn(Ptr, f32, f32, *mut [f32; 2]) -> HRESULT =
            unsafe { std::mem::transmute(transform.slot(IGENERALTRANSFORM_TRANSFORMPOINT)) };
        let mut at = [0f32; 2];
        check(point(transform.0, 0.0, 0.0, &mut at), "GeneralTransform.TransformPoint")?;
        let fe = ui.cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement")?;
        let height: extern "system" fn(Ptr, *mut f64) -> HRESULT =
            unsafe { std::mem::transmute(fe.slot(IFRAMEWORKELEMENT_GET_ACTUALHEIGHT)) };
        let mut h = 0.0;
        check(height(fe.0, &mut h), "FrameworkElement.ActualHeight")?;
        Ok((h > 0.0).then(|| f64::from(at[1]) + h))
    };
    // Um recolhido vale pela posição do item de cima.
    let bottom = |i: u32| -> Result<f64> {
        for j in (0..=i).rev() {
            if let Some(y) = measured(j)? {
                return Ok(y);
            }
        }
        Ok(-1.0)
    };
    let mut total = 0u32;
    check(size(vector.0, &mut total), "Items.Size")?;
    let (mut low, mut high) = (0, total);
    while low < high {
        let middle = (low + high) / 2;
        if bottom(middle)? > 0.0 {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    // O primeiro pode ser o separador do dia, sem nome: vale o item seguinte.
    for i in low..total {
        let name = item(i)?
            .cast(&IID_IFRAMEWORKELEMENT, "IFrameworkElement")?
            .get_string(IFRAMEWORKELEMENT_GET_NAME, "FrameworkElement.Name")?;
        if name.starts_with(prefix) {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Rola um ScrollViewer até o fim (ex.: última mensagem).
pub fn scroll_to_end(scroll_viewer: &ComPtr) -> Result<()> {
    // Atualiza o layout antes, para o fim já incluir o texto recém-colocado.
    let ui = scroll_viewer.cast(&IID_IUIELEMENT, "IUIElement")?;
    let update: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(ui.slot(IUIELEMENT_UPDATELAYOUT)) };
    check(update(ui.0), "UIElement.UpdateLayout")?;

    // ChangeView quer o deslocamento "embrulhado" num IReference<double>.
    let statics = factory("Windows.Foundation.PropertyValue", &IID_IPROPERTYVALUESTATICS)?;
    let create: extern "system" fn(Ptr, f64, *mut Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IPROPERTYVALUESTATICS_CREATEDOUBLE)) };
    let mut boxed = null_mut();
    check(create(statics.0, 1.0e9, &mut boxed), "PropertyValue.CreateDouble")?;
    let offset = ComPtr(boxed).cast(&IID_IREFERENCE_DOUBLE, "IReference<double>")?;

    let sv = scroll_viewer.cast(&IID_ISCROLLVIEWER2, "IScrollViewer2")?;
    let change: extern "system" fn(Ptr, Ptr, Ptr, Ptr, *mut u8) -> HRESULT =
        unsafe { std::mem::transmute(sv.slot(ISCROLLVIEWER2_CHANGEVIEW)) };
    let mut ok = 0u8;
    check(change(sv.0, null_mut(), offset.0, null_mut(), &mut ok), "ScrollViewer.ChangeView")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_answers_overrides_and_delegates_rest() {
        let this = &APP_OUTER as *const _ as Ptr;
        let mut out = null_mut();
        unsafe {
            assert_eq!(outer_qi(this, &IID_IAPPLICATIONOVERRIDES, &mut out), S_OK);
            assert_eq!(out, this);
            // Sem objeto interno ainda: outras interfaces não existem.
            assert_eq!(outer_qi(this, &IID_IUIELEMENT, &mut out), E_NOINTERFACE);
        }
    }

    #[test]
    fn handler_answers_its_iid_and_calls_callback() {
        use std::sync::atomic::AtomicBool;
        static CALLED: AtomicBool = AtomicBool::new(false);
        let this = new_handler(IID_TYPEDEVENTHANDLER_INPUTPANE, |_| CALLED.store(true, Ordering::SeqCst));
        unsafe {
            let mut out = null_mut();
            assert_eq!(handler_qi(this, &IID_TYPEDEVENTHANDLER_INPUTPANE, &mut out), S_OK);
            assert_eq!(handler_qi(this, &IID_IROUTEDEVENTHANDLER, &mut out), E_NOINTERFACE);
            assert_eq!(handler_invoke(this, null_mut(), null_mut()), S_OK);
        }
        assert!(CALLED.load(Ordering::SeqCst));
    }

    /// Medidas reais do Lumia 640 XL em pé.
    #[test]
    fn margins_from_lumia_640_xl() {
        let window = Rect { x: 0.0, y: 0.0, width: 411.0, height: 731.0 };
        let visible = Rect { x: 0.0, y: 24.0, width: 411.0, height: 659.0 };
        assert_eq!(
            margins(window, visible, None),
            Thickness { left: 0.0, top: 24.0, right: 0.0, bottom: 48.0 }
        );
        // Teclado aberto com o topo em 400: a parte de baixo começa ali.
        assert_eq!(margins(window, visible, Some(400.0)).bottom, 331.0);
        // Teclado "abaixo" da área visível não piora nada.
        assert_eq!(margins(window, visible, Some(700.0)).bottom, 48.0);
        // XAML já respeitando a área visível: nenhuma margem.
        assert_eq!(margins(visible, visible, None), Thickness::default());
    }
}
