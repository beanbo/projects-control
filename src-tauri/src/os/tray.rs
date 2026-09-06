//! Трей (§3.13): иконка по худшему из отправленных статусов, tooltip, меню. Обновляется outbox'ом ядра.

use std::sync::OnceLock;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter};

use pc_core::Status5;

static TRAY: OnceLock<tauri::tray::TrayIcon> = OnceLock::new();

fn color(worst: Option<Status5>) -> [u8; 3] {
    match worst {
        Some(Status5::Err) => [0xE5, 0x62, 0x4F],
        Some(Status5::Degraded) => [0xF0, 0x8A, 0x3E],
        Some(Status5::Suspect) => [0xE3, 0xA6, 0x3A],
        Some(Status5::Ok) => [0x4C, 0xC3, 0x8A],
        Some(Status5::Idle) => [0x6B, 0x72, 0x80],
        None => [0x6B, 0x72, 0x80],
    }
}

/// 32×32 RGBA: залитый кружок цвета статуса на прозрачном фоне.
fn icon(worst: Option<Status5>) -> Image<'static> {
    let (w, h) = (32u32, 32u32);
    let [r, g, b] = color(worst);
    let cx = 15.5f32;
    let cy = 15.5f32;
    let rad = 13.0f32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            let a = if d <= rad - 1.0 {
                255u8
            } else if d <= rad {
                ((rad - d) * 255.0) as u8
            } else {
                0
            };
            let i = ((y * w + x) * 4) as usize;
            px[i] = r;
            px[i + 1] = g;
            px[i + 2] = b;
            px[i + 3] = a;
        }
    }
    Image::new_owned(px, w, h)
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "tray_open", "Открыть", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "tray_settings", "Настройки", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray_quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &settings, &quit])?;
    let tray = TrayIconBuilder::with_id("pc-tray")
        .icon(icon(None))
        .tooltip("Projects control")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray_open" => crate::app::show_main(app),
            "tray_settings" => {
                crate::app::show_main(app);
                let _ = app.emit("pc:navigate", "settings");
            }
            "tray_quit" => {
                crate::app::quit(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, .. } = event {
                crate::app::show_main(&tray.app_handle().clone());
            }
        })
        .build(app)?;
    let _ = TRAY.set(tray);
    Ok(())
}

/// Обновить иконку и tooltip трея (из outbox по худшему отправленному статусу).
pub fn update(worst: Option<Status5>, tooltip: &str) {
    if let Some(tray) = TRAY.get() {
        let _ = tray.set_icon(Some(icon(worst)));
        let _ = tray.set_tooltip(Some(tooltip));
    }
}
