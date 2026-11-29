// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Rede em segundo plano pelo "socket broker" do Windows 10.
//!
//! - [`StreamSocket`]: o socket TCP do WinRT (o único que o broker aceita);
//! - [`register_socket_task`]: tarefa de fundo com `SocketActivityTrigger`,
//!   sem EntryPoint, ou seja, rodando dentro do próprio app (modelo de
//!   processo único, Windows 10 1607+);
//! - [`StreamSocket::transfer_ownership`]: entrega o socket ao sistema; quando
//!   chegar algo, o Windows chama `OnBackgroundActivated`
//!   (`xaml::on_background_activated`), e [`Activation`] devolve o socket.
//!
//! As operações assíncronas do WinRT são esperadas com [`wait`], consultando o
//! estado (os sockets completam numa thread do sistema; não precisa da janela).

use std::ptr::null_mut;
use std::time::{Duration, Instant};

use crate::winrt::{activate, check, factory, ComPtr, Error, HString, Ptr, Result, GUID, HRESULT, HSTRING, IID_IASYNCINFO};

const IASYNCINFO_GET_STATUS: usize = 7;
const IASYNCINFO_GET_ERRORCODE: usize = 8;
const IASYNCINFO_CANCEL: usize = 9;
/// IAsyncAction / IAsyncOperation<T>: GetResults vem depois de put/get_Completed.
const IASYNC_GETRESULTS: usize = 8;
/// Prazo esgotado em [`wait`] (HRESULT_FROM_WIN32(ERROR_TIMEOUT)).
pub const E_TIMEOUT: HRESULT = 0x8000_05B4_u32 as i32;

const IID_ISTREAMSOCKET: GUID = GUID::from_u128(0x69a22cf3_fc7b_4857_af38_f6e7de6a5b49);
const ISTREAMSOCKET_GET_INPUTSTREAM: usize = 8;
const ISTREAMSOCKET_GET_OUTPUTSTREAM: usize = 9;
const ISTREAMSOCKET_CONNECTASYNC: usize = 11;
const ISTREAMSOCKET_GET_CONTROL: usize = 6;
const ISTREAMSOCKET_UPGRADETOSSLASYNC: usize = 14;
const SOCKET_PROTECTION_TLS12: i32 = 8;
const IID_ISTREAMSOCKETCONTROL2: GUID = GUID::from_u128(0xc2d09a56_060f_44c1_b8e2_1fbf60bd62c5);
const ISTREAMSOCKETCONTROL2_GET_IGNORABLESERVERCERTIFICATEERRORS: usize = 6;
/// IVector<ChainValidationResult>.Append.
const IVECTOR_APPEND: usize = 13;
/// ChainValidationResult aceitos com a CA de teste: Untrusted, IncompleteChain,
/// RevocationInformationMissing, RevocationFailure (a CA não tem lista de revogação).
const CHAIN_ERRORS_FOR_TEST_CA: [i32; 4] = [1, 4, 11, 12];
const IID_ISTREAMSOCKET3: GUID = GUID::from_u128(0x3f430b00_9d28_4854_bac3_2301941ec223);
const ISTREAMSOCKET3_ENABLETRANSFEROWNERSHIP: usize = 7;
const ISTREAMSOCKET3_CANCELIOASYNC: usize = 6;
const ISTREAMSOCKET3_TRANSFEROWNERSHIP: usize = 9;
const ISTREAMSOCKET3_TRANSFEROWNERSHIPWITHCONTEXTANDKEEPALIVETIME: usize = 11;
const IID_ISOCKETACTIVITYCONTEXTFACTORY: GUID = GUID::from_u128(0xb99fc3c3_088c_4388_83ae_2525138e049a);
const IID_IBUFFERFACTORY: GUID = GUID::from_u128(0x71af914d_c10f_484b_bc50_14bc623b3a27);
const IID_IHOSTNAMEFACTORY: GUID = GUID::from_u128(0x458c23ed_712f_4576_adf1_c20b2c643558);

