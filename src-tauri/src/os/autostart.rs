//! Автозапуск — задача планировщика через COM `ITaskService` (§3.13, ADR-13). Имя задачи — по профилю.
//! XML передаётся строкой (BSTR), дети `<Settings>` — строго в порядке схемы.

use std::path::{Path, PathBuf};

use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;

use crate::profile::Identity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInfo {
    pub enabled: bool,
    pub exe: PathBuf,
}

fn esc(s: &str) -> String {
    super::toast_xml::esc(s)
}

/// XML задачи: вход пользователя → `<exe> --autostart`, без лимита времени выполнения, без остановки на батарее.
pub fn task_xml(exe: &Path, sid: &str, description: &str) -> String {
    let exe_s = esc(&exe.to_string_lossy());
    let dir = esc(&exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
    let sid = esc(sid);
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>",
            "<Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">",
            "<RegistrationInfo><Description>{desc}</Description></RegistrationInfo>",
            "<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>",
            "<Principals><Principal id=\"Author\"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>",
            "<Settings>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<AllowHardTerminate>true</AllowHardTerminate>",
            "<StartWhenAvailable>false</StartWhenAvailable>",
            "<RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>",
            "<IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>",
            "<AllowStartOnDemand>true</AllowStartOnDemand>",
            "<Enabled>true</Enabled>",
            "<Hidden>false</Hidden>",
            "<RunOnlyIfIdle>false</RunOnlyIfIdle>",
            "<WakeToRun>false</WakeToRun>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<Priority>7</Priority>",
            "</Settings>",
            "<Actions Context=\"Author\"><Exec><Command>{exe}</Command><Arguments>--autostart</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>",
            "</Task>"
        ),
        desc = esc(description),
        sid = sid,
        exe = exe_s,
        dir = dir
    )
}

/// Порядок детей `<Settings>` по схеме планировщика (для теста).
pub const SETTINGS_ORDER: [&str; 14] = [
    "MultipleInstancesPolicy",
    "DisallowStartIfOnBatteries",
    "StopIfGoingOnBatteries",
    "AllowHardTerminate",
    "StartWhenAvailable",
    "RunOnlyIfNetworkAvailable",
    "IdleSettings",
    "AllowStartOnDemand",
    "Enabled",
    "Hidden",
    "RunOnlyIfIdle",
    "WakeToRun",
    "ExecutionTimeLimit",
    "Priority",
];

/// SID текущего пользователя (строкой).
pub fn current_user_sid() -> Result<String, String> {
    // SAFETY: стандартная последовательность OpenProcessToken/GetTokenInformation с буфером нужного размера.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(|e| format!("OpenProcessToken: {e}"))?;
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), len, &mut len)
            .map_err(|e| format!("GetTokenInformation: {e}"))?;
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut psz = windows::core::PWSTR::null();
        ConvertSidToStringSidW(tu.User.Sid, &mut psz).map_err(|e| format!("ConvertSidToStringSid: {e}"))?;
        let s = psz.to_string().map_err(|e| e.to_string())?;
        windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(psz.0 as *mut _)));
        let _ = windows::Win32::Foundation::CloseHandle(token);
        Ok(s)
    }
}

fn root_folder() -> Result<(ITaskService, ITaskFolder), String> {
    // SAFETY: COM инициализирован вызывающим `with_com`.
    unsafe {
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("TaskScheduler: {e}"))?;
        svc.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())
            .map_err(|e| format!("Connect: {e}"))?;
        let folder = svc.GetFolder(&BSTR::from("\\")).map_err(|e| format!("GetFolder: {e}"))?;
        Ok((svc, folder))
    }
}

/// Создать/обновить задачу профиля на текущий exe.
pub fn enable(id: &Identity, exe: &Path) -> Result<(), String> {
    let name = id.task_name.to_string();
    let desc = format!("{} — запуск при входе в Windows", id.display_name);
    let exe = exe.to_path_buf();
    super::with_com(move || {
        let sid = current_user_sid()?;
        let xml = task_xml(&exe, &sid, &desc);
        let (_svc, folder) = root_folder()?;
        // SAFETY: см. root_folder.
        unsafe {
            folder
                .RegisterTask(
                    &BSTR::from(name.as_str()),
                    &BSTR::from(xml.as_str()),
                    TASK_CREATE_OR_UPDATE.0,
                    &VARIANT::from(sid.as_str()),
                    &VARIANT::default(),
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &VARIANT::default(),
                )
                .map_err(|e| format!("RegisterTask: {e}"))?;
        }
        Ok(())
    })
}

/// Удалить задачу профиля (отсутствие — не ошибка).
pub fn disable(id: &Identity) -> Result<(), String> {
    let name = id.task_name.to_string();
    super::with_com(move || {
        let (_svc, folder) = root_folder()?;
        // SAFETY: см. root_folder.
        unsafe {
            match folder.DeleteTask(&BSTR::from(name.as_str()), 0) {
                Ok(()) => Ok(()),
                Err(e) if is_not_found(&e) => Ok(()),
                Err(e) => Err(format!("DeleteTask: {e}")),
            }
        }
    })
}

fn is_not_found(e: &windows::core::Error) -> bool {
    // ERROR_FILE_NOT_FOUND как HRESULT
    e.code().0 as u32 == 0x8007_0002
}

/// Прочитать задачу профиля: `None` — нет задачи.
pub fn query(id: &Identity) -> Result<Option<TaskInfo>, String> {
    let name = id.task_name.to_string();
    super::with_com(move || {
        let (_svc, folder) = root_folder()?;
        // SAFETY: см. root_folder.
        unsafe {
            let task: IRegisteredTask = match folder.GetTask(&BSTR::from(name.as_str())) {
                Ok(t) => t,
                Err(e) if is_not_found(&e) => return Ok(None),
                Err(e) => return Err(format!("GetTask: {e}")),
            };
            let enabled = task.Enabled().map_err(|e| format!("Enabled: {e}"))?.as_bool();
            let def = task.Definition().map_err(|e| format!("Definition: {e}"))?;
            let actions = def.Actions().map_err(|e| format!("Actions: {e}"))?;
            let first = actions.get_Item(1).map_err(|e| format!("Actions.Item(1): {e}"))?;
            let exec: IExecAction = first.cast().map_err(|e| format!("IExecAction: {e}"))?;
            let mut path_b = BSTR::default();
            exec.Path(&mut path_b).map_err(|e| format!("Path: {e}"))?;
            let path = path_b.to_string();
            Ok(Some(TaskInfo { enabled, exe: PathBuf::from(path) }))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_children_in_schema_order() {
        let xml = task_xml(Path::new(r"C:\Program Files\x\a.exe"), "S-1-5-21-1", "d & e");
        let start = xml.find("<Settings>").unwrap();
        let end = xml.find("</Settings>").unwrap();
        let body = &xml[start..end];
        let mut last = 0;
        for tag in SETTINGS_ORDER {
            let pos = body.find(&format!("<{tag}>")).unwrap_or_else(|| panic!("нет <{tag}>"));
            assert!(pos > last, "{tag} не по порядку");
            last = pos;
        }
        assert!(xml.contains("<Description>d &amp; e</Description>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Command>C:\\Program Files\\x\\a.exe</Command>"));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));
    }
}
