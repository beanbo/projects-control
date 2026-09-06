//! Фокус окна Claude Desktop и открытие путей/URL (§3.14). Окно принимается только у процесса `claude_process`
//! (не браузер/терминал с заголовком «Claude»); заголовок — вторичный фильтр.

use std::path::Path;

use windows::core::{BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, MAX_PATH};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE, GetWindow, GW_OWNER,
};

use pc_core::ports::{FocusResult, FocusSpec};

struct Found {
    process: String,
    title_contains: String,
    hwnd: Option<HWND>,
    image: Option<String>,
}

fn image_of(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess/QueryFullProcessImageNameW со стандартными аргументами; хендл закрывается.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; MAX_PATH as usize];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if !ok {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&s).file_name().and_then(|f| f.to_str()).map(|f| f.to_string())
    }
}

fn title_of(hwnd: HWND) -> String {
    // SAFETY: буфер нужного размера.
    unsafe {
        let mut buf = vec![0u16; 512];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let f = unsafe { &mut *(lparam.0 as *mut Found) };
    if f.hwnd.is_some() {
        return BOOL(1);
    }
    // видимое окно верхнего уровня без владельца
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    if !unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or_default().is_invalid() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return BOOL(1);
    }
    let Some(img) = image_of(pid) else { return BOOL(1) };
    if !img.eq_ignore_ascii_case(&f.process) {
        return BOOL(1);
    }
    // вторичный фильтр по заголовку (если задан)
    if !f.title_contains.is_empty() {
        let title = title_of(hwnd);
        if !title.to_lowercase().contains(&f.title_contains.to_lowercase()) {
            // процесс совпал, заголовок нет — запомним как кандидата, но продолжим искать точный
            f.image = Some(img);
            return BOOL(1);
        }
    }
    f.hwnd = Some(hwnd);
    f.image = Some(img);
    BOOL(1)
}

pub fn focus(spec: &FocusSpec) -> FocusResult {
    let mut found = Found { process: spec.process.clone(), title_contains: spec.title_contains.clone(), hwnd: None, image: None };
    // SAFETY: enum_proc получает &mut Found через lparam; живёт до конца EnumWindows.
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut found as *mut _ as isize));
    }
    match found.hwnd {
        Some(hwnd) => {
            // SAFETY: валидный HWND найденного окна.
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            FocusResult { focused: true, launched: false, matched_process: found.image }
        }
        None => FocusResult { focused: false, launched: false, matched_process: found.image },
    }
}

pub fn shell_open(target: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // SAFETY: строки живут до конца вызова; ShellExecuteW не хранит указатели.
    let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecute: код {}", r.0 as isize))
    }
}

pub fn launch_claude(shortcut: &str, spec: &FocusSpec) -> FocusResult {
    if shell_open(shortcut).is_err() {
        return FocusResult { focused: false, launched: false, matched_process: None };
    }
    // ждать окно процесса ≤ 15 с
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let r = focus(spec);
        if r.focused {
            return FocusResult { focused: true, launched: true, matched_process: r.matched_process };
        }
    }
    FocusResult { focused: false, launched: true, matched_process: None }
}