const IID_IDATAREADERFACTORY: GUID = GUID::from_u128(0xd7527847_57da_4e15_914c_06806699a098);
const IID_IDATAREADER: GUID = GUID::from_u128(0xe2b50029_b4c1_4314_a4b8_fb813a2f275e);
const IDATAREADER_PUT_INPUTSTREAMOPTIONS: usize = 12;
const IDATAREADER_READBYTES: usize = 14;
const IDATAREADER_READSTRING: usize = 26;
const IDATAREADER_LOADASYNC: usize = 29;
const IDATAREADER_DETACHSTREAM: usize = 31;
const INPUT_STREAM_OPTIONS_PARTIAL: i32 = 1;
const IID_IDATAWRITERFACTORY: GUID = GUID::from_u128(0x338c67c2_8b84_4c2b_9c50_7b8767847a1f);
const IID_IDATAWRITER: GUID = GUID::from_u128(0x64b89265_d341_4922_b38a_dd4af8808c4e);
const IDATAWRITER_WRITEBYTES: usize = 12;
const IDATAWRITER_WRITESTRING: usize = 27;
const IDATAWRITER_STOREASYNC: usize = 29;
const IDATAWRITER_DETACHSTREAM: usize = 32;

const IID_IBACKGROUNDTASKBUILDER: GUID = GUID::from_u128(0x0351550e_3e64_4572_a93a_84075a37c917);
const IBACKGROUNDTASKBUILDER_SETTRIGGER: usize = 8;
const IBACKGROUNDTASKBUILDER_PUT_NAME: usize = 10;
const IBACKGROUNDTASKBUILDER_REGISTER: usize = 12;
const IID_IBACKGROUNDTRIGGER: GUID = GUID::from_u128(0x84b3a058_6027_4b87_9790_bdf3f757dbd7);
const IBACKGROUNDTASKREGISTRATION_GET_TASKID: usize = 6;
const IID_IBACKGROUNDTASKREGISTRATIONSTATICS: GUID = GUID::from_u128(0x4c542f69_b000_42ba_a093_6a563c65e3f8);
const IBACKGROUNDTASKREGISTRATIONSTATICS_GET_ALLTASKS: usize = 6;
/// IMapView<Guid, IBackgroundTaskRegistration>: Lookup e HasKey.
const IMAPVIEW_LOOKUP: usize = 6;
const IMAPVIEW_HASKEY: usize = 8;
const IBACKGROUNDTASKREGISTRATION_UNREGISTER: usize = 12;
const IBACKGROUNDEXECUTIONMANAGERSTATICS_REMOVEACCESS: usize = 8;
const IID_IBACKGROUNDEXECUTIONMANAGERSTATICS: GUID = GUID::from_u128(0xe826ea58_66a9_4d41_83d4_b4c18c87b846);
const IBACKGROUNDEXECUTIONMANAGERSTATICS_REQUESTACCESSASYNC: usize = 6;

const IID_ITIMETRIGGERFACTORY: GUID = GUID::from_u128(0x38c682fe_9b54_45e6_b2f3_269b87a6f734);
const IID_ISYSTEMTRIGGERFACTORY: GUID = GUID::from_u128(0xe80423d4_8791_4579_8126_87ec8aaa407a);
const SYSTEM_TRIGGER_INTERNET_AVAILABLE: i32 = 6;
const SYSTEM_TRIGGER_SERVICING_COMPLETE: i32 = 8;
const IBACKGROUNDTASKINSTANCE_GET_TASK: usize = 7;
const IBACKGROUNDTASKREGISTRATION_GET_NAME: usize = 7;
const IID_ISOCKETACTIVITYINFORMATIONSTATICS: GUID = GUID::from_u128(0x8570b47a_7e7d_4736_8041_1327a6543c56);
const ISOCKETACTIVITYINFORMATIONSTATICS_GET_ALLSOCKETS: usize = 6;
const IID_IBACKGROUNDACTIVATEDEVENTARGS: GUID = GUID::from_u128(0xab14bee0_e760_440e_a91c_44796de3a92d);
const IBACKGROUNDACTIVATEDEVENTARGS_GET_TASKINSTANCE: usize = 6;
const IBACKGROUNDTASKINSTANCE_GET_TRIGGERDETAILS: usize = 10;
const IBACKGROUNDTASKINSTANCE_GETDEFERRAL: usize = 14;
const IBACKGROUNDTASKDEFERRAL_COMPLETE: usize = 6;
const IID_ISOCKETACTIVITYTRIGGERDETAILS: GUID = GUID::from_u128(0x45f406a7_fc9f_4f81_acad_355fef51e67b);
const ISOCKETACTIVITYTRIGGERDETAILS_GET_REASON: usize = 6;
const ISOCKETACTIVITYTRIGGERDETAILS_GET_SOCKETINFORMATION: usize = 7;
const ISOCKETACTIVITYINFORMATION_GET_ID: usize = 7;
const ISOCKETACTIVITYINFORMATION_GET_STREAMSOCKET: usize = 11;

