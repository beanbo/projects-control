//! Адаптеры ОС (Windows): тосты, COM-активатор, AUMID/ярлык, планировщик задач.
//! Все строки из внешних данных сюда попадают уже после `sanitize_text` и экранируются под целевой формат.

pub mod aumid;
pub mod autostart;
pub mod focus;
pub mod game_mode;
pub mod session;
pub mod toast;
pub mod toast_activator;
pub mod toast_xml;
pub mod tray;
pub mod updater;

/// UTF-16 с завершающим нулём для Win32 API.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Выполнить `f` на отдельном потоке с собственной инициализацией COM (MTA), дождаться результата.
/// Так COM-вызовы не зависят от апартамента вызывающего потока (главный поток tao — STA).
pub fn with_com<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    std::thread::Builder::new()
        .name("pc-com".into())
        .spawn(move || {
            // SAFETY: инициализация COM на свежем потоке; CoUninitialize в конце того же потока.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_err() {
                return Err(format!("CoInitializeEx: {hr}"));
            }
            let r = f();
            unsafe { CoUninitialize() };
            r
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "поток COM завершился паникой".to_string())?
}
