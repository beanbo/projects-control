# Шаг 5 — тикеты и Claude: отчёт

Вкладка «Тикеты» у модулей с фичей `tickets` (спека 3.3, §3.14): локальная копия Mantis, промпты из `pc-prompts.json`, два режима Claude (GUI по умолчанию · `claude -p` запасной), настройки Claude. Вся семантика тикетов — в изолированном крейте `pc-tickets`; ядро знает о фиче только через пять родовых точек `FeatureHook`.

## Сделано

**Rust (`pc-tickets`)** — уже был собран ранее на этом шаге, здесь достроена обвязка Tauri и приёмка:
- `TicketsService` реализует `FeatureHook` (`on_module_changed` кладёт/снимает `TicketsConfig` из `manifest.tickets`); методы `list`/`get`/`set_local`/`prompts`/`prompt_preview`/`import_html`/`handoff_gui`/`run_cli`/`cancel_cli`/`open_path`/`links`.
- Парсер Mantis (`mantis::parse`, схема `mantis_bug_table`, EN/RU-подписи, bugnotes, вложения, `source_host`, не-http вложения отбрасываются).
- Промпты (`build_prompt`): неподделываемая граница `‹untrusted-ticket-data-{nonce}›`, `scrub` вырезает имя тега и C0/C1, канарейка на инъекцию; nonce на запуск ≠ nonce превью (`preview0`).
- Режим GUI (`handoff_gui`): заголовок `Тикет <id> · <summary>` + путь к репозиторию + промпт → буфер → `focus_window` только процесса Claude (не браузер/терминал); если окна нет и ярлык задан — `launch_claude`; запись в `runs` «передано в Claude GUI · результат не отслеживается». Режим `-p` (`run_cli`): промпт со свежим nonce через stdin, `--permission-mode plan|acceptEdits`, хвост вывода, отмена = kill.

**Tauri-слой**:
- Плагин `tauri-plugin-dialog` подключён (`app.rs`), разрешение `dialog:allow-open` в `capabilities/default.json` — для выбора сохранённого HTML.
- `OsPort` дополнен `focus_window`/`shell_open`/`launch_claude` (реализация в `os/focus.rs`: `EnumWindows` по образу процесса, `SetForegroundWindow`, `ShellExecuteW`).
- 10 команд в `commands/tickets.rs`, зарегистрированы в `invoke_handler`; `AppState` получил поле `tickets`; `settings_update` пробрасывает `features.tickets` в сервис через `set_settings`.

**Фронтенд**:
- `src/features/tickets/TicketsTab.tsx` (+ CSS): список слева (`id`, summary, категория, Mantis-статус цветом, локальный статус, handler, обновлён) + «+ Импорт из Mantis»; карточка справа (статусы-пилюли, summary, сетка полей, описание, bugnotes, локальные ссылки — ветка/результаты/вложения, результаты кликабельны через `open_path`); блок **Claude**: переключатель GUI / `claude -p`, пресеты из `pc-prompts.json`, скиллы (инфо-чипы, применяются автоматически), свободный промпт, живое превью собранного промпта, кнопка «⧉ В буфер и в Claude» (GUI) / «▶ Запустить» (`-p`) с чекбоксом «полный доступ (acceptEdits)» и подтверждением, зелёный баннер «Промпт скопирован…» на 8 с, консоль вывода `-p` с отменой (опрос хвоста, пока идёт), история прогонов.
- `ImportDialog`: выбор HTML-файла (команда плагина `plugin:dialog|open` напрямую, без JS-обёртки) или вставка HTML; разбор через `import_html`.
- `ClaudeSettings` в Настройках (ярлык Claude Desktop, путь к CLI, имя процесса окна, заголовок окна) — видна, если хоть один модуль объявил `tickets` в `features_declared` (SPEC3-1). Сохранение по `blur`/Enter в `settings.features.tickets.*`.
- Вкладка «Тикеты» в `ModulePage` — только при `manifest.features.includes("tickets")`; store обрабатывает `FeatureChanged` (счётчик `featureBump`), по нему вкладка перечитывает список/карточку.

## Готово, когда (DoD)

- ✅ У модуля с фичей `tickets` (infobrain) есть вкладка «Тикеты»; у остальных 7 — нет (скриншот, живой стенд с фикстурой `tickets-live`).
- ✅ Импорт сохранённого HTML Mantis создаёт `tickets/<id>/ticket.json` и строку в списке.
- ✅ Приёмка 6: «В буфер и в Claude» → буфер содержит заголовок с `id`/`summary`, путь к репозиторию и границу доверия; окно Claude поднято; запись в `runs` (интеграционный тест с `FakeOs`).
- ✅ Граница доверия неподделываема: nonce на запуск ≠ nonce превью; имя тега вырезается из текста тикета (канарейка `prompt_delimiter_injection`).
- ✅ `ClaudeSettings` видна по синтаксически валидному блоку `tickets` в манифесте.

## Тесты (зелёные)

- `pc-tickets` — 8 юнитов: `mantis` (parse_en/parse_ru/non_http), `prompts` (delimiter_injection/header_one_line/res_alias), `acceptance::acceptance6_handoff_gui_copies_prompt_and_records_run`, `acceptance::run_nonce_differs_from_preview`.
- `cargo test --workspace` — зелено: pc-contract 20, pc-core 28 (1 integration ignored), pc-tail 14, pc-tickets 8, Tauri-крейт 9.
- `gen:ipc` (55 типов, без изменений) + `tsc` — чисто; `vite build` — чисто; vitest 11 без регресса.

## Отклонения (записаны честно)

- **Импорт только из HTML**, не по URL: буква макета упоминает URL, но принятая архитектура (J21/J22) ограничивает импорт сохранённым HTML — прямого доступа к БД Mantis с машины нет. Диалог предлагает файл или вставку HTML.
- **Ссылка «открыть в Mantis ↗» не кликабельна**: полный URL тикета не хранится (храним только `source_host`), реконструкция URL — угадывание; показываем «источник: <host>». Локальные ссылки (результаты) кликабельны через `open_path`.
- **Скиллы — инфо-чипы**, не выбираются по одному: бэкенд всегда включает все скиллы из `pc-prompts.json` в промпт (родовое поведение), поэтому в UI они показаны как применяемые автоматически.
- Одна кнопка запуска вместо двух из макета (пресет + свободный промпт объединены в одно превью) — точно по спеке 3.3.
- Файловый транспорт по-прежнему отложен (см. шаги 2/4) — на тикеты не влияет: они читаются из файловой системы репозитория, независимо от транспорта агента.