/// Espera uma operação assíncrona do WinRT terminar (com prazo).
/// No prazo esgotado, cancela a operação (num socket isso o fecha: para
/// leituras use [`StreamSocket`], que cancela com `CancelIOAsync`).
pub fn wait(op: &ComPtr, timeout: Duration, what: &'static str) -> Result<()> {
    wait_with(op, timeout, what, true)
}

fn wait_with(op: &ComPtr, timeout: Duration, what: &'static str, cancel_on_timeout: bool) -> Result<()> {
    let info = op.cast(&IID_IASYNCINFO, "IAsyncInfo")?;
    let start = Instant::now();
    loop {
        match info.get_i32(IASYNCINFO_GET_STATUS, "IAsyncInfo.Status")? {
            0 if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            0 => {
                if cancel_on_timeout {
                    let cancel: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(info.slot(IASYNCINFO_CANCEL)) };
                    cancel(info.0);
                }
                return Err(Error { hr: E_TIMEOUT, what });
            }
            1 => return Ok(()),
            2 => return Err(Error { hr: E_TIMEOUT, what }),
            _ => {
                let hr = info.get_i32(IASYNCINFO_GET_ERRORCODE, "IAsyncInfo.ErrorCode")?;
                return Err(Error { hr, what });
            }
        }
    }
}

/// Resultado u32/i32 de um IAsyncOperation já completo.
fn results_u32(op: &ComPtr, what: &'static str) -> Result<u32> {
    let get: extern "system" fn(Ptr, *mut u32) -> HRESULT = unsafe { std::mem::transmute(op.slot(IASYNC_GETRESULTS)) };
    let mut v = 0u32;
    check(get(op.0, &mut v), what)?;
    Ok(v)
}

/// Pede ao Windows para o app rodar tarefas de fundo. Devolve o
/// BackgroundAccessStatus (no Windows 10 Mobile 1703: 4 = sempre permitido,
/// 5 = permitido conforme a economia de bateria, 6/7 = negado).
pub fn request_access() -> Result<i32> {
    let statics = factory("Windows.ApplicationModel.Background.BackgroundExecutionManager", &IID_IBACKGROUNDEXECUTIONMANAGERSTATICS)?;
    let op = statics.get_ptr(IBACKGROUNDEXECUTIONMANAGERSTATICS_REQUESTACCESSASYNC, "RequestAccessAsync")?;
    wait(&op, Duration::from_secs(30), "RequestAccessAsync")?;
    Ok(results_u32(&op, "RequestAccessAsync.GetResults")? as i32)
}

/// Registra a tarefa de fundo do broker (SocketActivityTrigger, dentro do app).
pub fn register_socket_task(name: &str) -> Result<GUID> {
    let trigger = activate("Windows.ApplicationModel.Background.SocketActivityTrigger", &IID_IBACKGROUNDTRIGGER)?;
    register_with_trigger(name, &trigger)
}

fn host_name(host: &str) -> Result<ComPtr> {
    let host_factory = factory("Windows.Networking.HostName", &IID_IHOSTNAMEFACTORY)?;
    let create: extern "system" fn(Ptr, HSTRING, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(host_factory.slot(6)) };
    let host = HString::new(host)?;
    let mut hostname = null_mut();
    check(create(host_factory.0, host.0, &mut hostname), "HostName")?;
    Ok(ComPtr(hostname))
}

/// Gatilhos extras para dar nova chance a uma conexão que caiu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// A internet voltou (SystemTrigger InternetAvailable).
    InternetAvailable,
    /// A cada 15 minutos, o mínimo do Windows (TimeTrigger).
    Every15Minutes,
    /// O app foi atualizado (SystemTrigger ServicingComplete).
    AppUpdated,
}

/// Registra uma tarefa de fundo (dentro do app) com um gatilho de [`Retry`].
pub fn register_retry_task(name: &str, kind: Retry) -> Result<GUID> {
    let trigger = match kind {
        Retry::Every15Minutes => {
            let f = factory("Windows.ApplicationModel.Background.TimeTrigger", &IID_ITIMETRIGGERFACTORY)?;
            let create: extern "system" fn(Ptr, u32, u8, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(f.slot(6)) };
            let mut t = null_mut();
            check(create(f.0, 15, 0, &mut t), "TimeTrigger")?;
            ComPtr(t)
        }
        Retry::InternetAvailable | Retry::AppUpdated => {
            let f = factory("Windows.ApplicationModel.Background.SystemTrigger", &IID_ISYSTEMTRIGGERFACTORY)?;
            let create: extern "system" fn(Ptr, i32, u8, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(f.slot(6)) };
            let kind = if kind == Retry::InternetAvailable { SYSTEM_TRIGGER_INTERNET_AVAILABLE } else { SYSTEM_TRIGGER_SERVICING_COMPLETE };
            let mut t = null_mut();
            check(create(f.0, kind, 0, &mut t), "SystemTrigger")?;
            ComPtr(t)
        }
    };
    let trigger = trigger.cast(&IID_IBACKGROUNDTRIGGER, "IBackgroundTrigger")?;
    register_with_trigger(name, &trigger)
}

