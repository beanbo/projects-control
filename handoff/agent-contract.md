# Projects control — контракт агента v1

Один проект = один модуль в Projects control. Чтобы приложение могло показывать проект и управлять им, проект (или рядом стоящий агент) обязан отдавать данные и принимать команды по этому контракту. Формат один для всех, реализация — любая.

## 1. Транспорт

Два способа, оба локальные, без авторизации извне (только 127.0.0.1):

**A. HTTP-агент (предпочтительно)** — `http://127.0.0.1:<port>/`
| Метод | Путь | Что |
|---|---|---|
| GET | `/status` | объект Status (п. 3) |
| GET | `/events?since=<iso>&limit=200` | массив Event (п. 4) |
| GET | `/log?file=<name>&bytes=65536` | хвост файла по байтам (п. 5) |
| GET | `/vars` | массив Var (п. 6) |
| PUT | `/vars/<name>` | `{ "value": "..." }` → `{ "applied": "live" \| "restart_required" }` |
| GET | `/actions` | массив Action (п. 7) |
| POST | `/actions/<id>` | запуск действия → `{ "job": "<id>" }` |
| GET | `/jobs/<id>` | `{ "state": "running" \| "done" \| "failed", "output": "..." }` |
| GET | `/data` | объект Data (п. 8): counters + table |

Заголовок `X-PC-Token: <секрет>` — если агент слушает не только на 127.0.0.1. Токен лежит в Credential Manager, ключ `ProjectsControl/<module_id>`.

