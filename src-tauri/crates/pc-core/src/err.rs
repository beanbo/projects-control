//! Ошибка команды ядра: `code` — для логики UI, `text` — русская фраза для баннера/подсказки (приложение B).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError {
    pub code: String,
    pub text: String,
}

impl CoreError {
    pub fn new(code: &str, text: impl Into<String>) -> CoreError {
        CoreError { code: code.to_string(), text: text.into() }
    }
    pub fn busy() -> CoreError {
        CoreError::new("busy", "ядро занято, повторите")
    }
    pub fn not_found(text: impl Into<String>) -> CoreError {
        CoreError::new("not_found", text)
    }
    pub fn invalid(text: impl Into<String>) -> CoreError {
        CoreError::new("invalid", text)
    }
    pub fn unsupported(text: impl Into<String>) -> CoreError {
        CoreError::new("unsupported", text)
    }
    pub fn os(text: impl Into<String>) -> CoreError {
        CoreError::new("os", text)
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.text)
    }
}

pub type CmdResult<T> = Result<T, CoreError>;