fn register_with_trigger(name: &str, trigger: &ComPtr) -> Result<GUID> {
    let builder = activate("Windows.ApplicationModel.Background.BackgroundTaskBuilder", &IID_IBACKGROUNDTASKBUILDER)?;
    builder.put_string(IBACKGROUNDTASKBUILDER_PUT_NAME, name, "BackgroundTaskBuilder.Name")?;
    let set: extern "system" fn(Ptr, Ptr) -> HRESULT = unsafe { std::mem::transmute(builder.slot(IBACKGROUNDTASKBUILDER_SETTRIGGER)) };
    check(set(builder.0, trigger.0), "BackgroundTaskBuilder.SetTrigger")?;
    let registration = builder.get_ptr(IBACKGROUNDTASKBUILDER_REGISTER, "BackgroundTaskBuilder.Register")?;
    let get: extern "system" fn(Ptr, *mut GUID) -> HRESULT =
        unsafe { std::mem::transmute(registration.slot(IBACKGROUNDTASKREGISTRATION_GET_TASKID)) };
    let mut id = GUID::from_u128(0);
    check(get(registration.0, &mut id), "BackgroundTaskRegistration.TaskId")?;
    Ok(id)
}

/// Recomeça o acesso a tarefas de fundo: apaga o registro `old` (se houver),
/// chama RemoveAccess e RequestAccessAsync e registra a tarefa de novo.
///
/// É o que a Microsoft pede depois de cada atualização do app: os registros
/// da versão anterior continuam listados, mas não valem mais (visto no Lumia:
/// TransferOwnership falhava com 0x80070490 mesmo com a tarefa em AllTasks).
/// Devolve (BackgroundAccessStatus, id novo).
pub fn reset_socket_task(name: &str, old: Option<GUID>) -> Result<(i32, GUID)> {
    if let Some(old) = old {
        let _ = unregister_task(old, true);
    }
    let statics = factory("Windows.ApplicationModel.Background.BackgroundExecutionManager", &IID_IBACKGROUNDEXECUTIONMANAGERSTATICS)?;
    let remove: extern "system" fn(Ptr) -> HRESULT =
        unsafe { std::mem::transmute(statics.slot(IBACKGROUNDEXECUTIONMANAGERSTATICS_REMOVEACCESS)) };
    check(remove(statics.0), "BackgroundExecutionManager.RemoveAccess")?;
    let access = request_access()?;
    Ok((access, register_socket_task(name)?))
}

/// Cancela o registro de uma tarefa (se existir). `cancel_running`: também
/// interrompe uma execução em andamento (não use para a tarefa que está
/// rodando agora, senão ela própria é cancelada).
pub fn unregister_task(id: GUID, cancel_running: bool) -> Result<()> {
    let statics = factory("Windows.ApplicationModel.Background.BackgroundTaskRegistration", &IID_IBACKGROUNDTASKREGISTRATIONSTATICS)?;
    let all = statics.get_ptr(IBACKGROUNDTASKREGISTRATIONSTATICS_GET_ALLTASKS, "BackgroundTaskRegistration.AllTasks")?;
    let lookup: extern "system" fn(Ptr, GUID, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(all.slot(IMAPVIEW_LOOKUP)) };
    let mut registration = null_mut();
    check(lookup(all.0, id, &mut registration), "AllTasks.Lookup")?;
    let registration = ComPtr(registration);
    registration.put_bool(IBACKGROUNDTASKREGISTRATION_UNREGISTER, cancel_running, "BackgroundTaskRegistration.Unregister")
}

/// O socket `socket_id` está com o broker (entregue e ainda aberto)?
pub fn broker_has_socket(socket_id: &str) -> Result<bool> {
    let statics = factory("Windows.Networking.Sockets.SocketActivityInformation", &IID_ISOCKETACTIVITYINFORMATIONSTATICS)?;
    let all = statics.get_ptr(ISOCKETACTIVITYINFORMATIONSTATICS_GET_ALLSOCKETS, "SocketActivityInformation.AllSockets")?;
    let has_key: extern "system" fn(Ptr, HSTRING, *mut u8) -> HRESULT = unsafe { std::mem::transmute(all.slot(IMAPVIEW_HASKEY)) };
    let key = HString::new(socket_id)?;
    let mut found = 0u8;
    check(has_key(all.0, key.0, &mut found), "AllSockets.HasKey")?;
    Ok(found != 0)
}

