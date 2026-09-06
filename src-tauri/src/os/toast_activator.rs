//! COM-активатор тостов (`INotificationActivationCallback`, ADR-11): обслуживает клики из Центра уведомлений
//! после ухода тоста с экрана и запуск приложения COM-сервером (`--toast-activated`).
//! Класс-фабрика регистрируется на отдельном MTA-потоке (D-4: не зависим от инициализации COM в tao).

use std::ffi::c_void;
use std::sync::mpsc;

use windows::core::{IUnknown, Interface, Ref, Result, GUID, PCWSTR};
use windows_implement::implement;
use windows::core::BOOL;
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_POINTER};
use windows::Win32::System::Com::{
    CoInitializeEx, CoRegisterClassObject, IClassFactory, IClassFactory_Impl, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Impl, NOTIFICATION_USER_INPUT_DATA,
};

#[implement(INotificationActivationCallback)]
struct Activator {
    tx: mpsc::Sender<String>,
}

impl INotificationActivationCallback_Impl for Activator_Impl {
    fn Activate(
        &self,
        _appusermodelid: &PCWSTR,
        invokedargs: &PCWSTR,
        _data: *const NOTIFICATION_USER_INPUT_DATA,
        _count: u32,
    ) -> Result<()> {
        // SAFETY: строка от ОС, завершается нулём.
        let args = if invokedargs.is_null() { String::new() } else { unsafe { invokedargs.to_string() }.unwrap_or_default() };
        let _ = self.tx.send(args);
        Ok(())
    }
}

#[implement(IClassFactory)]
struct Factory {
    tx: mpsc::Sender<String>,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, punkouter: Ref<'_, IUnknown>, riid: *const GUID, ppvobject: *mut *mut c_void) -> Result<()> {
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if ppvobject.is_null() || riid.is_null() {
            return Err(E_POINTER.into());
        }
        let obj: IUnknown = Activator { tx: self.tx.clone() }.into();
        // SAFETY: riid/ppvobject проверены на null; query пишет интерфейс или E_NOINTERFACE.
        unsafe { obj.query(riid, ppvobject).ok() }
    }

    fn LockServer(&self, _flock: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Запустить COM-сервер активации: поток с MTA, `CoRegisterClassObject(clsid, REGCLS_MULTIPLEUSE)`.
/// `on_args` вызывается на отдельном потоке-доставщике при каждой активации.
pub fn start(clsid_text: &str, on_args: impl Fn(String) + Send + 'static) -> std::result::Result<(), String> {
    let clsid = parse_guid(clsid_text)?;
    let (tx, rx) = mpsc::channel::<String>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(), String>>();
    std::thread::Builder::new()
        .name("pc-toast-activator".into())
        .spawn(move || {
            // SAFETY: свежий поток; COM живёт до конца процесса — CoUninitialize не вызывается намеренно.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_err() {
                let _ = ready_tx.send(Err(format!("CoInitializeEx: {hr}")));
                return;
            }
            let factory: IClassFactory = Factory { tx }.into();
            let r = unsafe { CoRegisterClassObject(&clsid, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) };
            match r {
                Ok(_cookie) => {
                    let _ = ready_tx.send(Ok(()));
                    // Держим фабрику и поток живыми: вызовы Activate приходят на RPC-потоки MTA.
                    loop {
                        std::thread::park();
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("CoRegisterClassObject: {e}")));
                }
            }
        })
        .map_err(|e| e.to_string())?;
    ready_rx.recv().map_err(|_| "поток активатора не ответил".to_string())??;
    std::thread::Builder::new()
        .name("pc-toast-deliver".into())
        .spawn(move || {
            for args in rx {
                on_args(args);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` → GUID.
pub fn parse_guid(s: &str) -> std::result::Result<GUID, String> {
    let t = s.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() != 5 {
        return Err(format!("CLSID не разобран: {s}"));
    }
    let p = |i: usize, len: usize| -> std::result::Result<u64, String> {
        if parts[i].len() != len {
            return Err(format!("CLSID не разобран: {s}"));
        }
        u64::from_str_radix(parts[i], 16).map_err(|_| format!("CLSID не разобран: {s}"))
    };
    let d1 = p(0, 8)? as u32;
    let d2 = p(1, 4)? as u16;
    let d3 = p(2, 4)? as u16;
    let d4a = p(3, 4)?;
    let d4b = p(4, 12)?;
    let d4 = [
        (d4a >> 8) as u8,
        d4a as u8,
        (d4b >> 40) as u8,
        (d4b >> 32) as u8,
        (d4b >> 24) as u8,
        (d4b >> 16) as u8,
        (d4b >> 8) as u8,
        d4b as u8,
    ];
    Ok(GUID::from_values(d1, d2, d3, d4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_parse() {
        let g = parse_guid("{7B1F2C4A-3D5E-4F60-9A7B-1C2D3E4F5A61}").unwrap();
        assert_eq!(g.data1, 0x7B1F2C4A);
        assert_eq!(g.data2, 0x3D5E);
        assert_eq!(g.data3, 0x4F60);
        assert_eq!(g.data4, [0x9A, 0x7B, 0x1C, 0x2D, 0x3E, 0x4F, 0x5A, 0x61]);
        assert!(parse_guid("nope").is_err());
    }
}
