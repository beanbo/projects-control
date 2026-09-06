//! Профили сборки (§3.13, ADR-23): все идентичности, которыми приложение представляется ОС,
//! зависят от профиля `Dev` / `Release`. Каждая сборка регистрирует и чинит только свои записи.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Dev,
    Release,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub profile: Profile,
    /// AppUserModelID для тостов и панели задач.
    pub aumid: &'static str,
    /// CLSID COM-активатора тостов, в фигурных скобках.
    pub activator_clsid: &'static str,
    /// Имя ярлыка в «Пуске».
    pub shortcut_name: &'static str,
    /// Имя задачи планировщика (автозапуск).
    pub task_name: &'static str,
    /// Имя каталога состояния (`%APPDATA%\<name>`) и каталога WebView2 (`%LOCALAPPDATA%\<name>\webview`).
    pub dir_name: &'static str,
    /// Заголовок окна и имя в трее.
    pub display_name: &'static str,
    /// Идентификатор single-instance (совпадает с `identifier` конфига Tauri этого профиля).
    pub single_instance_id: &'static str,
}

pub const RELEASE: Identity = Identity {
    profile: Profile::Release,
    aumid: "ru.projectscontrol.desktop",
    activator_clsid: "{7B1F2C4A-3D5E-4F60-9A7B-1C2D3E4F5A61}",
    shortcut_name: "Projects control.lnk",
    task_name: "ProjectsControl",
    dir_name: "ProjectsControl",
    display_name: "Projects control",
    single_instance_id: "ru.projectscontrol.desktop",
};

pub const DEV: Identity = Identity {
    profile: Profile::Dev,
    aumid: "ru.projectscontrol.desktop.dev",
    activator_clsid: "{7B1F2C4A-3D5E-4F60-9A7B-1C2D3E4F5A62}",
    shortcut_name: "Projects control (dev).lnk",
    task_name: "ProjectsControl-dev",
    dir_name: "ProjectsControl-dev",
    display_name: "Projects control (dev)",
    single_instance_id: "ru.projectscontrol.desktop.dev",
};

/// Текущий профиль: `cfg!(debug_assertions)`, переопределяется `PC_PROFILE=dev|release`.
pub fn current() -> Profile {
    profile_from(std::env::var("PC_PROFILE").ok().as_deref(), cfg!(debug_assertions))
}

pub fn profile_from(env: Option<&str>, debug: bool) -> Profile {
    match env.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("dev") => Profile::Dev,
        Some("release") => Profile::Release,
        _ => {
            if debug {
                Profile::Dev
            } else {
                Profile::Release
            }
        }
    }
}

pub fn identity() -> &'static Identity {
    identity_of(current())
}

pub fn identity_of(p: Profile) -> &'static Identity {
    match p {
        Profile::Dev => &DEV,
        Profile::Release => &RELEASE,
    }
}

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

impl Identity {
    /// `%APPDATA%\<dir_name>` — настройки, seen-events, edits, logs.
    pub fn state_dir(&self) -> PathBuf {
        env_dir("APPDATA").join(self.dir_name)
    }
    /// `%APPDATA%\<dir_name>\logs`.
    pub fn log_dir(&self) -> PathBuf {
        self.state_dir().join("logs")
    }
    /// `%LOCALAPPDATA%\<dir_name>\webview` — userDataFolder WebView2 (D-9).
    pub fn webview_dir(&self) -> PathBuf {
        env_dir("LOCALAPPDATA").join(self.dir_name).join("webview")
    }
    /// Ярлык в «Пуске» текущего пользователя.
    pub fn shortcut_path(&self) -> PathBuf {
        env_dir("APPDATA")
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(self.shortcut_name)
    }
    pub fn is_dev(&self) -> bool {
        self.profile == Profile::Dev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_and_release_identities_differ_in_every_field() {
        assert_ne!(DEV.aumid, RELEASE.aumid);
        assert_ne!(DEV.activator_clsid, RELEASE.activator_clsid);
        assert_ne!(DEV.shortcut_name, RELEASE.shortcut_name);
        assert_ne!(DEV.task_name, RELEASE.task_name);
        assert_ne!(DEV.dir_name, RELEASE.dir_name);
        assert_ne!(DEV.display_name, RELEASE.display_name);
        assert_ne!(DEV.single_instance_id, RELEASE.single_instance_id);
        assert_ne!(DEV.state_dir(), RELEASE.state_dir());
        assert_ne!(DEV.webview_dir(), RELEASE.webview_dir());
        assert_ne!(DEV.shortcut_path(), RELEASE.shortcut_path());
    }

    #[test]
    fn clsids_are_well_formed() {
        for id in [&DEV, &RELEASE] {
            let c = id.activator_clsid;
            assert!(c.starts_with('{') && c.ends_with('}') && c.len() == 38, "{c}");
        }
    }

    #[test]
    fn env_overrides_debug_assertions() {
        assert_eq!(profile_from(Some("dev"), false), Profile::Dev);
        assert_eq!(profile_from(Some("release"), true), Profile::Release);
        assert_eq!(profile_from(Some("RELEASE "), true), Profile::Release);
        assert_eq!(profile_from(None, true), Profile::Dev);
        assert_eq!(profile_from(None, false), Profile::Release);
        assert_eq!(profile_from(Some("garbage"), false), Profile::Release);
    }
}