/// A tarefa `id` ainda está registrada? Instalar uma versão nova do app por
/// cima apaga os registros (visto no Lumia: TransferOwnership com um id
/// guardado de antes falhou com 0x80070490, "não encontrado").
pub fn is_task_registered(id: GUID) -> Result<bool> {
    let statics = factory("Windows.ApplicationModel.Background.BackgroundTaskRegistration", &IID_IBACKGROUNDTASKREGISTRATIONSTATICS)?;
    let all = statics.get_ptr(IBACKGROUNDTASKREGISTRATIONSTATICS_GET_ALLTASKS, "BackgroundTaskRegistration.AllTasks")?;
    let has_key: extern "system" fn(Ptr, GUID, *mut u8) -> HRESULT = unsafe { std::mem::transmute(all.slot(IMAPVIEW_HASKEY)) };
    let mut found = 0u8;
    check(has_key(all.0, id, &mut found), "AllTasks.HasKey")?;
    Ok(found != 0)
}

/// Windows.Networking.Sockets.StreamSocket.
pub struct StreamSocket(ComPtr);

impl StreamSocket {
    pub fn new() -> Result<Self> {
        Ok(Self(activate("Windows.Networking.Sockets.StreamSocket", &IID_ISTREAMSOCKET)?))
    }

    /// Permite entregar este socket ao broker para a tarefa `task_id`.
    /// Precisa ser chamado antes de conectar.
    pub fn enable_transfer_ownership(&self, task_id: GUID) -> Result<()> {
        let s3 = self.0.cast(&IID_ISTREAMSOCKET3, "IStreamSocket3")?;
        let f: extern "system" fn(Ptr, GUID) -> HRESULT = unsafe { std::mem::transmute(s3.slot(ISTREAMSOCKET3_ENABLETRANSFEROWNERSHIP)) };
        check(f(s3.0, task_id), "StreamSocket.EnableTransferOwnership")
    }

