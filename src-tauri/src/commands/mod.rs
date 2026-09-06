//! Команды Tauri (приложение B). Никакого IO — только пересылка в ядро через `CoreHandle`.

pub mod core;
pub mod modules;
pub mod settings;
pub mod tickets;
