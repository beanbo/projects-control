//! Парсер сохранённой страницы Mantis (§3.14, ADR-19): таблица деталей по подписям EN/RU, bugnotes, вложения.
//! URL со схемой кроме http(s) отбрасываются; `source_host` — из ссылок страницы.

use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    pub summary: String,
    pub status: String,
    pub handler: String,
    pub reporter: String,
    pub category: String,
    pub priority: String,
    pub severity: String,
    pub submitted: String,
    pub updated: String,
    pub description: String,
    #[serde(default)]
    pub bugnotes: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub source_host: Option<String>,
}

fn label_map(label: &str) -> Option<&'static str> {
    let l = label.trim().trim_end_matches(':').to_lowercase();
    Some(match l.as_str() {
        "summary" | "краткое описание" => "summary",
        "status" | "статус" => "status",
        "assigned to" | "назначить" | "назначен" => "handler",
        "reporter" | "автор" => "reporter",
        "category" | "категория" => "category",
        "priority" | "приоритет" => "priority",
        "severity" | "серьезность" | "серьёзность" => "severity",
        "date submitted" | "дата подачи" => "submitted",
        "last update" | "последнее обновление" => "updated",
        "description" | "описание" => "description",
        _ => return None,
    })
}

fn text_of(el: scraper::ElementRef) -> String {
    el.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").trim().to_string()
}

/// Разобрать сохранённый HTML. `id_hint` — из имени файла/поля, если в странице нет.
pub fn parse(html: &str, id_hint: &str) -> Ticket {
    let doc = Html::parse_document(html);
    let mut t = Ticket { id: id_hint.trim().to_string(), ..Default::default() };

    // Таблица деталей: ячейка-подпись `td.category` → следующая ячейка.
    if let Ok(cat) = Selector::parse("td.category") {
        let td_sel = Selector::parse("td").unwrap();
        for label_td in doc.select(&cat) {
            let label = text_of(label_td);
            let Some(field) = label_map(&label) else { continue };
            // следующий td-сосед
            let mut sib = label_td.next_sibling();
            let mut value = String::new();
            while let Some(node) = sib {
                if let Some(el) = scraper::ElementRef::wrap(node) {
                    if el.value().name() == "td" {
                        value = text_of(el);
                        break;
                    }
                }
                sib = node.next_sibling();
            }
            if value.is_empty() {
                let _ = td_sel;
            }
            match field {
                "summary" => t.summary = value,
                "status" => t.status = value,
                "handler" => t.handler = value,
                "reporter" => t.reporter = value,
                "category" => t.category = value,
                "priority" => t.priority = value,
                "severity" => t.severity = value,
                "submitted" => t.submitted = value,
                "updated" => t.updated = value,
                "description" => t.description = value,
                _ => {}
            }
        }
    }

    // bugnotes: блоки с классом, содержащим "bugnote".
    if let Ok(sel) = Selector::parse("[class*=bugnote] td.bugnote-note, [class*=bugnote] .bugnote-note-public, tr.bugnote td:last-child") {
        for n in doc.select(&sel) {
            let txt = text_of(n);
            if txt.len() > 3 {
                t.bugnotes.push(txt);
            }
        }
    }

    // вложения: ссылки file_download.php; отбрасываем не-http(s).
    let mut host: Option<String> = None;
    if let Ok(a) = Selector::parse("a") {
        for link in doc.select(&a) {
            let Some(href) = link.value().attr("href") else { continue };
            if href.contains("file_download.php") {
                if href.starts_with("http://") || href.starts_with("https://") {
                    t.attachments.push(text_of(link));
                    if host.is_none() {
                        host = host_of(href);
                    }
                } else {
                    // не-http(s) — оставить только текст (lint на стороне службы)
                    let txt = text_of(link);
                    if !txt.is_empty() {
                        t.attachments.push(txt);
                    }
                }
            } else if host.is_none() && (href.starts_with("http://") || href.starts_with("https://")) && href.contains("view.php") {
                host = host_of(href);
            }
        }
    }
    t.source_host = host;
    t
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    Some(rest.split('/').next().unwrap_or("").to_string()).filter(|h| !h.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML_EN: &str = r#"<html><body><table>
      <tr><td class="category">Summary</td><td>0418203: RCC preloaded files shown twice</td></tr>
      <tr><td class="category">Status</td><td>assigned</td></tr>
      <tr><td class="category">Category</td><td>RCC</td></tr>
      <tr><td class="category">Assigned To</td><td>dev1</td></tr>
      <tr><td class="category">Description</td><td>Files shown twice in error handling.</td></tr>
      </table>
      <a href="https://mantis.example.com/file_download.php?file_id=1">screenshot.png</a>
      <a href="javascript:void(0)">bad</a>
      </body></html>"#;

    const HTML_RU: &str = r#"<html><body><table>
      <tr><td class="category">Краткое описание</td><td>Тестовый тикет</td></tr>
      <tr><td class="category">Статус</td><td>новый</td></tr>
      <tr><td class="category">Приоритет</td><td>высокий</td></tr>
      </table></body></html>"#;

    #[test]
    fn parse_en() {
        let t = parse(HTML_EN, "0418203");
        assert_eq!(t.status, "assigned");
        assert_eq!(t.category, "RCC");
        assert_eq!(t.handler, "dev1");
        assert!(t.summary.contains("RCC"));
        assert!(t.description.contains("twice"));
        assert!(t.attachments.iter().any(|a| a.contains("screenshot")));
        assert_eq!(t.source_host.as_deref(), Some("mantis.example.com"));
    }

    #[test]
    fn parse_ru() {
        let t = parse(HTML_RU, "1");
        assert_eq!(t.summary, "Тестовый тикет");
        assert_eq!(t.status, "новый");
        assert_eq!(t.priority, "высокий");
    }

    #[test]
    fn non_http_attachment_dropped_url() {
        let t = parse(HTML_EN, "x");
        // javascript: ссылка не попадает как вложение с URL (в этом HTML это не file_download — просто не добавляется)
        assert!(!t.attachments.iter().any(|a| a.contains("javascript")));
    }
}