    pub fn connect(&self, host: &str, port: u16, timeout: Duration) -> Result<()> {
        let hostname = host_name(host)?;
        let port = HString::new(&port.to_string())?;
        let connect: extern "system" fn(Ptr, Ptr, HSTRING, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(ISTREAMSOCKET_CONNECTASYNC)) };
        let mut op = null_mut();
        check(connect(self.0 .0, hostname.0, port.0, &mut op), "StreamSocket.ConnectAsync")?;
        let op = ComPtr(op);
        wait(&op, timeout, "StreamSocket.ConnectAsync")?;
        let results: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(op.slot(IASYNC_GETRESULTS)) };
        check(results(op.0), "StreamSocket.ConnectAsync")
    }

    /// Envia um texto (UTF-8).
    pub fn write_text(&self, text: &str, timeout: Duration) -> Result<()> {
        let output = self.0.get_ptr(ISTREAMSOCKET_GET_OUTPUTSTREAM, "StreamSocket.OutputStream")?;
        let writer_factory = factory("Windows.Storage.Streams.DataWriter", &IID_IDATAWRITERFACTORY)?;
        let create: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(writer_factory.slot(6)) };
        let mut writer = null_mut();
        check(create(writer_factory.0, output.0, &mut writer), "DataWriter")?;
        let writer = ComPtr(writer).cast(&IID_IDATAWRITER, "IDataWriter")?;
        let write: extern "system" fn(Ptr, HSTRING, *mut u32) -> HRESULT = unsafe { std::mem::transmute(writer.slot(IDATAWRITER_WRITESTRING)) };
        let text = HString::new(text)?;
        let mut written = 0u32;
        check(write(writer.0, text.0, &mut written), "DataWriter.WriteString")?;
        let store = writer.get_ptr(IDATAWRITER_STOREASYNC, "DataWriter.StoreAsync")?;
        let result = wait(&store, timeout, "DataWriter.StoreAsync");
        // Solta o stream do writer: senão ele fecha o socket ao ser liberado.
        let _ = writer.get_ptr(IDATAWRITER_DETACHSTREAM, "DataWriter.DetachStream");
        result
    }

    /// Lê o que já chegou (ou espera até `timeout` por algum dado). Texto
    /// vazio: o outro lado fechou.
    pub fn read_available(&self, timeout: Duration) -> Result<String> {
        let input = self.0.get_ptr(ISTREAMSOCKET_GET_INPUTSTREAM, "StreamSocket.InputStream")?;
        let reader_factory = factory("Windows.Storage.Streams.DataReader", &IID_IDATAREADERFACTORY)?;
        let create: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(reader_factory.slot(6)) };
        let mut reader = null_mut();
        check(create(reader_factory.0, input.0, &mut reader), "DataReader")?;
        let reader = ComPtr(reader).cast(&IID_IDATAREADER, "IDataReader")?;
        reader.put_i32(IDATAREADER_PUT_INPUTSTREAMOPTIONS, INPUT_STREAM_OPTIONS_PARTIAL, "DataReader.InputStreamOptions")?;
        let load: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(reader.slot(IDATAREADER_LOADASYNC)) };
        let mut op = null_mut();
        check(load(reader.0, 4096, &mut op), "DataReader.LoadAsync")?;
        let op = ComPtr(op);
        let result = self.wait_read(&op, timeout)
            .and_then(|()| results_u32(&op, "DataReader.LoadAsync"))
            .and_then(|n| {
                if n == 0 {
                    return Ok(String::new());
                }
                reader.get_string_with_u32(IDATAREADER_READSTRING, n, "DataReader.ReadString")
            });
        let _ = reader.get_ptr(IDATAREADER_DETACHSTREAM, "DataReader.DetachStream");
        result
    }

    /// Liga o TLS do próprio Windows no socket já conectado (como no STARTTLS).
    /// `ignore_untrusted`: aceita certificado de CA desconhecida (só testes).
    pub fn upgrade_to_tls(&self, host: &str, ignore_untrusted: bool, timeout: Duration) -> Result<()> {
        if ignore_untrusted {
            let control = self.0.get_ptr(ISTREAMSOCKET_GET_CONTROL, "StreamSocket.Control")?;
            let control2 = control.cast(&IID_ISTREAMSOCKETCONTROL2, "IStreamSocketControl2")?;
            let errors = control2.get_ptr(ISTREAMSOCKETCONTROL2_GET_IGNORABLESERVERCERTIFICATEERRORS, "IgnorableServerCertificateErrors")?;
            let append: extern "system" fn(Ptr, i32) -> HRESULT = unsafe { std::mem::transmute(errors.slot(IVECTOR_APPEND)) };
            for e in CHAIN_ERRORS_FOR_TEST_CA {
                check(append(errors.0, e), "IgnorableServerCertificateErrors.Append")?;
            }
        }
        let hostname = host_name(host)?;
        let upgrade: extern "system" fn(Ptr, i32, Ptr, *mut Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.0.slot(ISTREAMSOCKET_UPGRADETOSSLASYNC)) };
        let mut op = null_mut();
        check(upgrade(self.0 .0, SOCKET_PROTECTION_TLS12, hostname.0, &mut op), "StreamSocket.UpgradeToSslAsync")?;
        let op = ComPtr(op);
        wait(&op, timeout, "StreamSocket.UpgradeToSslAsync")?;
        let results: extern "system" fn(Ptr) -> HRESULT = unsafe { std::mem::transmute(op.slot(IASYNC_GETRESULTS)) };
        check(results(op.0), "StreamSocket.UpgradeToSslAsync")
    }

    /// Envia bytes crus (ex.: registros TLS do rustls).
    pub fn write_bytes(&self, bytes: &[u8], timeout: Duration) -> Result<()> {
        let writer = self.writer()?;
        let write: extern "system" fn(Ptr, u32, *const u8) -> HRESULT = unsafe { std::mem::transmute(writer.slot(IDATAWRITER_WRITEBYTES)) };
        check(write(writer.0, bytes.len() as u32, bytes.as_ptr()), "DataWriter.WriteBytes")?;
        let store = writer.get_ptr(IDATAWRITER_STOREASYNC, "DataWriter.StoreAsync")?;
        let result = wait(&store, timeout, "DataWriter.StoreAsync");
        let _ = writer.get_ptr(IDATAWRITER_DETACHSTREAM, "DataWriter.DetachStream");
        result
    }

    /// Lê os bytes que já chegaram (ou espera até `timeout`). Vazio: o outro lado fechou.
    pub fn read_bytes(&self, timeout: Duration) -> Result<Vec<u8>> {
        let reader = self.reader()?;
        let load: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(reader.slot(IDATAREADER_LOADASYNC)) };
        let mut op = null_mut();
        check(load(reader.0, 16384, &mut op), "DataReader.LoadAsync")?;
        let op = ComPtr(op);
        let result = self.wait_read(&op, timeout)
            .and_then(|()| results_u32(&op, "DataReader.LoadAsync"))
            .and_then(|n| {
                let mut buf = vec![0u8; n as usize];
                if n > 0 {
                    let read: extern "system" fn(Ptr, u32, *mut u8) -> HRESULT =
                        unsafe { std::mem::transmute(reader.slot(IDATAREADER_READBYTES)) };
                    check(read(reader.0, n, buf.as_mut_ptr()), "DataReader.ReadBytes")?;
                }
                Ok(buf)
            });
        let _ = reader.get_ptr(IDATAREADER_DETACHSTREAM, "DataReader.DetachStream");
        result
    }

    fn writer(&self) -> Result<ComPtr> {
        let output = self.0.get_ptr(ISTREAMSOCKET_GET_OUTPUTSTREAM, "StreamSocket.OutputStream")?;
        let writer_factory = factory("Windows.Storage.Streams.DataWriter", &IID_IDATAWRITERFACTORY)?;
        let create: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(writer_factory.slot(6)) };
        let mut writer = null_mut();
        check(create(writer_factory.0, output.0, &mut writer), "DataWriter")?;
        ComPtr(writer).cast(&IID_IDATAWRITER, "IDataWriter")
    }

    fn reader(&self) -> Result<ComPtr> {
        let input = self.0.get_ptr(ISTREAMSOCKET_GET_INPUTSTREAM, "StreamSocket.InputStream")?;
        let reader_factory = factory("Windows.Storage.Streams.DataReader", &IID_IDATAREADERFACTORY)?;
        let create: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(reader_factory.slot(6)) };
        let mut reader = null_mut();
        check(create(reader_factory.0, input.0, &mut reader), "DataReader")?;
        let reader = ComPtr(reader).cast(&IID_IDATAREADER, "IDataReader")?;
        reader.put_i32(IDATAREADER_PUT_INPUTSTREAMOPTIONS, INPUT_STREAM_OPTIONS_PARTIAL, "DataReader.InputStreamOptions")?;
        Ok(reader)
    }

    /// Espera uma leitura. Sem dado no prazo, desiste com `CancelIOAsync`:
    /// cancelar a própria leitura (IAsyncInfo.Cancel) fecha o socket, e o
    /// keepalive seguinte o achava fechado (0x80000013, nova entrada a cada minuto).
    fn wait_read(&self, op: &ComPtr, timeout: Duration) -> Result<()> {
        let result = wait_with(op, timeout, "DataReader.LoadAsync", false);
        if matches!(&result, Err(e) if e.hr == E_TIMEOUT) {
            let s3 = self.0.cast(&IID_ISTREAMSOCKET3, "IStreamSocket3")?;
            let cancel_io = s3.get_ptr(ISTREAMSOCKET3_CANCELIOASYNC, "StreamSocket.CancelIOAsync")?;
            wait_with(&cancel_io, Duration::from_secs(3), "StreamSocket.CancelIOAsync", false)?;
            // A leitura termina (cancelada) logo depois; espera antes de soltar o reader.
            let _ = wait_with(op, Duration::from_secs(1), "DataReader.LoadAsync", false);
        }
        result
    }

    /// Entrega o socket ao broker. Daqui em diante, dado novo acorda a tarefa.
    pub fn transfer_ownership(&self, socket_id: &str) -> Result<()> {
        let s3 = self.0.cast(&IID_ISTREAMSOCKET3, "IStreamSocket3")?;
        s3.put_string(ISTREAMSOCKET3_TRANSFEROWNERSHIP, socket_id, "StreamSocket.TransferOwnership")
    }

    /// Como [`transfer_ownership`](Self::transfer_ownership), escolhendo de
    /// quanto em quanto tempo o Windows acorda o app para manter a conexão
    /// (`KeepAliveTimerExpired`; o padrão é cerca de 1 minuto).
    pub fn transfer_ownership_with_keepalive(&self, socket_id: &str, keepalive: Duration) -> Result<()> {
        let buffers = factory("Windows.Storage.Streams.Buffer", &IID_IBUFFERFACTORY)?;
        let create_buffer: extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(buffers.slot(6)) };
        let mut buffer = null_mut();
        check(create_buffer(buffers.0, 1, &mut buffer), "Buffer")?;
        let buffer = ComPtr(buffer);
        let contexts = factory("Windows.Networking.Sockets.SocketActivityContext", &IID_ISOCKETACTIVITYCONTEXTFACTORY)?;
        let create_context: extern "system" fn(Ptr, Ptr, *mut Ptr) -> HRESULT = unsafe { std::mem::transmute(contexts.slot(6)) };
        let mut context = null_mut();
        check(create_context(contexts.0, buffer.0, &mut context), "SocketActivityContext")?;
        let context = ComPtr(context);
        let s3 = self.0.cast(&IID_ISTREAMSOCKET3, "IStreamSocket3")?;
        let transfer: extern "system" fn(Ptr, HSTRING, Ptr, i64) -> HRESULT =
            unsafe { std::mem::transmute(s3.slot(ISTREAMSOCKET3_TRANSFEROWNERSHIPWITHCONTEXTANDKEEPALIVETIME)) };
        let id = HString::new(socket_id)?;
        // TimeSpan: unidades de 100 ns.
        let ticks = (keepalive.as_millis() as i64) * 10_000;
        check(transfer(s3.0, id.0, context.0, ticks), "StreamSocket.TransferOwnership(keepalive)")
    }
}

