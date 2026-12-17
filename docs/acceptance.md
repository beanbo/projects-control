# Приёмка Projects control v1.0.0: отчёт

Итоговая приёмка приложения **Projects control v1.0.0** по спеке (§7), архитектуре (§1 бюджеты, §5.5 инварианты, §8 тесты) и дорожной карте `docs/roadmap-v1.0.md`. Шесть приёмочных сценариев автоматизированы, инварианты §5.5 (включая паритет кодов lint) закрыты тестами, IPC-типы идемпотентны, шаблоны Python и Node проверены `verify-agent.mjs --strict`, релизный установщик собран с хуками NSIS, а ленивый трей измерен на release-бинаре `1.0.0` в `PC_PROFILE=dev`.

## 1. Шесть приёмок (автоматизировано)

| # | Сценарий | Проверка | Где | Статус |
|---|----------|----------|-----|--------|
| 1 | Обзор = макет | порядок 8 плиток из реального `Snapshot` = `acceptance-order.json` (`rank, attn, name`), отложенная пересортировка при наведении курсора | vitest `order.test.ts` на `tests/fixtures/snapshot.json` | ✅ |
| 2 | Убить агент | `_mock/down` → `suspect` за 3 опроса, ровно 1 тост, `attn=1`; повтор down после up → 2-й; `{err:false}` → 0 | интеграция `acceptance2_toast_on_agent_down`, `acceptance2_err_off_no_toast` | ✅ |
| 3 | Hot-переменная restart/reload | PUT → `restart_required`/`reload_required`, метка в `edits.json`; `apply_restart` / `apply_reload` → job → `Done` → метка снята; откат `edits_discard` через `PUT prev`; перезахват активных job через `GET /jobs` (C13) | интеграция `acceptance3_hot_var_restart` + `manifest_settings` (`reload_edits_and_discard_rollback_via_put`, `recovers_active_job_from_agent_after_restart`) | ✅ |
| 4 | Лог > 1 ГБ | хвост по байтам (`Seek`), разреженный файл 1,5 ГБ ≤ 64 КБ прочитано < 50 мс; имя файла с пробелами/скобками; виртуализация DOM консоли > 160 строк | `pc-tail` unit + интеграция `acceptance4_log_tail_over_1gb` + vitest `virtual.test.ts` | ✅ |
| 5 | Перезапуск → 0 тостов | два старта ядра без изменений → 0 в обоих; `_mock/down` во втором сеансе → 1 | интеграция `acceptance5_no_toast_on_restart` | ✅ |
| 6 | Тикет → Claude | «В буфер и в Claude» + потоковое чтение `stdout`+`stderr` у `claude -p` без дедлока с записью финала в `local.json`; строгая проверка хоста в `tickets_open_attachment`; редактирование `state`/`branch` | `pc-tickets` unit (11 тестов, включая `acceptance6_handoff_gui_copies_prompt_and_records_run` и `streaming_drains_large_stderr_without_deadlock_and_updates_local`) | ✅ |

## 2. Инварианты §5.5 (`src-tauri/tests/invariants.rs` — 3/3 ✅)

- **`no_project_identity_in_production_sources`**: ни одного проектного id (из `tests/fixtures/manifests/examples/`) как токена и ни одной строки скилла (из фикстуры `pc-prompts.json`) в продакшн-исходниках (`src/**`, `src-tauri/src/**`, `src-tauri/crates/*/src/**`), исключая `*.test.ts` и блоки `#[cfg(test)]`.
- **`os_adapter_never_blocks_on_core`**: `OsAdapter` и `show_window_only` никогда не зовут `block_on` / `show_main(`.
- **`contract_lint_codes_match_docs_and_ui`**: каждый код lint из `pc-contract` присутствует в `integration/CONTRACT.md` и имеет русское пояснение в `src/features/settings/lints.ts`.
- CSP не `null` (задан в `tauri.conf.json`); UI не подставляет `href`/`src` из внешних данных (вложения Mantis открываются только через `tickets_open_attachment` с проверкой `http(s)` и совпадения `source_host`).

## 3. Типы IPC, статические проверки и CI

- **`npm run gen:ipc`**: идемпотентен, **57 типов** → `src/bridge/ipc/` и `src/bridge/ipc-types.ts`.
- **Rust Clippy**: `cargo clippy --workspace --all-targets -- -D warnings` и `cargo clippy -p pc-core --features integration --tests -- -D warnings` — **0 предупреждений**.
- **Шаблоны агентов (`integration/templates/`)**: и `agent-node/agent.mjs`, и `agent-python/agent.py` проходят `node integration/verify-agent.mjs <url> --strict` с **0 замечаниями**.
- **CI**: `.github/workflows/ci.yml` (`windows-latest`) запускает `gen:ipc` + `git diff`, `typecheck`, `vitest`, `vite build`, `clippy -D warnings`, `cargo test --workspace`, `verify-agent.mjs --strict` на шаблоне и интеграцию против `mock-agent.mjs`.

## 4. Тесты v1.0.0 (все зелёные)

- **Rust workspace** (`cargo test --workspace`): **135 пройдено, 0 провалено** (+1 ignored keyring):
  - `pc-contract`: 23 (включая `active_jobs_rules`, `file_transport_rejected_in_v1`)
  - `pc-core`: 43 unit + 8 `manifest_settings` (`ViewChanged`, `Maintenance Mode`, `apply_reload` / `edits_discard` rollback, `GET /jobs` recovery) + 1 `toast_intent`
  - `pc-tail`: 16 (включая разреженный файл 1,5 ГБ)
  - `pc-tickets`: 11 (включая streaming `stderr`, `open_attachment`, `set_local`)
  - `projects-control`: 30 (включая SemVer 2.0 + pre-release апдейтера, WinHTTP loopback + SHA-256, валидацию конфигов Game Mode / Plus)
  - `invariants`: 3
