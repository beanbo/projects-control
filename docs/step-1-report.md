# Шаг 1 — манифесты, `/status`, Обзор, сайдбар, шина событий: отчёт

Ядро опрашивает агентов и шлёт UI поток `CoreMessage`; UI рисует Обзор и сайдбар (спека 3.1–3.2). Шина событий и модель секций — сразу в финальном виде.

## Сделано

**Rust — `pc-contract`** (перенесено из 0.5 и дополнено): `raw`/`model` типы всего контракта, `normalize` (ACL, единственная точка разбора чужого JSON, под `catch_unwind`), `sanitize_text` (лимиты, границы символов), `lint` (`PLACEHOLDERS`, `dedupe_reserved`, `sample` только для дискриминаторов, для `vars` — никогда), `validate` (по общему `validation-cases.json`), `time` (RFC 3339 с любым смещением), `manifest` (фатальные `id`/`name`/`transport`/loopback/`..` vs локальные lint'ы по одному; `FeatureDecl` для родовой проверки путей).

**Rust — `pc-core`**: `ViewStore` (три писателя, три поля, `override_status`), `ModuleActor` (опрос `PollSection::Status`, breaker, каналы `link`/`status`, синтетические события в кольцо), `Registry`/оркестратор (`JoinSet`, супервизия: паника → перезапуск, ≥ 3 за 10 мин → остановка до рескана; сторож живости → `override` suspect; пробуждение → `Resumed`), `manifests` (скан, дубли без учёта регистра, защита 120 с «временно нечитаем ≠ удалён», дифф по `PartialEq`), `pools` (bg/ui/slow, `MAX_IDLE_PER_HOST = 12`, Ui с дедлайном), `io` (дорожки + поток `store`), `breaker`, `transport::http` (`no_proxy`, пул, `compat` по `X-PC-Contract`, коды 404/401/405/5xx, тело > 1 МБ → Decode) + `file` заглушка `Unsupported`, `outbox` (единственное сравнение с `last_sent`, один `Batch` на flush, трей по отправленному), `Repository<T>` (atomic temp→rename на потоке `store`, схема, бэкап), `settings.json` (rev в памяти), `seen-events.json` (`last`, `read_ms`).

**Tauri**: `ChannelSink` (`seq` под замком, `{seq, type, …}`), `OsAdapter`, команды `core_subscribe`/`ui_ready`/`ui_view_changed`/`manifests_rescan`/`module_refresh`/`notif_mark_read`, запуск ядра со своим tokio-runtime.

**TS**: `bridge/core.ts` (подписка + dev-фикстура), `bridge/commands.ts`, генерируемые типы `ipc/*` (51), `order.ts` (единственная сортировка), `store.ts` (`applyCoreMessage`: Batch → один `set`, референс-стабильность секций, разрыв `seq` → resubscribe), `OverviewPage` (`Summary`, `Legend`, `Tile`), `Sidebar` (сторож, точки, мини-полоски), `texts.ts`, `health.ts`.

**Инструменты**: `tools/gen-ipc.mjs` (26→51 типов), `--spike snapshot` (захват реального `Snapshot` в `tests/fixtures/snapshot.json`).

## Готово, когда (DoD)

- ✅ `npm run mock` + `npm run tauri:dev`: Обзор с 8 плитками в порядке `parking, opentodo, ha, cherry, print, umedia, vpn, infobrain` (скриншот), сводка «8 модулей · 2 сбоя · 2 с проблемами · 3 в порядке · 1 остановлен», легенда, сайдбар с точками и мини-полосками.
- ✅ `/_mock/down/print` → через 3 опроса плитка `suspect` «Агент не отвечает» (скриншот; сводка и сайдбар пересчитались). `/_mock/up` → возврат к `ok`.
- ✅ Первый кадр 289 мс (бюджет Q1 — ≤ 1000 мс).
- ⏳ `MOCK_MODULES=30 → статусы ≤ 8 с` — измеряется на шаге 6; проектно обеспечено пулами (тест `pools`, FIFO без дедлайна) — `tokio` не блокируется зависшими агентами.

## Приёмка 1 и 2

- **Приёмка 1** (Обзор = макет по составу и порядку): vitest `order.ts` на реальном `snapshot.json` против `acceptance-order.json` — `Intl.Collator('ru')` даёт ровно ожидаемый порядок; ранги не убывают. Зелёный.
- **Приёмка 2** (убить агент → suspect за 3 опроса): интеграционный `cargo test -p pc-core --features integration` против mock (`_mock/down` → форс 3 опросов → `suspect` «Агент не отвечает» → `up` → `ok`). Зелёный. Живая проверка — скриншот.

## Тесты (все зелёные)

- Rust `cargo test --workspace`: 15 в `pc-core` (breaker, pools на `tokio::time::pause`, repo atomic/corrupt/schema, store-thread, outbox `section_roundtrip`/override/только-изменённое, decode_blob) + 20 в `pc-contract` (normalize на mock-стиле и «мусоре», sanitize, manifest на `examples/` + `broken/`, validate, time) + Tauri-crate (profile, toast_xml инъекция, автозапуск, args). Плюс интеграция с mock (feature `integration`).
- TS `vitest`: 11 (order приёмка 1 + sorting-cases + стабильная ссылка; applyCoreMessage Batch/референсы/разрыв seq/remove; format).
- `npm run gen:ipc` + `tsc --noEmit`: чисто.
- grep-инвариант §5.5: проектных id нет в продакшн-исходниках (совпадения только в `.test.ts` и `#[cfg(test)]`; на шаге 6 grep исключит `*.test.ts`). `csp: null` отсутствует.

## Заделы (потребитель — следующий шаг)

`SectionMask` со всеми битами; файловый транспорт — `Unsupported` через фабрику (→ 2); `pending_intent: None` в `Snapshot` (→ 3); `FeatureHook` — trait, пустой список (→ 5); `seen-events.json` с `last`/`read_ms` (→ 3).

## Замечено

WebView2 в dev впадает в сбой (чёрный экран, HRESULT 0x8007139F) после многих HMR/пересборок подряд; лечится перезапуском `tauri:dev`. На установленную сборку не влияет.