/// Por que a tarefa acordou (SocketActivityTriggerReason).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    None,
    SocketActivity,
    ConnectionAccepted,
    KeepAliveTimerExpired,
    SocketClosed,
    Other(i32),
}

/// Uma ativação em segundo plano. Segura o "deferral" até ser descartada:
/// enquanto existir, o Windows deixa o app trabalhar.
pub struct Activation {
    deferral: ComPtr,
    details: Option<ComPtr>,
    task_name: String,
}

impl Activation {
    /// `args`: ponteiro emprestado recebido em `xaml::on_background_activated`.
    pub fn from_args(args: Ptr) -> Result<Self> {
        let borrowed = std::mem::ManuallyDrop::new(ComPtr(args));
        let args = borrowed.cast(&IID_IBACKGROUNDACTIVATEDEVENTARGS, "IBackgroundActivatedEventArgs")?;
        let instance = args.get_ptr(IBACKGROUNDACTIVATEDEVENTARGS_GET_TASKINSTANCE, "TaskInstance")?;
        let deferral = instance.get_ptr(IBACKGROUNDTASKINSTANCE_GETDEFERRAL, "GetDeferral")?;
        let details = instance
            .get_ptr(IBACKGROUNDTASKINSTANCE_GET_TRIGGERDETAILS, "TriggerDetails")
            .ok()
            .filter(|d| !d.0.is_null())
            .and_then(|d| d.cast(&IID_ISOCKETACTIVITYTRIGGERDETAILS, "ISocketActivityTriggerDetails").ok());
        let task_name = instance
            .get_ptr(IBACKGROUNDTASKINSTANCE_GET_TASK, "TaskInstance.Task")
            .and_then(|t| t.get_string(IBACKGROUNDTASKREGISTRATION_GET_NAME, "Task.Name"))
            .unwrap_or_default();
        Ok(Self { deferral, details, task_name })
    }