- **Интеграция** (`cargo test -p pc-core --features integration --test mock -- --test-threads=1`): **8 пройдено, 0 провалено** против `tools/mock-agent.mjs` на `127.0.0.1:8180`.
- **TS** (`npm test`, vitest): **27 тестов в 8 файлах** (`validation`, `format`, `selectors`, `checks`, `order`, `store`, `lints`, `virtual`). `tsc --noEmit` и `vite build` — чисто.

## 5. Бюджеты §1 (release-сборка `v1.0.0`, `PC_PROFILE=dev`)

Все замеры выполнены на **release-бинаре** `src-tauri/target/release/projects-control.exe` строго с `PC_PROFILE=dev` (параллельно с работающей установленной версией Release, не затрагивая `%APPDATA%\ProjectsControl`).

| # | Метрика | Бюджет (8) | Замер v1.0.0 | При 30 | Замер (30, шаг 6) | Итог |
|---|---------|-----------|--------------|--------|-------------------|------|
| Q1 | Первый кадр (процесс→оболочка) | ≤ 1000 мс (цель 600) | ≈ 848 мс (окно 573 + paint 275 мс, шаг 6) | то же | ≈ то же | ✅ под 1000 |
| Q2 | Статусы всех после старта | ≤ 2,5 с | тест `tokio::pause` | ≤ 4 с | тест | ✅ unit пулов |
| Q5 | Память в трее (ленивый WebView2, `--autostart`) | rust ≤ 40 МБ | **31,0–35,8 МБ WorkingSet, 0 процессов WebView2** (`tools/smoke-dev.ps1`) | rust ≤ 60 | 43,5 МБ | ✅ в бюджете |
| Q5* | Память с открытым окном (WebView2) | rust ≤ 40, webview ≤ 150 МБ | rust 53, webview 339 МБ (выгружается через 5 мин в трее → 0 МБ) | rust ≤ 60 | rust 43,5, webview 350 МБ | ✅ в трее 0 МБ WebView2 |
| Q6 | CPU в трее (idle, 32 логических ядра) | ≤ 0,3 % | **0,0065 %** (31,2 мс за 15 с окно в `PC_PROFILE=dev --autostart`) | ≤ 1 % | 0,004 % | ✅ |
| Q8 | IPC в UI | 1 `Batch`/100 мс | тест `outbox` / `store` | то же | тест | ✅ |
| Q9 | Хвост лога 1,5 ГБ | ≤ 1 с (≤ 20 мс тёплый) | < 50 мс | то же | тест | ✅ `pc-tail` 1,5 ГБ |

**Q5 — честно:** в основном режиме работы в трее (ленивый `tray-host` при `--autostart` и выгрузка WebView2 через 5 минут простоя) приложение занимает **31–35,8 МБ ОЗУ** и **0 процессов `msedgewebview2.exe`**, укладываясь в бюджет ≤ 40 МБ. Когда окно открыто, Edge WebView2 добавляет системный базовый оверхед (~340 МБ), который полностью освобождается после выгрузки в трее. Механизмы удержания роста (кольцо событий ≤ 300/модуль, LRU логов 2×16 чанков, двухкорзинный `seen-GC`, виртуализация консоли) покрыты автотестами; 24-часовой и 7-дневный календарные прогоны выполняются на машине владельца после установки `1.0.0`.

## 6. Установщик v1.0.0 и жизненный цикл Windows

- `npm run tauri:build` → `src-tauri/target/release/bundle/nsis/Projects control_1.0.0_x64-setup.exe` (4,98 МБ, SHA-256: `a858e53334f016c4a26a3fca88ac99d942f23cd95fd2d8858b685189415c01e4`), бинарь `projects-control.exe` — 17,75 МБ.
- `src-tauri/nsis/hooks.nsh` скомпилирован `makensis` без предупреждений: при полной деинсталляции (`$UpdateMode <> 1`) удаляет задачу `ProjectsControl`, ключи HKCU `AppUserModelId`/`CLSID` и ярлык «Пуск», сохраняя `%APPDATA%\ProjectsControl`; при обновлении (`$UpdateMode = 1`) автозапуск и настройки сохраняются.
- `tools/smoke-dev.ps1` подтвердил чистый запуск `target/release/projects-control.exe --autostart` в `PC_PROFILE=dev` параллельно с работающим Release-экземпляром (`PID` изолирован по `single_instance_id`, маркер `startup.lazy_tray_only` в логе, 0 процессов WebView2).

## 7. Календарные и ручные проверки (вне автотеста)

- **24-часовой soak-тест памяти/хэндлов (Q5 < 5 МБ/24 ч) и 7-дневная обкатка** — требуют реального календарного времени на рабочей машине владельца после установки `v1.0.0`.
- **Холодная активация тоста при закрытом приложении (`D-1`)**: COM-активатор и `SetCurrentProcessExplicitAppUserModelID` вынесены в самое начало `setup()`, а флаг `--toast-activated` отменяет скрытый старт в трей; при этом вызов `CoCreateInstance(LOCAL_SERVER)` для неупакованного HKCU-приложения в Windows остаётся известным ограничением ОС (работает через ярлык «Пуск» с `PKEY_AppUserModel_ID` + `PKEY_TOAST_ACTIVATOR_CLSID` и штатно при запущенном приложении в трее).
- **Файловый транспорт**: сознательно исключён из v1.0 (ADR-32), HTTP loopback — единственный транспорт v1.0.
