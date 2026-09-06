//! Регистрация идентичности для тостов (§3.10, §3.13): `HKCU\Software\Classes\AppUserModelId\<AUMID>`
//! (`DisplayName`, `IconUri`, `CustomActivator`), `HKCU\Software\Classes\CLSID\{CLSID}\LocalServer32`,
//! ярлык в «Пуске» с `System.AppUserModel.ID` и `System.AppUserModel.ToastActivatorCLSID`.
//! Каждая сборка трогает только записи своего профиля.

use std::path::{Path, PathBuf};

use windows::core::{Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromCLSID, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READWRITE};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SetCurrentProcessExplicitAppUserModelID, ShellLink};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::profile::Identity;

/// `System.AppUserModel.ToastActivatorCLSID` = {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3} pid 26.
const PKEY_TOAST_ACTIVATOR_CLSID: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 26 };

/// Записи реестра AUMID и CLSID для этого профиля.
pub fn register(id: &Identity, exe: &Path, icon: &Path) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (k, _) = hkcu
        .create_subkey(format!(r"Software\Classes\AppUserModelId\{}", id.aumid))
        .map_err(|e| format!("AppUserModelId: {e}"))?;
    k.set_value("DisplayName", &id.display_name).map_err(|e| e.to_string())?;
    k.set_value("IconUri", &icon.to_string_lossy().to_string()).map_err(|e| e.to_string())?;
    k.set_value("CustomActivator", &id.activator_clsid).map_err(|e| e.to_string())?;
    let (c, _) = hkcu
        .create_subkey(format!(r"Software\Classes\CLSID\{}", id.activator_clsid))
        .map_err(|e| format!("CLSID: {e}"))?;
    c.set_value("", &format!("{} toast activator", id.display_name)).map_err(|e| e.to_string())?;
    let (ls, _) = c.create_subkey("LocalServer32").map_err(|e| format!("LocalServer32: {e}"))?;
    ls.set_value("", &format!("\"{}\" --toast-activated", exe.display())).map_err(|e| e.to_string())?;
    Ok(())
}

/// `SetCurrentProcessExplicitAppUserModelID` — до создания окон.
pub fn set_process_aumid(aumid: &str) -> Result<(), String> {
    let w = super::wide(aumid);
    // SAFETY: буфер живёт до конца вызова.
    unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(w.as_ptr())) }.map_err(|e| e.to_string())
}

/// Создать или обновить ярлык профиля в «Пуске» с AUMID и CLSID активатора. Возвращает путь ярлыка.
pub fn ensure_shortcut(id: &Identity, exe: &Path) -> Result<PathBuf, String> {
    let path = id.shortcut_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("каталог ярлыка: {e}"))?;
    }
    let exe = exe.to_path_buf();
    let id = id.clone();
    let out = path.clone();
    super::with_com(move || write_shortcut(&id, &exe, &path))?;
    Ok(out)
}

fn write_shortcut(id: &Identity, exe: &Path, path: &Path) -> Result<(), String> {
    // SAFETY: последовательность COM-вызовов на потоке с инициализированным COM; все указатели — из HSTRING/локальных буферов.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("ShellLink: {e}"))?;
        let pf: IPersistFile = link.cast().map_err(|e| format!("IPersistFile: {e}"))?;
        if path.exists() {
            pf.Load(&HSTRING::from(path), STGM_READWRITE).map_err(|e| format!("Load: {e}"))?;
        }
        link.SetPath(&HSTRING::from(exe)).map_err(|e| format!("SetPath: {e}"))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir)).map_err(|e| format!("SetWorkingDirectory: {e}"))?;
        }
        link.SetDescription(&HSTRING::from(id.display_name)).map_err(|e| format!("SetDescription: {e}"))?;
        link.SetIconLocation(&HSTRING::from(exe), 0).map_err(|e| format!("SetIconLocation: {e}"))?;
        let store: IPropertyStore = link.cast().map_err(|e| format!("IPropertyStore: {e}"))?;
        let v_id = propvariant_lpwstr(id.aumid)?;
        store.SetValue(&PKEY_AppUserModel_ID, &v_id).map_err(|e| format!("SetValue(AUMID): {e}"))?;
        let clsid = super::toast_activator::parse_guid(id.activator_clsid)?;
        let v_clsid = InitPropVariantFromCLSID(&clsid).map_err(|e| format!("PropVariant(CLSID): {e}"))?;
        store.SetValue(&PKEY_TOAST_ACTIVATOR_CLSID, &v_clsid).map_err(|e| format!("SetValue(CLSID): {e}"))?;
        store.Commit().map_err(|e| format!("Commit: {e}"))?;
        pf.Save(&HSTRING::from(path), true).map_err(|e| format!("Save: {e}"))?;
    }
    Ok(())
}

/// `PROPVARIANT` типа VT_LPWSTR (свойства ярлыка требуют именно его, не VT_BSTR); память — CoTaskMemAlloc,
/// освобождается `PropVariantClear` в `Drop`.
fn propvariant_lpwstr(s: &str) -> Result<PROPVARIANT, String> {
    let w = super::wide(s);
    // SAFETY: буфер выделен CoTaskMemAlloc нужного размера и заполнен целиком.
    unsafe {
        let bytes = w.len() * 2;
        let mem = CoTaskMemAlloc(bytes) as *mut u16;
        if mem.is_null() {
            return Err("CoTaskMemAlloc".into());
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), mem, w.len());
        Ok(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_LPWSTR,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(mem) },
                }),
            },
        })
    }
}

/// Прочитать AUMID из существующего ярлыка (для спайка и самопроверки).
pub fn read_shortcut_aumid(path: &Path) -> Result<Option<String>, String> {
    let path = path.to_path_buf();
    super::with_com(move || unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("ShellLink: {e}"))?;
        let pf: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        pf.Load(&HSTRING::from(path.as_path()), STGM_READWRITE).map_err(|e| format!("Load: {e}"))?;
        let store: IPropertyStore = link.cast().map_err(|e| e.to_string())?;
        let v = store.GetValue(&PKEY_AppUserModel_ID).map_err(|e| format!("GetValue: {e}"))?;
        let s = v.to_string();
        Ok(if s.is_empty() { None } else { Some(s) })
    })
}