    /// Nome da tarefa que acordou o app (ex.: para saber qual gatilho foi).
    pub fn task_name(&self) -> &str {
        &self.task_name
    }

    /// Motivo, id do socket e o socket (se a ativação veio do broker). O socket
    /// é `None` quando ele já não existe (ex.: `SocketClosed`; visto no Lumia:
    /// pedir o StreamSocket aí falhava com 0x800710D8 / 0x8000000E).
    pub fn socket(&self) -> Result<Option<(Reason, String, Option<StreamSocket>)>> {
        let Some(details) = &self.details else { return Ok(None) };
        let reason = match details.get_i32(ISOCKETACTIVITYTRIGGERDETAILS_GET_REASON, "SocketActivity.Reason")? {
            0 => Reason::None,
            1 => Reason::SocketActivity,
            2 => Reason::ConnectionAccepted,
            3 => Reason::KeepAliveTimerExpired,
            4 => Reason::SocketClosed,
            n => Reason::Other(n),
        };
        let info = details.get_ptr(ISOCKETACTIVITYTRIGGERDETAILS_GET_SOCKETINFORMATION, "SocketInformation")?;
        let id = info.get_string(ISOCKETACTIVITYINFORMATION_GET_ID, "SocketActivityInformation.Id")?;
        let socket = info
            .get_ptr(ISOCKETACTIVITYINFORMATION_GET_STREAMSOCKET, "SocketActivityInformation.StreamSocket")
            .ok()
            .filter(|s| !s.0.is_null())
            .map(StreamSocket);
        Ok(Some((reason, id, socket)))
    }
}

impl Drop for Activation {
    fn drop(&mut self) {
        let complete: extern "system" fn(Ptr) -> HRESULT =
            unsafe { std::mem::transmute(self.deferral.slot(IBACKGROUNDTASKDEFERRAL_COMPLETE)) };
        complete(self.deferral.0);
    }
}
