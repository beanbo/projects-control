# Projects control

Пульт управления проектами (Windows 11). Tauri 2 + React 18 + TypeScript + Vite. Контракт агентов v1.0 и инструменты интеграции — в `integration/` (`integration/CONTRACT.md`, `integration/verify-agent.mjs`, шаблоны Python/Node).

## Запуск в разработке

```
npm install
npm run seed:dev        # settings.json dev-профиля с путями к 8 манифестам examples/ (иначе Обзор пуст)
npm run mock            # mock-агент: http://127.0.0.1:8180/<id>/status (MOCK_MODULES=30, MOCK_STRICT=1, MOCK_TOKEN=… — расширения)
npm run tauri:dev       # окно dev-профиля (tauri.dev.conf.json; первая сборка Rust — несколько минут)
```

Dev-сборка (`Projects control (dev)`) и установленная (`Projects control`) используют раздельные идентичности ОС (AUMID, CLSID, ярлык, задача планировщика, каталоги) и работают одновременно.

## Сборка и установка

```
npm run tauri:build     # release + NSIS-инсталлятор в src-tauri/target/release/bundle/nsis/
npm run install:local   # тесты → release-сборка → остановка запущенного → тихая установка → запуск --autostart
npm run release:publish # тесты → release-сборка → SHA-256 → тег и публикация в GitHub Releases
```

Автообновление через GitHub Releases (`beanbo/projects-control`) работает через нативный WinHTTP (системный TLS и авто-прокси, без телеметрии), проверяет SHA-256 перед запуском NSIS `/S` и управляется из Настроек («Обновления»).

Игровой режим и Игровой режим+ доступны из трея и карточки Обзора в установленной сборке.
Локальные цели задаются файлами `%APPDATA%\ProjectsControl\game-mode-targets.json`
([стандартный](integration/game-mode-targets.json)) и `game-mode-plus-targets.json`
([расширенный](integration/game-mode-plus-targets.json)).
На время переключения и работы игрового режима ядро автоматически приостанавливает опрос модулей.

Инсталлятор ставит в `%LOCALAPPDATA%\Projects control`, ярлык — в «Пуск» с AUMID и ToastActivatorCLSID. При полной деинсталляции NSIS-хук (`src-tauri/nsis/hooks.nsh`) удаляет задачу автозапуска, HKCU-ключи и ярлык, сохраняя `%APPDATA%\ProjectsControl`.

## Ключевые возможности v1.0

- **Обзор и мониторинг**: 5-уровневый статус, отложенная пересортировка под курсором, баннер паузы (`Maintenance Mode`), инспектор контракта с пояснением всех 45 кодов замечаний, удаление/замена токенов и диагностическая сводка без секретов.
- **Логи и данные**: виртуализованная консоль логов (> 160 строк), живой поиск (`Ctrl+F`), копирование, открытие файла в Проводнике, таблица `/data` с фильтром и копированием ячеек.
- **Переменные и действия**: раздельные `reload` и `restart` потоки, реальный откат `PUT prev` при отмене правок, перезахват активных заданий `GET /jobs` после перезапуска пульта.
- **Тикеты**: импорт Mantis HTML, безопасное открытие вложений, редактирование статуса/ветки, автообновление списка по изменениям на диске, потоковый вывод `claude -p` (`stdout` + `stderr`) без зависаний.
- **Клавиатура**: `Esc`, `Alt+←`, `F5`/`Ctrl+R`, `Ctrl+F`, focus trap и безопасный автофокус в диалогах подтверждения.

## Тесты и типы

```
npm run gen:ipc         # генерация TS-типов IPC из Rust (ts-rs) → src/bridge/ipc/, tsc --noEmit
npm run typecheck
npm test                # vitest (со шага 1)
```

Rust: `cd src-tauri && cargo test --workspace` и `cargo clippy --workspace --all-targets -- -D warnings`. Smoke-проверка release-бинаря в dev-профиле: `tools/smoke-dev.ps1`. Токен из скрипта: см. `integration/CONTRACT.md` и `--set-token <id>` (stdin, коды 0/2/3).

## Структура

```
src/app/         маршруты и store (zustand: modules · notifications · settings · ui)
src/bridge/      core.ts (подписка на поток), commands.ts, ipc/ (генерируется ts-rs)
src/components/  Shell, TitleBar, Sidebar, …
src/features/    modules · notifications · settings · tickets
src/lib/         format.ts (склонения, время), texts.ts, validation.ts, health.ts
src/styles/      tokens.css (design-tokens.md), base.css
src-tauri/
  crates/        pc-contract · pc-tail · pc-core · pc-tickets (ядро без Tauri)
  src/           profile.rs · app.rs · os/ (тосты, активатор, AUMID, планировщик) · commands/
tools/           gen-ipc.mjs · mock-agent.mjs · seed-dev-settings.ps1
tests/fixtures/  manifests/ · validation-cases.json · …
```

## Архитектура и план

- Принятый документ — `docs/architecture/architecture.md` (v4; план по шагам — §9.2, инварианты — §5.5). След ревью — `docs/architecture/README.md`.
- План сборки по шагам — `docs/plan.md`. Отчёт по шагу 0.5 — `docs/step-0.5-report.md`.
