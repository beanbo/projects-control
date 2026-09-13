//! Строки, порождаемые ядром (§4.7). UI показывает свой текст по `key`, иначе — этот.

pub const AGENT_DOWN: &str = "Агент не отвечает";
pub const AGENT_UP: &str = "Связь с агентом восстановлена";
pub const INTERNAL_ERROR: &str = "Внутренняя ошибка";
pub const MODULE_RESTARTED: &str = "модуль перезапущен после внутренней ошибки";
pub const MODULE_STALLED: &str = "Модуль не отвечает";

/// «статус мигает: N смен за час» — одна сводка вместо потока поштучных смен.
pub fn status_flapping(changes: usize) -> String {
    format!("Статус мигает: {changes} смен за час")
}

/// «агент не отвечает N мин» / «с момента запуска».
pub fn agent_down_detail(mins: Option<u64>) -> String {
    match mins {
        Some(m) => format!("агент не отвечает {m} мин"),
        None => "агент не отвечает с момента запуска".to_string(),
    }
}
