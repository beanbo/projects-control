# Шаг 0.5 — упаковка и спайки: отчёт

Сделано до кода ядра (§9.2 архитектуры). Цель — снять технические допущения по Windows и получить сборочный конвейер, где каждый следующий шаг проверяется установленной сборкой.

## Сделано

- **Workspace** `src-tauri/`: `pc-contract`, `pc-tail`, `pc-core`, `pc-tickets` + тонкий Tauri-crate. Профиль release — `panic = "unwind"` (§3.1).
- **Профили сборки** `profile.rs` (§3.13, ADR-23): таблица идентичностей dev/release (AUMID, CLSID активатора, ярлык, задача планировщика, каталог состояния, `userDataFolder` WebView2, заголовок окна, single-instance). `PC_PROFILE=dev|release` переопределяет. Тест «все поля dev ≠ release».
- **Безопасность окна**: CSP из §7 вместо `csp: null` (+ `devCsp` расширяет `connect-src` на dev-сервер, не выключая политику); `withGlobalTauri: false`, `freezePrototype: true`.
- **Инсталлятор** NSIS `currentUser` → `%LOCALAPPDATA%\Projects control`, ярлык в «Пуск». Собирается и ставится «тихо» (`/S`, код 0). Кириллица в пути репозитория сборке не помешала — `CARGO_TARGET_DIR` не понадобился.
- **Тосты** на собственном XML (`toast_xml.rs`) через `windows`-крейт (`toast.rs`), COM-активатор (`toast_activator.rs`, `#[implement(INotificationActivationCallback)]` на MTA-потоке), регистрация AUMID/CLSID/ярлыка по профилю (`aumid.rs`).
- **Автозапуск** `autostart.rs`: `ITaskService` через COM — создать / прочитать / удалить задачу профиля; XML с детьми `<Settings>` в порядке схемы (тест).
- **keyring** `pc-core::secrets`: `set`/`get`/`delete` на реальном Credential Manager; страховка D-5 (UTF-16LE → UTF-8) под unit-тестом.
- **ts-rs → TS**: `tools/gen-ipc.mjs` (`npm run gen:ipc`) — экспорт по трём крейтам в `src/bridge/ipc/`, индекс `ipc-types.ts`, `tsc --noEmit`. 26 типов.
- **Расширения mock** `tools/mock-agent.mjs` (`npm run mock`; `handoff/` не тронут): `/_mock/down|up|slow|hang|garbage|status|event`, `/_mock/stats|reset`, `MOCK_MODULES/STRICT/CONTRACT/TOKEN/PORT`. Поведение по умолчанию совпадает с `handoff/examples/mock-agent.mjs`.
- **Сид настроек** `tools/seed-dev-settings.ps1` (`npm run seed:dev`): `settings.json` профиля с путями к 8 манифестам из `handoff/examples/`.
- **CLI-ключи** `--set-token <id>` (stdin, `AttachConsole`, коды 0/2/3), `--autostart`, `--toast-activated`, `--spike <name>` (dev-инструмент проверки).

## Спайк тостов — шесть пунктов §3.10

| # | Проверка | Результат |
|---|---|---|
| 1 | Тост с именем и иконкой в dev и после установки | ✅ оба скриншота: «Projects control» / «Projects control (dev)» с иконкой |
| 2 | Клик по телу и по кнопке на экране | ✅ лог `toast.activated` с `Open{spike}` и `Act{spike,restart}` (путь 1, in-process) |
| 3 | Клик из Центра уведомлений через минуту | ⏳ ручной пункт шага 3/6 (путь платформы уведомлений; не автоматизируется здесь) |
| 4 | Клик при закрытом приложении → `--toast-activated` | ⚠️ см. ниже (частично) |
| 5 | Фикстура инъекции | ✅ unit `toast_xml_injection`: ровно 2 `<action>`, ни одного `activationType="protocol"`, экранирование `& < > " '` |
| 6 | Dev и установленная сборка одновременно | ✅ оба процесса в списке с разными заголовками; каждый показал свой тост; клик по тосту установленной вёл в установленную |

**Пункт 4 (COM при закрытом приложении).** Проверено:
- При **запущенном** приложении `CoCreateInstance(CLSID, CLSCTX_LOCAL_SERVER)` из отдельного процесса возвращает объект (`Ok`) — регистрация класса и путь активации верны; кросс-процессная активация работает.
- При **закрытом** приложении сырой `CoCreateInstance(LOCAL_SERVER)` по HKCU-`LocalServer32` даёт `REGDB_E_CLASSNOTREG`. Это ограничение ручного запуска сервера через SCM по HKCU-регистрации, а не пути, которым пользуется платформа уведомлений Windows (её проверка — ручной клик по тосту в Центре уведомлений, пункт 3).
- Страховка D-1 на месте: приложение при старте создаёт ярлык в «Пуске» с `System.AppUserModel.ID` и `System.AppUserModel.ToastActivatorCLSID` (проверено чтением свойств ярлыка). Полная активация закрытого приложения из Центра уведомлений остаётся ручным пунктом приёмки (шаг 3, чек-лист §8).

## Приложение D — статус допущений

| Допущение | Статус после спайка |
|---|---|
| D-1 регистрация в реестре достаточна для показа тоста и активации | Показ и in-process активация — **проверено**. Активация закрытого приложения через SCM `CoCreateInstance` — **CLASSNOTREG**; путь платформы уведомлений — ручной чек-лист шага 3; ярлык-страховка создаётся. |
| D-2 ОС даёт права переднего плана при активации | in-process `show_window` работает; из закрытого — вместе с пунктом 4 |
| D-3 запасной путь автозапуска `schtasks /XML` | не понадобился — COM `ITaskService` работает (создание/чтение/удаление) |
| D-4 COM-фабрику можно регистрировать после инициализации COM библиотекой | **проверено**: активатор на отдельном MTA-потоке, `startup.activator_registered` |
| D-5 keyring blob UTF-16LE/UTF-8 | **проверено** unit-тестом `decode_blob` + `keyring_roundtrip` |
| D-9 `WebviewWindowBuilder::data_directory` | **проверено**: каталоги `%LOCALAPPDATA%\ProjectsControl[-dev]\webview` созданы |
| D-10 single-instance по `identifier` профиля | **проверено**: dev и release живут одновременно; второй экземпляр того же профиля форвардит аргументы первому (`startup.second_instance`) |

## Тесты (все зелёные)

- `cargo test --workspace`: `profile` (идентичности, `PC_PROFILE`), `toast_xml` (инъекция, разбор args, управляющие символы), `toast_activator` (разбор GUID), `autostart` (порядок `<Settings>`), `secrets::decode_blob`, `Args::parse`, а также `pc-contract` (20 тестов: normalize, sanitize, manifest на фикстурах `examples/` + `broken/`, validate по общему файлу кейсов, time).
- `cargo test -p pc-core keyring_roundtrip -- --ignored`: реальный Credential Manager.
- `npm run gen:ipc`: 26 типов, индекс, `tsc --noEmit`.

## Что осталось ручным

- Пункты 3 и 4 спайка тостов (активация из Центра уведомлений и из закрытого приложения) — ручной чек-лист шага 3/6.
