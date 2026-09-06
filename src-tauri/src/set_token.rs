//! `--set-token <module_id>` (§3.12): токен из stdin до EOF, `trim()`, запись в keyring.
//! Коды возврата: 0 — записано, 2 — пустой ввод (ничего не записано), 3 — ошибка keyring.
//! `AttachConsole(ATTACH_PARENT_PROCESS)` — если родительская консоль есть, результат печатается в неё.

use std::io::Read;

use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

pub fn run(module_id: &str) -> i32 {
    // SAFETY: AttachConsole безопасен; неудача (консоли нет) игнорируется.
    let has_console = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() || cfg!(debug_assertions);
    let say = |s: &str| {
        if has_console {
            println!("{s}");
        }
    };
    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_err() {
        buf.clear();
    }
    let token = buf.trim();
    if token.is_empty() {
        tracing::warn!(module = module_id, result = "empty", "secrets.set_token");
        say("пустой ввод: токен не записан");
        return 2;
    }
    match pc_core::secrets::set_token(module_id, token) {
        Ok(()) => {
            tracing::info!(module = module_id, result = "ok", "secrets.set_token");
            say("ok");
            0
        }
        Err(e) => {
            tracing::error!(module = module_id, result = "error", err = %e, "secrets.set_token");
            say(&format!("ошибка keyring: {e}"));
            3
        }
    }
}
