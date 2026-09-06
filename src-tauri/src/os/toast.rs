//! Показ тоста через WinRT (`windows`-крейт): XML → `ToastNotification` → `ToastNotifier` с AUMID.
//! Объекты показанных тостов удерживаются, чтобы обработчик `Activated` работал, пока процесс жив.

use std::collections::VecDeque;
use std::sync::Mutex;

use windows::core::{IInspectable, Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};

static LIVE: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
const KEEP: usize = 24;

/// Показать тост. `on_activated` получает `arguments` при клике по телу или кнопке (путь 1, §3.10).
pub fn show(aumid: &str, xml: &str, on_activated: impl Fn(String) + Send + Sync + 'static) -> Result<(), String> {
    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument: {e}"))?;
    doc.LoadXml(&HSTRING::from(xml)).map_err(|e| format!("LoadXml: {e}"))?;
    let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| format!("CreateToastNotification: {e}"))?;
    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            if let Ok(a) = args.cast::<ToastActivatedEventArgs>() {
                if let Ok(s) = a.Arguments() {
                    on_activated(s.to_string_lossy());
                }
            }
        }
        Ok(())
    });
    toast.Activated(&handler).map_err(|e| format!("Activated: {e}"))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))
        .map_err(|e| format!("CreateToastNotifierWithId({aumid}): {e}"))?;
    notifier.Show(&toast).map_err(|e| format!("Show: {e}"))?;
    if let Ok(mut live) = LIVE.lock() {
        live.push_back(toast);
        while live.len() > KEEP {
            live.pop_front();
        }
    }
    Ok(())
}
