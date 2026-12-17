//! Инвариант §5.5: ни одной строки про конкретный проект (id, скиллы) в продакшн-исходниках.
//! Прод — это `src/**`, `src-tauri/src/**`, `src-tauri/crates/*/src/**`, исключая `*.test.ts`
//! и блоки `#[cfg(test)]`. Проектные id и скиллы живут только в `tests/fixtures/`.
//!
//! Приёмка 6 (grep-инвариант, §8): список id из `tests/fixtures/manifests/examples/`, строки
//! скиллов из `tests/fixtures/tickets-live-repo/pc-prompts.json`.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR = .../src-tauri
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// Продакшн-каталоги с исходниками.
fn prod_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.join("src"), root.join("src-tauri").join("src")];
    let crates = root.join("src-tauri").join("crates");
    if let Ok(rd) = std::fs::read_dir(&crates) {
        for e in rd.flatten() {
            let s = e.path().join("src");
            if s.is_dir() {
                dirs.push(s);
            }
        }
    }
    dirs
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(&p, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let ext_ok = name.ends_with(".rs") || name.ends_with(".ts") || name.ends_with(".tsx") || name.ends_with(".css") || name.ends_with(".ps1");
            // *.test.ts / *.test.tsx — тестовые, исключаем.
            let is_test = name.ends_with(".test.ts") || name.ends_with(".test.tsx");
            if ext_ok && !is_test {
                out.push(p);
            }
        }
    }
}

/// Вырезать блоки `#[cfg(test)]` (со следующим за ними элементом по балансу фигурных скобок).
/// Работа побайтовая (UTF-8-безопасно): маркер и скобки — ASCII.
fn strip_cfg_test(src: &str) -> String {
    const MARK: &[u8] = b"#[cfg(test)]";
    let bytes = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(MARK) {
            // Пропустить до первой '{', затем до парной '}'.
            let mut j = i + MARK.len();
            while j < bytes.len() && bytes[j] != b'{' {
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            let mut depth = 0i32;
            while j < bytes.len() {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            i = j;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Есть ли `needle` как отдельный токен (границы — не-идентификаторные символы).
fn has_token(hay: &str, needle: &str) -> bool {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return false;
    }
    let mut i = 0;
    while i + n.len() <= h.len() {
        if &h[i..i + n.len()] == n {
            let before_ok = i == 0 || !is_ident_char(h[i - 1]);
            let after_i = i + n.len();
            let after_ok = after_i >= h.len() || !is_ident_char(h[after_i]);
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn example_ids(root: &Path) -> Vec<String> {
    let dir = root.join("tests").join("fixtures").join("manifests").join("examples");
    let mut ids = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(&p) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
            if let Some(id) = v.get("id").and_then(|x| x.as_str()) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

fn skills(root: &Path) -> Vec<String> {
    let p = root.join("tests").join("fixtures").join("tickets-live-repo").join("pc-prompts.json");
    let Ok(t) = std::fs::read_to_string(&p) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return Vec::new() };
    v.get("skills")
        .and_then(|s| s.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

#[test]
fn no_project_identity_in_production_sources() {
    let root = repo_root();
    let ids = example_ids(&root);
    let skills = skills(&root);
    assert!(!ids.is_empty(), "не нашёл id примеров в tests/fixtures/manifests/examples/");
    assert!(!skills.is_empty(), "не нашёл скиллы в фикстуре pc-prompts.json");

    let mut files = Vec::new();
    for d in prod_dirs(&root) {
        collect_files(&d, &mut files);
    }
    assert!(files.len() > 20, "подозрительно мало прод-файлов: {}", files.len());

    let mut violations: Vec<String> = Vec::new();
    for f in &files {
        let Ok(raw) = std::fs::read_to_string(f) else { continue };
        let src = if f.extension().and_then(|x| x.to_str()) == Some("rs") { strip_cfg_test(&raw) } else { raw };
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        for id in &ids {
            if has_token(&src, id) {
                violations.push(format!("{rel}: проектный id `{id}` как токен"));
            }
        }
        for sk in &skills {
            if src.contains(sk.as_str()) {
                violations.push(format!("{rel}: строка скилла `{sk}`"));
            }
        }
    }

    assert!(violations.is_empty(), "нарушения §5.5 (проектные знания в прод-исходниках):\n{}", violations.join("\n"));
}

/// Ядро зовёт `OsPort` из своих задач, поэтому реализация в оболочке не вправе синхронно ждать ядро:
/// такое ожидание изнутри runtime паникует и убивает задачу ядра со всеми акторами. 14.09.2026 так
/// нажатие на тост остановило опрос всех модулей.
#[test]
fn os_adapter_never_blocks_on_core() {
    let src = repo_root().join("src-tauri").join("src");
    let bridge = std::fs::read_to_string(src.join("bridge.rs")).unwrap();
    let start = bridge.find("impl OsPort for OsAdapter").expect("impl OsPort for OsAdapter");
    let adapter = &bridge[start..];
    for bad in ["block_on", "show_main("] {
        assert!(!adapter.contains(bad), "OsAdapter не должен звать `{bad}`: он работает из задач ядра");
    }
    let app = std::fs::read_to_string(src.join("app.rs")).unwrap().replace("\r\n", "\n");
    let f = app.find("pub fn show_window_only").expect("show_window_only");
    let end = app[f..].find("\n}\n").expect("конец show_window_only");
    assert!(!app[f..f + end].contains("block_on"), "show_window_only не должен ждать ядро");
}

/// Все коды lint'ов из `pc-contract` должны быть задокументированы в `integration/CONTRACT.md`
/// и иметь русское описание в `src/features/settings/lints.ts`.
#[test]
fn contract_lint_codes_match_docs_and_ui() {
    let root = repo_root();
    let contract_md = std::fs::read_to_string(root.join("integration").join("CONTRACT.md")).unwrap();
    let ui_lints = std::fs::read_to_string(root.join("src").join("features").join("settings").join("lints.ts")).unwrap();
    let sources = [
        root.join("src-tauri/crates/pc-contract/src/normalize.rs"),
        root.join("src-tauri/crates/pc-contract/src/manifest.rs"),
    ];
    let re = regex::Regex::new(r#"(?:cx\.lint(?:_sample)?|Lint::new)\(\s*"([a-z0-9_]+)""#).unwrap();
    let mut codes: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for path in sources {
        let raw = std::fs::read_to_string(&path).unwrap();
        let src = strip_cfg_test(&raw);
        for cap in re.captures_iter(&src) {
            codes.insert(cap[1].to_string());
        }
    }
    assert!(codes.len() >= 30, "ожидали >= 30 кодов lint'ов, нашли {}", codes.len());
    let mut missing_docs = Vec::new();
    let mut missing_ui = Vec::new();
    for code in &codes {
        if !contract_md.contains(&format!("`{code}`")) {
            missing_docs.push(code.clone());
        }
        if !ui_lints.contains(&format!("{code}:")) {
            missing_ui.push(code.clone());
        }
    }
    assert!(missing_docs.is_empty(), "коды lint'ов отсутствуют в integration/CONTRACT.md: {missing_docs:?}");
    assert!(missing_ui.is_empty(), "коды lint'ов отсутствуют в src/features/settings/lints.ts: {missing_ui:?}");
}
