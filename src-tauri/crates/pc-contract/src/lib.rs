//! pc-contract: типы манифеста и контракта агента (`raw` — как пришло, `model` — нормализованные),
//! нормализация (ACL), санитизация текста, lint'ы, валидация переменных, разбор времени, правила манифеста.
//! Никаких знаний о конкретных проектах.

pub mod lint;
pub mod manifest;
pub mod model;
pub mod normalize;
pub mod raw;
pub mod sanitize;
pub mod texts;
pub mod time;
pub mod validate;

pub use lint::{Lint, LintCount};
pub use model::*;
