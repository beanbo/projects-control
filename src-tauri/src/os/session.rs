//! Завершение сеанса Windows (§3.13): tao/winit не даёт событий `WM_QUERYENDSESSION`/`WM_ENDSESSION`,
//! поэтому на HWND главного окна ставится subclass. `WM_QUERYENDSESSION` → блок-причина + TRUE;
//! `WM_ENDSESSION` → `app.exit(0)` (дальше graceful через `RunEvent::ExitRequested`).

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

const SUBCLASS_ID: usize = 0x5043; // 'PC'

unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                if let Some(app) = crate::app::app_handle() {
                    // Всё сохранить до ответа: после него Windows вправе убить процесс сразу, и
                    // `ExitRequested` может не наступить. 13.09.2026 при штатном выключении ПК
                    // в журнале не осталось даже `session.end`.
                    crate::app::shutdown_now(&app);
                    crate::app::quit(&app);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

/// Установить subclass на HWND главного окна.
pub fn install(hwnd: isize) {
    // SAFETY: hwnd — валидный HWND главного окна; subclass живёт до конца процесса.
    unsafe {
        let _ = SetWindowSubclass(HWND(hwnd as *mut _), Some(subclass_proc), SUBCLASS_ID, 0);
    }
}
