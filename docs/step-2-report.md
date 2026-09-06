# Шаг 2 — страница модуля: отчёт

Вкладки Состояние / Переменные / События (спека 3.3), действия через jobs с подтверждением, хвост лога по байтам, метки правок.

## Сделано

**`pc-tail`** (хвост лога, §3.9): `read_tail`/`read_range` (Seek с конца, отброс неполной первой и последней строки, толерантность к усечению, share modes на Windows), `detect_encoding` (Undecided/Utf8/Cp1251 с отложенным закреплением), `parse_lines` (уровни, префикс времени, `filter_out` подстрокой, схлопывание смежных повторов с `×N`). Разреженный файл 1,5 ГБ: прочитано ≤ 64 КБ, < 50 мс.

**`pc-core`** — актор дополнен секциями `Events`/`Vars`/`Actions`/`Data`/`Log`/`Jobs`: каденции (`events` по «состоянию», `data` 300 с, лог только при открытой вкладке), прайм vars/actions/data/events после первого статуса, влитие агентских событий в кольцо по ключу без тостов, уборка осиротевших меток. Интерактив: `RunAction` (валидация confirmed для primary/danger, идемпотентность по running-job), `ApplyRestart` (primary + связанные метки), `PutVar` (валидация по типу в Rust, метка `restart_required`/`reload_required` в `edits.json`), `Reveal` (одноразовый ответ, `secrets.revealed` без значения), `VarCopy` (отказ секрету, буфер через `OsPort`), `LogTail`/`log_tick` (открытие + инкрементальный `LogAppend` с разрывом/ротацией), `DiscardEdits`. Jobs: поллинг `/jobs/<id>`, `timeout_sec + 10` → Timeout, 404 → Lost, Done → снятие связанных меток и опрос статуса. `edits.json` (`EditsStore`: set/remove/link_job/clear_linked/unlink_job). `SinkHolder` — общий держатель Sink для outbox и акторов (LogAppend). Транспорт HTTP: `put_var`/`reveal`/`run_action`/`job` (тело `vars`/reveal не в ошибках, §3.12).

**Tauri**: команды `log_tail`, `action_run`, `edits_apply_restart`, `var_put`, `var_reveal` (значение — одноразовым ответом), `var_copy`, `edits_discard`; `CommandError { code, text }`; клипборд в `OsAdapter` (arboard).

**TS**: `ModulePage` (шапка: статус 36 px, `status_detail`, «Сторож», блок действий 470 px с primary/secondary/danger, `restart_hint` моноширинным, строка результата job), вкладки с бейджами, `StateTab` (полоска здоровья с подписью, «Процессы и проверки», счётчики, `DataTable` «все (N)»), `VarsTab` (баннер режимов, «Часто меняют»/«Остальные», `VarRow`, инлайн-редактор с валидацией по типу, reveal 10 с, метка «изменено · перезапуск», «Перезапустить и применить»/«Отменить»), `EventsTab` (чипы Все/Ошибки/Сторож/Проект, лента, `LogConsole`: чипы файлов, фильтр все/WARN+/ERR, «ещё 64 КБ ↑», маркер пропуска, футер «N строк · хвост 64 КБ по байтам · кодировка · размер»), `ConfirmDialog` (520 px, красный акцент для danger). `log.ts` (окно append/prepend/reset/gap, LRU 2). `validation.ts` (те же кейсы, что Rust).

## Готово, когда (DoD)

- ✅ Страница модуля: три вкладки рендерят живые данные (скриншоты State/Vars/Events).
- ✅ Действие через `ConfirmDialog` → job → «Выполняется…» → результат (кнопка блокируется на время job).
- ✅ PUT hot-переменной `restart` → метка «изменено · перезапуск» → «Перезапустить и применить» → job → метка снята (приёмка 3, интеграционный тест).
- ✅ Вкладка «События»: консоль читает хвост, футер «размер 1400 МБ», прочитано ≤ 64 КБ (скриншот; приёмка 4 — pc-tail разреженный 1,5 ГБ < 50 мс + HTTP `log_tail` с размером 1,4 ГБ).
- ✅ Секрет раскрывается на 10 с; `var_copy` отказывает секрету.

## Тесты (зелёные)

- `pc-tail` 14: неполные строки, ровно/меньше 64 КБ, `before`, cp1251/utf8/undecided детект, `read_range` инкремент/разрыв/ротация, разреженный 1,5 ГБ < 50 мс.
- `pc-core` 15 unit (+ ранее) — без регресса.
- Интеграция (feature `integration`, mock, `-- --test-threads=1` из-за общего mock): `down_then_up_via_mock`, `acceptance3_hot_var_restart`, `acceptance4_log_tail_over_1gb`.
- `validation.ts` = `pc_contract::validate` на общем `validation-cases.json` (28 кейсов).
- `tsc --noEmit`, `gen:ipc` — чисто (55 типов).

## Отложено (честно)

- **Файловый транспорт** (`transport::file` полностью: `state.json`/`events.jsonl`/`commands\`/`results\` с TTL и `(action, blake3(args))`, DACL по положительному списку SID, `agent_dir_fix_acl`) — **не реализован**, остаётся заглушкой `Unsupported` со шага 1. Причина: ни один модуль `examples/` и mock не использует файловый транспорт, поэтому видимый DoD и приёмки 3–4 закрыты HTTP-путём и `pc-tail`. DACL — критичная по §7 часть, требует аккуратной работы с Win32 `GetNamedSecurityInfoW`; вынесена в отдельную задачу. Приёмка 4 в части «модуль с файловым транспортом» не покрыта (покрыта `pc-tail` на разреженном файле).
- **JoinSet на каждый запрос**: интерактивные операции сейчас выполняются в цикле актора инлайн (быстрые: PUT/POST/reveal/лог ≤ 64 КБ), пул `ui` отделяет их от фона на уровне семафора. Полная неблокирующая модель (§3.3) — задел.
- **VirtualList**: консоль и лента — обычный прокручиваемый список (хвост ≤ 64 КБ, сотни строк). Виртуализация — при необходимости на шаге 6.

## Заделы → шаг 3

`attn`/`received_ms`/`read_ms` считаются; `seen-events.json.last` пишется; `pending_intent` в `Snapshot` (None). Уведомления, тосты, трей, автозапуск — шаг 3.
