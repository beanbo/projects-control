//! Projects control — тонкий Tauri-слой: команды, ОС-адаптеры, профили. Ядро — в `pc-core`.

pub mod app;
pub mod app_state;
pub mod bridge;
pub mod commands;
pub mod logging;
pub mod os;
pub mod profile;
pub mod set_token;
pub mod spikes;
pub mod texts;

/// Ключи запуска (приложение B): `--autostart`, `--toast-activated`, `--set-token <id>`, `--spike <name>` (dev).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    pub autostart: bool,
    pub toast_activated: bool,
    pub set_token: Option<String>,
    pub spike: Option<String>,
}

impl Args {
    pub fn parse(argv: impl IntoIterator<Item = String>) -> Args {
        let mut a = Args::default();
        let mut it = argv.into_iter();
        while let Some(x) = it.next() {
            match x.as_str() {
                "--autostart" => a.autostart = true,
                "--toast-activated" => a.toast_activated = true,
                "--set-token" => a.set_token = it.next(),
                "--spike" => a.spike = it.next(),
                _ => {}
            }
        }
        if a.spike.is_none() {
            if let Ok(s) = std::env::var("PC_SPIKE") {
                if !s.trim().is_empty() {
                    a.spike = Some(s.trim().to_string());
                }
            }
        }
        a
    }
}

/// Точка входа. Возвращает код процесса.
pub fn run(args: Args) -> i32 {
    let id = profile::identity();
    let _ = std::fs::create_dir_all(id.log_dir());
    logging::init(id);
    logging::install_panic_hook();
    tracing::info!(profile = ?id.profile, aumid = id.aumid, "startup.profile");
    if let Some(module) = args.set_token.as_deref() {
        let code = set_token::run(module);
        logging::flush();
        return code;
    }
    if let Some(name) = args.spike.as_deref() {
        if let Some(code) = spikes::run(name, id) {
            return code;
        }
    }
    let code = app::run(id, args);
    logging::flush();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_parse() {
        let a = Args::parse(["--autostart", "--set-token", "print", "--spike", "toast"].map(String::from));
        assert!(a.autostart && !a.toast_activated);
        assert_eq!(a.set_token.as_deref(), Some("print"));
        assert_eq!(a.spike.as_deref(), Some("toast"));
        let b = Args::parse(["--toast-activated"].map(String::from));
        assert!(b.toast_activated && b.set_token.is_none());
    }
}