**B. Файловый агент (если HTTP невозможен)** — каталог `%ProgramData%\ProjectsControl\<module_id>\`:
- `state.json` — { status, vars, actions, data } (п. 3, 6, 7, 8), агент перезаписывает атомарно (temp → rename) не реже своего `poll_sec`
- `events.jsonl` — по одному Event в строке, добавление в конец; ротация 5 МБ
- `commands\<uuid>.json` — Projects control пишет `{ "action": "<id>", "args": {} }`; агент выполняет, пишет `results\<uuid>.json` с `{ "state", "output" }` и удаляет команду
- лог-файлы читает сам Projects control по путям из `state.json.logs`

## 2. Манифест модуля — `pc-module.json`

Лежит в корне репозитория проекта. Projects control находит модули по списку путей в своих настройках.

```json
{
  "id": "print",
  "name": "Print Studio",
  "type": "Telegram-бот + мини-апп · print_cost_bot",
  "transport": { "kind": "http", "url": "http://127.0.0.1:8181" },
  "poll_sec": { "status": 30, "events": 60, "data": 300 },
  "logs": [
    { "name": "bot.log", "path": "C:\\Main\\Drive\\print_cost_bot\\data\\log\\bot.log", "filter_out": ["GET /health"] },
    { "name": "watchdog.log", "path": "C:\\Main\\Drive\\print_cost_bot\\data\\log\\watchdog.log" }
  ],
  "tickets": null
}
```

`id` — латиница, стабильный; `type` — одна строка для подписи; `tickets` — только у модулей с локальной копией Mantis (п. 9).

## 3. Status

```json
{
  "ts": "2026-09-05T12:41:00+03:00",
  "status": "ok",
  "status_text": "В сети",
  "status_detail": "/health ok · polling жив · 0 рестартов за 24 ч",
  "guard": { "mode": "watchdog.py", "text": "/health каждые 30 с · 0 рестартов за 24 ч" },
  "uptime_sec": 240000,
  "restarts_24h": 0,
  "last_restart": { "ts": "2026-09-02T11:24:00+03:00", "by": "watchdog", "reason": "петля ×7" },
  "restart_hint": "restart_bot.ps1 → ждём ok на /health до 70 с · мини-апп недоступен ~20 с",
  "health_24h": "gggggggggggggggggggggggg",
  "procs": [
    { "name": "/health · 127.0.0.1:8081", "detail": "ok · ответ 12 мс · опрос 30 с", "state": "жив", "level": "ok" }
  ]
}
```

**status — пять уровней, ровно эти:**
| Значение | Смысл | Правило |
|---|---|---|
| `err` | сбой | процесс мёртв, связи нет, основная функция не работает |
| `degraded` | деградация | работает, но известная проблема подтверждена (бэкап падает, память 88 %, сущность unavailable) |
| `suspect` | подозрение | данные противоречивы или отсутствуют (лог молчит дольше интервала джобов, heartbeat нет) |
| `ok` | в сети | всё проверено и в норме |
| `idle` | остановлен | процесса нет по решению оператора; без сторожа |

`status_text` — человеческая фраза ≤ 3 слов («Нет связи с Telegram», «Работает с проблемами»). `status_detail` — техническая причина одной строкой. Техдетали в `status_text` запрещены.

`health_24h` — 24 символа, один на час, старший слева: `g` ok · `o` degraded · `y` suspect · `r` err · `.` idle/нет данных. Агент ведёт сам, по своим проверкам; если не ведёт — поле `null`, приложение полоску не рисует.

`procs[].level` — тот же набор из пяти значений.

## 4. Event

```json
{ "ts": "2026-09-05T12:40:12+03:00", "level": "ok", "kind": "biz", "src": "deskevents", "text": "Заказ #148 принят, файл сохранён (STL, 42 г)", "dedupe": "order:148" }
```

- `level`: `ok` · `warn` · `err`
- `kind`: `guard` (сторож, рестарты) · `err` (ошибки) · `biz` (события проекта: заказ, заявка, тикет) · `sys` (бэкап, обновление, обслуживание)
- `src` — файл/подсистема одним словом
- `dedupe` — необязательный ключ; повторы с одним ключом схлопываются в одну строку с счётчиком («связи нет» ×620)

Уведомление Windows приложение показывает только на событие, которого раньше не видело (по `ts`+`dedupe`), и только если его тип включён в настройках. При запуске приложения тостов нет.

## 5. Log tail

`GET /log?file=bot.log&bytes=65536` → `{ "file": "...", "size": 1468006400, "offset": 1467940864, "text": "..." }`.
Читать через Seek с конца, **никогда весь файл** (syslog INFOBRAIN 1,4 ГБ). Первая неполная строка отбрасывается. `filter_out` из манифеста применяется агентом. «Ещё 64 КБ ↑» — повторный запрос с `before=<offset>`.

## 6. Var

```json
{
  "name": "INVITE_LINK",
  "value": "https://t.me/+kQ3fH0…",
  "secret": false,
  "source": ".env",
  "apply": "live",
  "hot": true,
  "type": "url",
  "flag": "меняют при смене входа снаружи",
  "writable": true
}
```

- `apply`: `live` (сразу) · `restart` (после перезапуска) · `reload` (перезагрузка интеграции) · `manual` (только руками на сервере) · `locked` (не менять)
- `secret: true` — агент отдаёт `value: null`; `GET /vars/<name>/reveal` возвращает значение один раз, приложение показывает 10 с и не кэширует
- `hot: true` — группа «Часто меняют» (обычно 2–5 переменных на модуль)
- `type`: `string` · `int` · `bool` · `url` · `chat_id` · `path` · `enum:a|b|c` — приложение валидирует до отправки
- `writable: false` для `manual`/`locked`; PUT возвращает 405

PUT c `apply: restart` агент сохраняет в источник и отвечает `restart_required`; приложение показывает «изменено · перезапуск» и кнопку «Перезапустить и применить».

## 7. Action

```json
{ "id": "restart", "label": "Перезапустить", "kind": "primary", "confirm": { "body": "restart_bot.ps1: мини-апп недоступен ~20 с", "verb": "Перезапустить" }, "timeout_sec": 90 }
```

- `kind`: `primary` (одна на модуль, первая) · `default` · `danger`
- `confirm` обязателен для `primary` и `danger`; `body` — последствия, не описание команды
- POST запускает job; агент обязан быть идемпотентным к повторному POST во время `running`
- Стандартные id, если применимо: `restart`, `stop`, `start`, `logs`, `update`, `backup`

## 8. Data (специфика модуля)

```json
{
  "counters": [ { "label": "Новые заказы", "value": "2", "sub": "hub.new_orders · 15 с", "level": "ok" } ],
  "table": {
    "title": "error_log · отпечатки за сутки",
    "columns": ["Отпечаток", "Источник", "Повторы", "Первый", "Последний"],
    "rows": [[ "TelegramNetworkError…", { "t": "tg", "mono": true }, "3", "09:12", "09:14" ]]
  }
}
```

3–7 счётчиков (`level` необязателен), одна таблица ≤ 50 строк. Ячейка — строка или `{ t, level?, mono?, bar? (0–100) }`. Больше одной таблицы — не надо; детали живут в проекте.

## 9. Tickets (только модули с Mantis)

В манифесте: `"tickets": { "dir": "tickets", "results_dir": "Work results", "repo": "C:\\Main\\Projects\\INFOBRAIN\\ROAMit", "prompts": "pc-prompts.json" }`.
`tickets/<id>/ticket.json` — схема mantis_bug_table: id, summary, status, handler, reporter, category, priority, severity, submitted, updated, description, bugnotes[], attachments[]. Локальный статус — `tickets/<id>/local.json`: `{ "state": "queued|understanding|plan|implementing|review|delivered", "branch", "runs": [] }`.
Запуск Claude — режим GUI: приложение копирует промпт в буфер, поднимает окно Claude Desktop (по имени окна / ярлык «Claude (VPN)») и пишет в `runs` запись «передано». Режим `claude -p` — запасной, с job по п. 7.

## 10. Минимум для подключения

Модуль появляется в приложении, если агент отдаёт хотя бы `/status` с `status` и `status_text` и манифест лежит в репозитории. Остальное добавляется по мере готовности; пустые разделы приложение скрывает. Приоритет реализации: status → actions.restart → events → log → vars → data.

## 11. Что запрещено

- значения секретов в `/status`, `/events`, логах агента
- чтение файлов логов целиком
- `status: ok` без реальной проверки (наличие процесса ≠ жив — урок бота паркинга)
- действия без `confirm` для `danger`
- блокирующие операции в `/status` дольше 2 с — проверки кэшируются агентом
