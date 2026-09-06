// Один объект = один модуль (проект). Снимок состояния на 05.09.2026 по брифам из uploads/*.md.
// Поля: status ok|degraded|suspect|err|idle (degraded — работает с известной проблемой, suspect — данных нет/подозрение) · bars — 24 символа здоровья по часам (g/y/r/.) · apply: restart|live|reload|manual|locked
// statusText — человеческий статус, statusDetail — техническая причина строкой ниже · vars[].hot=true — часто меняют · log.tail — как читать хвост
// Ячейка таблицы: строка или {t, s?, bar?, mono?}. Событие: kind guard|err|biz|sys.
export const MODULES = [
{
id:'print', name:'Print Studio', short:'3D', typeLabel:'Telegram-бот + мини-апп · print_cost_bot',
status:'ok', statusText:'В сети', statusDetail:'/health ok · polling жив · 0 рестартов за 24 ч',
guardMode:'watchdog.py', guard:'/health каждые 30 с · 0 рестартов за 24 ч · сторож общий с parking_bot',
uptime:'2д 19ч', restarts:'0', lastRestart:'02.09 11:24 · сторож, петля ×7', last:'12:40 · Заказ #148 принят',
restartHint:'restart_bot.ps1 → ждём ok на /health до 70 с · мини-апп недоступен ~20 с · рестарт 30–90 с',
bars:'gggggggggggggggggggggggg',
actions:[
 {label:'Перезапустить', kind:'primary', confirm:{body:'restart_bot.ps1: мини-апп недоступен ~20 с, клиенты в мини-аппе увидят ошибку. Ждём ok на /health до 70 с.', verb:'Перезапустить'}},
 {label:'Остановить', kind:'danger', confirm:{body:'restart_bot.ps1 -NoStart остановит бота и сторожа. Сторож общий с parking_bot — присмотр снимется и с него.', verb:'Остановить'}},
 {label:'Обновить из git', kind:'default', confirm:{body:'ff-merge + pip, процесс выйдет сам; сторож поднимет за ≤ 1,5 мин. Канал stable, ревизия d9c65b6 → origin/master.', verb:'Обновить'}},
 {label:'Бэкап сейчас', kind:'default'},
 {label:'Канал: stable → test', kind:'danger', confirm:{body:'Один токен = один экземпляр: test запустится ВМЕСТО боевого бота. Клиенты увидят тестовый код.', verb:'Переключить'}}
],
procs:[
 {name:'/health · 127.0.0.1:8081', detail:'ok · ответ 12 мс · опрос 30 с · pid из data/bot.pid', state:'жив', s:'ok'},
 {name:'Сторож pcb_watchdog', detail:'задача Ready · триггеры: вход + каждые 10 мин · funnel_health 120 с', state:'следит', s:'ok'},
 {name:'Polling Telegram', detail:'последний апдейт 12:39 · getUpdates ok · /health этого не видит', state:'жив', s:'ok'},
 {name:'Tailscale Funnel', detail:'*.ts.net → 127.0.0.1:8081 · TCP 443 ok · cloudflared не поднят', state:'открыт', s:'ok'},
 {name:'Канал / ревизия', detail:'stable · d9c65b6 · behind 0 · лицензия dev · selfupdate notify', state:'stable', s:'idle'},
 {name:'Принтер Elegoo CC2', detail:'MQTT :1883 · печатает 62 % · 214 / 60 °C · снимок 4 с', state:'печатает', s:'ok'},
 {name:'Ресурсы', detail:'бот 1,9 ГБ · воркеры 0,6 ГБ · диск 212 ГБ свободно · GPU простой', state:'норма', s:'ok'}
],
counters:[
 {label:'Новые заказы', value:'2', sub:'hub.new_orders · 15 с'},
 {label:'Ждут цены', value:'1', sub:'pending_price'},
 {label:'Очередь печати', value:'3', sub:'in_progress'},
 {label:'Непрочитанные', value:'4', sub:'сообщения клиентов'},
 {label:'Новые ошибки', value:'1', sub:'error_log за сутки', s:'warn'},
 {label:'Бэкап', value:'05:00 ✓', sub:'7,1 МБ · Drive 120/120'}
],
table:{title:'error_log · отпечатки за сутки', grid:'2.2fr 90px 80px 90px 90px 110px', cols:['Отпечаток','Источник','Повторы','Первый','Последний',''], rows:[
 ['TelegramNetworkError: Failed to fetch updates', {t:'tg',mono:true}, {t:'3',mono:true}, '09:12', '09:14', {t:'просмотрено',s:'ok'}],
 ['OSError 10048: порт 8081 занят (дубликат)', {t:'log',mono:true}, {t:'1',mono:true}, '02.09', '02.09', {t:'отметить',s:'ok'}],
 ['MakerWorld 418 anti-bot, кулдаун 90 мин', {t:'web',mono:true}, {t:'9',mono:true}, 'вчера', '11:40', {t:'отметить',s:'ok'}]
]},
vars:[
 {k:'BOT_TOKEN', v:'', secret:true, apply:'restart', src:'.env'},
 {k:'ADMIN_IDS', v:'2 значения', apply:'restart', src:'.env'},
 {k:'WEBAPP_PUBLIC_URL', v:'https://ksa.tail7a8b52.ts.net', apply:'restart', src:'.env', hot:true, flag:'меняют при смене входа снаружи · кнопка ☰ переставляется'},
 {k:'WEBAPP_PORT', v:'8081', apply:'restart', src:'.env'},
 {k:'ELEGOO_PRINTER_IP', v:'192.168.31.140', apply:'restart', src:'.env', flag:'карточки принтеров в БД — на лету'},
 {k:'ELEGOO_ACCESS_CODE', v:'', secret:true, apply:'restart', src:'.env'},
 {k:'DATA_DIR', v:'C:\\Main\\Drive\\print_cost_bot\\data', apply:'restart', src:'.env · сторож · задача бэкапа'},
 {k:'BOT_DB_BACKUP_DIR', v:'G:\\Мой диск\\pcb-backups', apply:'restart', src:'.env', flag:'облако: туда же копируется .env'},
 {k:'selfupdate_mode', v:'notify', apply:'live', src:'БД · /api/admin/update_mode', hot:true},
 {k:'machine_hour_rate', v:'4,50', apply:'live', src:'БД · settings', hot:true},
 {k:'slicing_enabled', v:'0', apply:'live', src:'БД · settings'},
 {k:'turzx_enabled', v:'1', apply:'live', src:'БД · экран в корпусе'}
],
events:[
 {t:'12:40', lvl:'ok', kind:'biz', src:'deskevents', text:'Заказ #148 принят, файл сохранён (STL, 42 г)'},
 {t:'09:14', lvl:'warn', kind:'err', src:'error_log', text:'Новый отпечаток: TelegramNetworkError — Failed to fetch updates (×3)'},
 {t:'05:00', lvl:'ok', kind:'sys', src:'backup', text:'pcb_db_backup: 7,1 МБ, Drive 120/120 снимков'},
 {t:'02.09', lvl:'ok', kind:'guard', src:'watchdog', text:'11:24 Бот запущен: канал stable, rev d9c65b6, selfcheck ok'},
 {t:'02.09', lvl:'err', kind:'guard', src:'watchdog', text:'11:10 3 неудач подряд — перезапуск (7-й за 40 мин, петля)'},
 {t:'02.09', lvl:'err', kind:'guard', src:'watchdog', text:'10:31 OSError 10048: порт 8081 занят — taskkill /T дерева'}
],
log:{files:['bot.log (без access)','watchdog.log','bot_watchdog.out'], tail:'последние 64 КБ файла · access-строки отфильтрованы', lines:[
 {t:'12:40:12', lvl:'ok', text:'app.orders: request #148 created price=38.20 preview ok'},
 {t:'12:39:58', lvl:'ok', text:'aiogram.dispatcher: update 71812 handled in 0.42s'},
 {t:'12:30:00', lvl:'ok', text:'app.maintenance: Память: бот 1.9 ГБ, воркеры 0.6 ГБ, система 61 %'},
 {t:'09:14:03', lvl:'warn', text:'aiogram.polling: TelegramNetworkError: Failed to fetch updates, retry 5s'},
 {t:'05:00:11', lvl:'ok', text:'app.backup: sqlite backup ok 7.1 MB → pcb-backups (120 kept)'},
 {t:'02.09 11:24', lvl:'ok', text:'[watchdog] print_cost_bot: /health ok after 21s, warmup done'},
 {t:'02.09 11:10', lvl:'err', text:'[watchdog] print_cost_bot: 3 неудач подряд — перезапуск'}
]}
},
{
id:'cherry', name:'Cherry Quarter', short:'CQ', typeLabel:'Telegram-бот + Mini App · docker compose',
status:'suspect', statusText:'Подозрение', statusDetail:'лог bot молчит 47 мин при джобах каждые 5 мин · heartbeat нет',
guardMode:'docker restart', guard:'unless-stopped · heartbeat бота нет · лог bot молчит 47 мин',
uptime:'6д 02ч', restarts:'0', lastRestart:'30.08 · docker compose up -d --build', last:'11:53 · Последняя строка лога bot',
restartHint:'docker compose restart bot · api и web не трогаем · настройки перечитываются только при up -d',
bars:'gggggggggggggggggggggggy',
actions:[
 {label:'Перезапустить bot', kind:'primary', confirm:{body:'docker compose restart bot: ~15 с без бота, диалоги в памяти (FSM) сбросятся. api и web не трогаем.', verb:'Перезапустить'}},
 {label:'Перезапустить api', kind:'default', confirm:{body:'web отдаст 502 на /api ~20 с; кэш членства (5 мин) и подпись «сводка обновлена» сбросятся.', verb:'Перезапустить'}},
 {label:'Обновить сводку', kind:'default'},
 {label:'Отправить дайджест', kind:'danger', confirm:{body:'POST /api/ops/digest/flush: уведомления уйдут всем жителям из очереди сейчас, необратимо.', verb:'Отправить'}},
 {label:'Логи', kind:'default'}
],
procs:[
 {name:'api · uvicorn :8000', detail:'healthy · /api/health 30 с · Up 6д · порт только внутри compose', state:'работает', s:'ok'},
 {name:'bot · long polling', detail:'Up 6д · последняя строка лога 11:53 (47 мин) · джобы каждые 5 мин · heartbeat нет', state:'молчит', s:'warn'},
 {name:'web · nginx :8080', detail:'Up · /api → api:8000 · снаружи Tailscale Funnel', state:'работает', s:'ok'},
 {name:'Том cherry-data', detail:'/data/cherry.db 3,1 МБ (WAL) · media 412 МБ · бэкапов нет', state:'без бэкапа', s:'warn'},
 {name:'Проверка членства', detail:'getChatMember · кэш 5 мин · fail-closed · ошибок за час 3', state:'ок', s:'ok'}
],
counters:[
 {label:'Открытые жалобы', value:'1', sub:'zone_reports open', s:'warn'},
 {label:'Брони сегодня', value:'2', sub:'ближайшие 10 дн — 7'},
 {label:'Объявления', value:'9', sub:'истекают ≤ 3 дн — 2'},
 {label:'Очередь дайджеста', value:'0', sub:'обнуляется 08:05'},
 {label:'Жители', value:'212', sub:'с адресом 187 · админов 1'},
 {label:'Ошибок за час', value:'3', sub:'Telegram ReadTimeout', s:'warn'}
],
table:{title:'Джобы бота · последний запуск (Europe/Minsk)', grid:'1.6fr 1fr 1fr 1.4fr', cols:['Джоба','Расписание','Последний запуск','Итог'], rows:[
 ['Напоминания о брони', 'каждые 5 мин', {t:'11:53 · 47 мин назад',s:'warn'}, 'обработано 0'],
 ['Окончания брони', 'каждые 5 мин', {t:'11:53 · 47 мин назад',s:'warn'}, 'обработано 0'],
 ['Ночная чистка броней', '00:05', {t:'сегодня 00:05',s:'ok'}, 'удалено 3'],
 ['Архив объявлений', '03:30', {t:'сегодня 03:30',s:'ok'}, 'в архив 1'],
 ['Утренний дайджест', '08:05', {t:'сегодня 08:05',s:'ok'}, 'отправлено 4'],
 ['Предупреждения об архиве', '10:00', {t:'сегодня 10:00',s:'ok'}, 'предупреждено 2']
]},
vars:[
 {k:'BOT_TOKEN', v:'', secret:true, apply:'restart', src:'.env.prod'},
 {k:'JOIN_GROUP_URL', v:'https://t.me/+', secret:true, apply:'restart', src:'.env.prod', hot:true, flag:'ПРОВЕРИТЬ — ссылка могла протухнуть, бот её не проверяет'},
 {k:'WEBAPP_URL', v:'https://cherry.tail7a8b52.ts.net', apply:'restart', src:'.env.prod', flag:'только https, иначе deep link вместо web_app'},
 {k:'ADMIN_IDS', v:'6052356526', apply:'restart', src:'.env.prod'},
 {k:'ADMIN_USERNAME', v:'dmitry_v', apply:'restart', src:'.env.prod'},
 {k:'BBQ_CHAT_ID', v:'-1001261024639', apply:'restart', src:'.env.prod', hot:true, flag:'пусто / 0 = проверка членства отключена'},
 {k:'BBQ_TOPIC_ID', v:'11686', apply:'restart', src:'.env.prod'},
 {k:'BBQ_MESSAGE_ID', v:'11704 · в БД app_state = 11704', apply:'restart', src:'.env.prod · app_state', hot:true, flag:'сброс в БД = бот пришлёт новую сводку'},
 {k:'ARCHIVE_CHAT_ID', v:'-1002601072361', apply:'restart', src:'.env.prod'},
 {k:'TZ', v:'Europe/Minsk', apply:'restart', src:'.env.prod'},
 {k:'DEV_USER_ID', v:'пусто ✓', apply:'locked', src:'.env.prod', flag:'в проде обязан быть пустым'},
 {k:'DEV_SKIP_MEMBERSHIP', v:'0 ✓', apply:'locked', src:'.env.prod'}
],
events:[
 {t:'11:53', lvl:'warn', kind:'guard', src:'docker', text:'bot: 47 мин без записей в логе при джобах каждые 5 мин'},
 {t:'11:05', lvl:'warn', kind:'err', src:'api', text:'Ошибка проверки членства: ReadTimeout Telegram (×3) → 403 not_member на 5 мин'},
 {t:'08:05', lvl:'ok', kind:'biz', src:'bot', text:'Утренний дайджест: отправлено 4 уведомления'},
 {t:'03:30', lvl:'ok', kind:'sys', src:'bot', text:'Объявлений отправлено в архив: 1'},
 {t:'00:05', lvl:'ok', kind:'sys', src:'bot', text:'Ночная чистка: удалено 3 прошедшие брони'},
 {t:'вчера', lvl:'warn', kind:'biz', src:'api', text:'19:40 Новая жалоба: «Не убраны угли», бронь #412 (open)'}
],
log:{files:['bot','api','web'], tail:'docker logs --tail 200 · без -f', lines:[
 {t:'11:53:02', lvl:'ok', text:'app.jobs - INFO - Напоминаний о брони обработано: 0'},
 {t:'11:53:02', lvl:'ok', text:'app.jobs - INFO - Окончаний брони обработано: 0'},
 {t:'11:05:41', lvl:'warn', text:'app.tg - WARNING - Ошибка проверки членства: ReadTimeout'},
 {t:'11:05:41', lvl:'warn', text:'app.tg - WARNING - Ошибка проверки членства: ReadTimeout'},
 {t:'08:05:00', lvl:'ok', text:'app.notify - INFO - Утренний дайджест: отправлено 4, ошибок 0'},
 {t:'03:30:00', lvl:'ok', text:'app.jobs - INFO - Объявлений отправлено в архив: 1'},
 {t:'00:05:00', lvl:'ok', text:'app.jobs - INFO - Ночная чистка: удалено 3 брони'}
]}
},
{
id:'ha', name:'Home Assistant', short:'HA', typeLabel:'Умный дом · HAOS в Hyper-V',
status:'degraded', statusText:'Работает с проблемами', statusDetail:'off-site бэкап падает с 26.08 · Samba не отвечает · принтер unavailable · память Core 88 %',
guardMode:'Supervisor', guard:'watchdog Core и аддонов · VM автостарт · selfheal 3 правила · off-site бэкап падает с 26.08',
uptime:'4д 07ч', restarts:'0', lastRestart:'01.09 · ha core restart после заливки', last:'12:02 · ERROR homeid: DNS api.homeid.by',
restartHint:'ha core restart по SSH · 1–2 мин без автоматики · снимки сцен before_* живут в памяти',
bars:'ggggggggggggggggggggyggy',
actions:[
 {label:'Перезапустить Core', kind:'primary', confirm:{body:'1–2 мин без автоматики. Снимки сцен before_* (продувка, капиталка) потеряются, цель продувки сбросится на initial.', verb:'Перезапустить'}},
 {label:'Проверить конфиг', kind:'default'},
 {label:'Залить YAML', kind:'default', confirm:{body:'push-config.ps1: копия живых файлов → scp → ha core check → откат при ошибке. Валидный ≠ корректный: entity_id не проверяются.', verb:'Залить'}},
 {label:'Перезагрузить автоматизации', kind:'default'},
 {label:'Бэкап сейчас', kind:'default'}
],
procs:[
 {name:'Core 2026.8.3', detail:'running · память 1,76 / 2,0 ГБ (88 %) · доступно обновление 2026.9.0', state:'работает', s:'warn'},
 {name:'Supervisor 2026.08.0', detail:'healthy · watchdog Core и аддонов · resolution: no_current_backup', state:'healthy', s:'ok'},
 {name:'VM HAOS · Hyper-V', detail:'running · память динамическая от 2 ГБ · диск 6,7 / 30,8 ГБ · Save при выключении ПК', state:'работает', s:'ok'},
 {name:'Аддоны 6 / 6', detail:'Matter Server · Tailscale · SSH · File editor · AppDaemon (пустой) · Samba не отвечает с 26.08', state:'Samba ⚠', s:'warn'},
 {name:'Домофон HomeID', detail:'12 кнопок доступны · missing пуст · токен жив · DNS-ошибка 12:02', state:'ок', s:'ok'},
 {name:'Бэкапы', detail:'авто 04.09 05:11 partial 75 МБ ×3 · off-site: последний успех 23.08', state:'off-site ✗', s:'err'},
 {name:'Конфиг · git на VM', detail:'M automations.yaml не закоммичен · зеркало 06:30 ок · remote нет', state:'дрейф', s:'warn'}
],
counters:[
 {label:'ERROR за час', value:'3', sub:'без шума dreame / xiaomi', s:'warn'},
 {label:'Недоступные сущности', value:'1 / 12', sub:'принтер HP · остальные ок', s:'warn'},
 {label:'Автоматизации', value:'34 / 36', sub:'включены · скриптов 25'},
 {label:'Самолечение сегодня', value:'0', sub:'последнее вчера 23:27 (AC)'},
 {label:'Режимы', value:'продувка', sub:'отпуск off · капиталка off'},
 {label:'Обновление Core', value:'есть', sub:'2026.9.0 · подтверждение', s:'warn'}
],
table:{title:'Ключевые сущности · WS state_changed', grid:'1.7fr 1.1fr 100px 1.8fr', cols:['Сущность','Состояние','Обновлено','Заметка'], rows:[
 [{t:'climate.midea (кондиционер)',mono:true}, {t:'off',s:'ok'}, '12:35', 'watchdog «зависания» 40 мин — тихо'],
 [{t:'climate.office_tion_4s',mono:true}, {t:'Приток · скорость 3',s:'ok'}, '12:40', 'продувка активна · цель 25,5 °C'],
 [{t:'climate.bedroom_tion_4s',mono:true}, {t:'Рециркуляция',s:'ok'}, '12:38', 'тихие часы 19:00–09:00'],
 [{t:'vacuum.x40_ultra_complete',mono:true}, {t:'docked · 96 %',s:'ok'}, '11:10', 'уборка 12:00 по чётным (отпуск)'],
 [{t:'sensor.hp_color_laser_mfp_179fnw',mono:true}, {t:'unavailable',s:'err'}, 'вчера 18:02', 'selfheal reload через 15 мин — не помог'],
 [{t:'button.homeid_* (12)',mono:true}, {t:'available',s:'ok'}, '12:41', 'missing пуст · дверь держится 5 с']
]},
vars:[
 {k:'input_number.office_flush_target', v:'25,5 °C', apply:'live', src:'помощник', hot:true, flag:'сбрасывается на initial при рестарте; насовсем — YAML + reload'},
 {k:'input_boolean.vacation_mode', v:'off', apply:'live', src:'помощник', hot:true},
 {k:'input_select.tion_airflow_office', v:'Приток', apply:'live', src:'помощник', flag:'опции уезжают в Алису — не переименовывать'},
 {k:'HomeID · token / panel_id', v:'', secret:true, apply:'reload', src:'config entry', flag:'протухает — «Настроить заново»'},
 {k:'Midea · refresh_interval', v:'0 (push) · запас 300', apply:'reload', src:'options entry', flag:'блок моргает при reload'},
 {k:'logger.logs', v:'dreame_vacuum: error · xiaomi_miot: warning', apply:'restart', src:'configuration.yaml:461'},
 {k:'yandex_smart_home.entity_config', v:'имена, типы, комнаты для Алисы', apply:'reload', src:'configuration.yaml:282', flag:'+ «Обновить список устройств» только в приложении Яндекса'},
 {k:'$HaHost · $SshKey', v:'192.168.31.125 · ~/.ssh/ha_claude_ed25519', apply:'manual', src:'push-config.ps1:47'},
 {k:'backup-ha.ps1 -Destination · -Keep', v:'\\\\192.168.31.1\\HOME_SERVER\\Share\\Backups\\HomeAssistant · 7', apply:'manual', src:'задача 06:30', flag:'Samba недоступна с 26.08 — задача падает'},
 {k:'Задача «Бризер 3»', v:'Disabled', apply:'manual', src:'планировщик Windows', flag:'вебхук pc_startup выключен; источник pc_shutdown неизвестен'}
],
events:[
 {t:'12:02', lvl:'err', kind:'err', src:'core', text:'ERROR [homeid] ClientConnectorDNSError: api.homeid.by'},
 {t:'09:00', lvl:'ok', kind:'biz', src:'automation', text:'«Утренняя сводка» сработала (рабочий день BY, прогноз met.no)'},
 {t:'06:30', lvl:'err', kind:'sys', src:'windows', text:'Задача «HA — копия бэкапов»: LastTaskResult 1 — Samba недоступна (с 26.08)'},
 {t:'05:11', lvl:'ok', kind:'sys', src:'supervisor', text:'Автобэкап partial 75 МБ (3 копии) · off-site не скопирован'},
 {t:'вчера', lvl:'warn', kind:'guard', src:'selfheal', text:'23:27 Кондиционер: мощность и t° не менялись 40 мин → reload config entry'},
 {t:'вчера', lvl:'ok', kind:'sys', src:'git', text:'21:14 push-config.ps1: automations.yaml залит, core check ok · на VM не закоммичен'}
],
log:{files:['ha core logs','backup-ha.log','ha-git-mirror.log'], tail:'ha core logs | tail -200 по SSH · dreame/xiaomi отфильтрованы', lines:[
 {t:'12:02:14', lvl:'err', text:'ERROR (MainThread) [custom_components.homeid] ClientConnectorDNSError: api.homeid.by'},
 {t:'11:48:30', lvl:'warn', text:'WARNING (MainThread) [homeassistant.components.http.ban] Login attempt failed from 192.168.31.201'},
 {t:'09:00:00', lvl:'ok', text:'INFO (MainThread) [homeassistant.components.automation.morning_summary] Running automation actions'},
 {t:'06:31:02', lvl:'err', text:'backup-ha: Test-Path \\\\192.168.31.1\\HOME_SERVER(b3bf)\\Share failed — exit 1'},
 {t:'06:30:12', lvl:'warn', text:'ha-git-mirror: fetched master (a1f3c9e), working tree dirty: automations.yaml'},
 {t:'04.09 23:27', lvl:'warn', text:'WARNING (MainThread) [automation.ac_watchdog] AC stuck 40 min → reload entry'},
 {t:'04.09 23:27', lvl:'ok', text:'INFO (MainThread) [midea_ac_lan] Config entry reloaded 192.168.31.122'}
]}
},
{
id:'opentodo', name:'OpenTodo', short:'TD', typeLabel:'Планировщик задач · sync-сервер ПК ↔ телефон',
status:'err', statusText:'Синхронизация не работает', statusDetail:'сервер :8765 не слушает · sync_store 79 дн · Drive-токен мёртв (×1414)',
guardMode:'Нет', guard:'процесс жив · сервер :8765 не слушает · sync_store не обновлялся 79 дн · Drive-токен мёртв',
uptime:'11ч 20м', restarts:'—', lastRestart:'вчера 01:21 · вручную', last:'12:41 · token refresh failed (×1414)',
restartHint:'снаружи только kill → build\\release\\OpenTodo.exe с env из OpenTodo_Sync.bat · до 1 с правок потеряется',
bars:'rrrrrrrrrrrrrrrrrrrrrrrr',
actions:[
 {label:'Перезапустить', kind:'primary', confirm:{body:'Снаружи только kill процесса: потеряется до 1 с правок и незавершённый push. После старта поднимется сервер :8765 (backend=selfhost).', verb:'Перезапустить'}},
 {label:'Синхронизировать', kind:'default'},
 {label:'Ротация токена', kind:'danger', confirm:{body:'Телефон потеряет доступ до ввода нового токена (QR). Применится после перезапуска.', verb:'Сгенерировать'}},
 {label:'Vacuum', kind:'default', confirm:{body:'Необратимо удалит tombstones старше 90 дн. Pre-vacuum бэкап делается сам. state.json 2,7 МБ — порог 10 МБ ещё не достигнут.', verb:'Выполнить'}},
 {label:'error.log', kind:'default'}
],
procs:[
 {name:'Процесс OpenTodo.exe', detail:'PID 18244 · старт вчера 01:21 · сборка 26.06, HEAD 12.07 новее · второй экземпляр не запущен', state:'жив', s:'ok'},
 {name:'Sync-сервер :8765', detail:'реестр: backend=selfhost, но «listening on» нет с 26.06 · порт отвергает соединения', state:'не слушает', s:'err'},
 {name:'Tailscale Funnel :10000', detail:'ksa.tail7a8b52.ts.net → 127.0.0.1:8765 · активен, upstream мёртв', state:'висит', s:'warn'},
 {name:'Свежесть sync_store', detail:'state.json от 18.06.2026 · 79 дн · телефон синхронизироваться не может', state:'протухла', s:'err'},
 {name:'Google Drive', detail:'token refresh failed · invalid_request · ×1414 с 16.07 · бэкенд уже не drive', state:'сломан', s:'err'},
 {name:'CLI-мост', detail:'\\\\.\\pipe\\OpenTodoCli отвечает · opentodo-cli list / next / comment', state:'ок', s:'ok'}
],
counters:[
 {label:'Задачи', value:'560', sub:'52 активных · 19 проектов'},
 {label:'Комментарии', value:'449', sub:'author=claude 112'},
 {label:'state.json', value:'2,7 МБ', sub:'vacuum при 10 МБ'},
 {label:'Бэкапы', value:'44', sub:'× 2,6 МБ · retention 50 / 30 дн'},
 {label:'Очередь push', value:'0', sub:'local_log/ пуст · pendingCommits ?'},
 {label:'WARN за час', value:'118', sub:'1 отпечаток ×1414 с 16.07', s:'err'}
],
table:{title:'error.log за час · повторы схлопнуты', grid:'2.4fr 110px 70px 80px 90px', cols:['Сообщение','Категория','Уровень','Повторы','Последний'], rows:[
 ['token refresh failed: invalid_request', {t:'oauth',mono:true}, {t:'WARN',s:'warn',mono:true}, {t:'118',mono:true}, '12:41'],
 ['push skipped: remote unavailable (drive)', {t:'sync',mono:true}, {t:'WARN',s:'warn',mono:true}, {t:'118',mono:true}, '12:41'],
 ['Retrying to obtain clipboard', {t:'ui',mono:true}, {t:'WARN',s:'warn',mono:true}, {t:'7',mono:true}, '12:20'],
 ['Не удалось получить блокировку синхронизации', {t:'sync',mono:true}, {t:'WARN',s:'warn',mono:true}, {t:'2',mono:true}, '01:42'],
 ['DataStore::addComment: both taskId and projectId set', {t:'storage',mono:true}, {t:'WARN',s:'warn',mono:true}, {t:'1',mono:true}, '10:03']
]},
vars:[
 {k:'selfhost/backend', v:'selfhost', apply:'restart', src:'реестр HKCU', hot:true, flag:'процесс стартовал с drive — смена применится только после перезапуска'},
 {k:'selfhost/port', v:'8765', apply:'restart', src:'реестр HKCU'},
 {k:'selfhost/allow_lan', v:'false', apply:'restart', src:'реестр HKCU', flag:'true = слушать 0.0.0.0 — только с подтверждением'},
 {k:'selfhost/token', v:'', secret:true, apply:'restart', src:'Credential Manager', flag:'ротация = телефон теряет доступ'},
 {k:'selfhost/server_url', v:'https://ksa.tail7a8b52.ts.net:10000', apply:'restart', src:'реестр (клиенты)'},
 {k:'sync_mode', v:'after_action', apply:'live', src:'state.json → settings', hot:true},
 {k:'sync_interval', v:'3600 с', apply:'live', src:'state.json → settings'},
 {k:'gdrive/email', v:'k•••@gmail.com', apply:'live', src:'Credential Manager', flag:'refresh_token протух — переподключить или забыть'},
 {k:'ai/provider · model', v:'gemini · gemini-2.5-flash', apply:'live', src:'реестр · ключ в keyring'},
 {k:'sync/device_id · last_hlc', v:'7f3c… · часы CRDT', apply:'locked', src:'реестр', flag:'не менять'}
],
events:[
 {t:'12:41', lvl:'err', kind:'err', src:'oauth', text:'token refresh failed: invalid_request (×1414 с 16.07)'},
 {t:'01:42', lvl:'warn', kind:'err', src:'sync', text:'Не удалось получить блокировку синхронизации (TTL 5 мин)'},
 {t:'вчера', lvl:'ok', kind:'guard', src:'process', text:'01:21 OpenTodo.exe запущен вручную (сборка 26.06, HEAD 12.07)'},
 {t:'16.07', lvl:'warn', kind:'sys', src:'settings', text:'selfhost/backend → selfhost без перезапуска — сервер не поднят'},
 {t:'26.06', lvl:'ok', kind:'sys', src:'syncserver', text:'listening on 127.0.0.1:8765 — последняя запись'},
 {t:'18.06', lvl:'ok', kind:'sys', src:'sync', text:'sync_store/state.json обновлён — последний успешный push'}
],
log:{files:['error.log','error.log.1'], tail:'последние 64 КБ · повторы схлопываются', lines:[
 {t:'12:41:07', lvl:'warn', text:'[WARN ] [oauth_client.cpp:214] token refresh failed: invalid_request'},
 {t:'12:41:07', lvl:'warn', text:'[WARN ] [syncengine.cpp:311] push skipped: remote unavailable (drive)'},
 {t:'12:20:40', lvl:'warn', text:'[WARN ] [main.cpp:602] Retrying to obtain clipboard'},
 {t:'10:03:11', lvl:'warn', text:'[WARN ] [datastore.cpp:1408] DataStore::addComment: both taskId and projectId set'},
 {t:'01:42:17', lvl:'warn', text:'[WARN ] [syncengine.cpp:121] Не удалось получить блокировку синхронизации, повтор через 300 с'},
 {t:'04.09 01:21', lvl:'ok', text:'[INFO ] [main.cpp:141] Inter font registered (startup)'},
 {t:'26.06 09:12', lvl:'ok', text:'[INFO ] [synchttpserver.cpp:88] listening on 127.0.0.1:8765'}
]}
},
{
id:'vpn', name:'VPN', short:'VP', typeLabel:'2 VPS Стокгольм · VLESS REALITY · локальный Xray',
status:'ok', statusText:'Туннель жив', statusDetail:'IP выхода = сервер 2 · порты 10808/10809 слушают · сертификат 8443 через 4 дн',
guardMode:'Планировщик', guard:'RestartCount 999 / 1 мин · IP выхода = сервер 2 · все порты серверов открыты',
uptime:'14ч 30м', restarts:'1', lastRestart:'вчера 22:10 · планировщик', last:'12:30 · IP выхода 203.0.113.10 ✓',
restartHint:'Stop-/Start-ScheduledTask Xray-VPS2 · нужны права администратора · Chrome и Claude переподключатся сами',
bars:'ggggggggggyggggggggggggg',
actions:[
 {label:'Перезапустить задачу', kind:'primary', confirm:{body:'Stop-/Start-ScheduledTask Xray-VPS2 (нужны права администратора): ~10 с без туннеля, Chrome и Claude переподключатся сами.', verb:'Перезапустить'}},
 {label:'apps-on', kind:'default'},
 {label:'apps-off', kind:'danger', confirm:{body:'Chrome и Claude Code/Desktop останутся без прокси — Claude сразу гео-блокируется. Откат по backup/pre-vpn2.json.', verb:'Выключить'}},
 {label:'Статус (vpn2-status)', kind:'default'},
 {label:'Выдать клиента', kind:'default', confirm:{body:'POST /panel/api/clients/add: uuid и subId сгенерирует панель. Один профиль = одно устройство.', verb:'Создать'}}
],
procs:[
 {name:'Задача Xray-VPS2', detail:'Running от SYSTEM · xray.exe 26.7.28 · 1 перезапуск за 24 ч · логов у клиента нет', state:'работает', s:'ok'},
 {name:'Порты 10808 / 10809', detail:'SOCKS5 и HTTP слушают на 127.0.0.1 · частные сети мимо туннеля', state:'слушают', s:'ok'},
 {name:'Выход через туннель', detail:'ifconfig.me: 203.0.113.10 через SOCKS и HTTP · проверено 12:30 · раз в минуту', state:'ок', s:'ok'},
 {name:'Сервер 1 · .143', detail:'443 · 45246 · 2096 · 22 открыты · OpenVPN udp/1194 · донор www.spotify.com', state:'ок', s:'ok'},
 {name:'Сервер 2 · .232', detail:'443 · 8443 · 2096 · 26620 · 22 открыты · донор www.telia.se', state:'ок', s:'ok'},
 {name:'Прокси телефона :8443', detail:'CONNECT отвечает · TLS-сертификат ещё 4 дн (acme 4×/сут, порт 80 открыт)', state:'ок', s:'ok'},
 {name:'Прокси приложений', detail:'Chrome policy socks5://10808 · Claude Code http://10809 · ярлык Claude (VPN) свежий', state:'прописан', s:'ok'}
],
counters:[
 {label:'Клиенты онлайн', value:'3 / 10', sub:'трафик за последнюю минуту'},
 {label:'Трафик за сутки', value:'4,8 ГБ', sub:'s1 3,1 · s2 1,7'},
 {label:'Сертификат 8443', value:'4 дн', sub:'acme.sh 4×/сут'},
 {label:'Падений за 7 дн', value:'1', sub:'вчера 22:10 · 40 с без IP'},
 {label:'Панели 3x-ui', value:'доступны', sub:'значит не блокировка'},
 {label:'Истекает срок', value:'1', sub:'guest · 01.09 · выкл', s:'warn'}
],
table:{title:'Клиенты обоих серверов · 3x-ui API · раз в 60 с', grid:'1.1fr 90px 100px 1.1fr 80px 110px 50px 130px', cols:['Клиент','Сервер','Онлайн','Трафик ↑ / ↓','Лимит','Срок','Вкл',''], rows:[
 ['mac', {t:'s1 .143',mono:true}, {t:'онлайн',s:'ok'}, {t:'1,2 / 8,4 ГБ',mono:true}, '∞', '∞', {t:'✓',s:'ok'}, {t:'ссылка · QR',s:'ok'}],
 ['iphone', {t:'s1 .143',mono:true}, {t:'онлайн',s:'ok'}, {t:'0,3 / 2,1 ГБ',mono:true}, '∞', '∞', {t:'✓',s:'ok'}, {t:'ссылка · QR',s:'ok'}],
 ['edmund · выдан 28.08', {t:'s1 .143',mono:true}, '2 ч назад', {t:'0,1 / 0,9 ГБ',mono:true}, '50 ГБ', '28.11.2026', {t:'✓',s:'ok'}, {t:'ссылка · QR',s:'ok'}],
 ['friend-2', {t:'s1 .143',mono:true}, '3 дн назад', {t:'0 / 0,2 ГБ',mono:true}, '20 ГБ', {t:'01.10.2026',s:'warn'}, {t:'✓',s:'ok'}, {t:'ссылка · QR',s:'ok'}],
 ['OpenVPN ×5', {t:'s1 .143',mono:true}, '—', '—', '—', '—', '—', {t:'.ovpn · только shell',s:'idle'}],
 ['win-pc (этот ПК)', {t:'s2 .232',mono:true}, {t:'онлайн',s:'ok'}, {t:'0,9 / 5,6 ГБ',mono:true}, '∞', '∞', {t:'✓',s:'ok'}, {t:'ссылка · QR',s:'ok'}],
 ['phone-proxy :8443', {t:'s2 .232',mono:true}, '40 мин', {t:'0,2 / 1,1 ГБ',mono:true}, '—', 'TLS 4 дн', {t:'✓',s:'ok'}, {t:'только shell',s:'idle'}],
 ['guest', {t:'s2 .232',mono:true}, {t:'выкл',s:'idle'}, {t:'0 / 0',mono:true}, '10 ГБ', {t:'истёк 01.09',s:'err'}, {t:'✗',s:'err'}, {t:'продлить · удалить',s:'ok'}]
]},
vars:[
 {k:'outbounds.vnext.address', v:'203.0.113.10:443', apply:'restart', src:'config.json:46', hot:true},
 {k:'users[0].id · win-pc', v:'', secret:true, apply:'restart', src:'config.json', flag:'должен совпадать с панелью'},
 {k:'reality.serverName', v:'www.telia.se', apply:'restart', src:'config.json:61', flag:'донор: TLS 1.3 + h2 · совпадает с inbound сервера'},
 {k:'reality.publicKey · shortId · fingerprint', v:'base64 43 симв. · hex ≤ 16 · chrome', apply:'restart', src:'config.json'},
 {k:'inbounds socks-in · http-in', v:'10808 · 10809', apply:'restart', src:'config.json:10,26', flag:'после смены — перепрописать Chrome, Claude Code, ярлык'},
 {k:'log.loglevel · access', v:'warning · none', apply:'restart', src:'config.json:3', flag:'логов у клиента нет вообще'},
 {k:'Chrome ProxySettings · QuicAllowed', v:'socks5://127.0.0.1:10808 · 0', apply:'manual', src:'HKLM policy', flag:'вступает после перезапуска Chrome · перетирают adapter-on.ps1'},
 {k:'Claude Code HTTPS_PROXY · NO_PROXY', v:'http://127.0.0.1:10809 · localhost,…', apply:'manual', src:'~/.claude/settings.json'},
 {k:'panel.url · user · api_token (s1, s2)', v:'', secret:true, apply:'manual', src:'vpn2-config.json'},
 {k:'Reality-443 dest / SNI', v:'s1 www.spotify.com · s2 www.telia.se', apply:'manual', src:'панель 3x-ui', flag:'смена = клиенты по разовой ссылке и OpenVPN отвалятся'},
 {k:'HttpProxy-8443 · user / pass / TLS', v:'', secret:true, apply:'locked', src:'shell на сервере', flag:'в панели не трогать — стирает TLS'}
],
events:[
 {t:'12:30', lvl:'ok', kind:'guard', src:'agent', text:'Проверка: порты 10808/10809, IP выхода 203.0.113.10 (SOCKS, HTTP)'},
 {t:'08:14', lvl:'ok', kind:'sys', src:'claude', text:'Claude Desktop запущен через VPN — порт 10808 появился за 3 с'},
 {t:'03:00', lvl:'ok', kind:'sys', src:'acme', text:'acme.sh: сертификат 8443 обновлён на 7 дн (сервер 2)'},
 {t:'вчера', lvl:'warn', kind:'guard', src:'scheduler', text:'22:10 Задача Xray-VPS2 перезапущена планировщиком (RestartCount)'},
 {t:'вчера', lvl:'err', kind:'guard', src:'agent', text:'22:09 Потеря выхода: IP через SOCKS пуст 40 с'},
 {t:'28.08', lvl:'ok', kind:'biz', src:'panel', text:'Клиент edmund выдан (сервер 1, 50 ГБ, до 28.11)'}
],
log:{files:['vpn-agent · state.json','claude-vpn2-launch.log','journalctl x-ui (SSH)'], tail:'state.json целиком · journalctl -n 200 по SSH', lines:[
 {t:'12:30:01', lvl:'ok', text:'task_ok=1 ports=10808,10809 ip_socks=203.0.113.10 ip_http=203.0.113.10'},
 {t:'12:30:04', lvl:'ok', text:'server_ports 143: 443,45246,2096,22 ok · 232: 443,8443,2096,26620,22 ok'},
 {t:'12:30:06', lvl:'ok', text:'phone_proxy_ok=1 cert_days=4 chrome_policy=ok claude_env=ok'},
 {t:'08:14:02', lvl:'ok', text:'claude-vpn2-launch: waiting 127.0.0.1:10808 … ok (3 s)'},
 {t:'08:14:05', lvl:'ok', text:'claude-vpn2-launch: started Claude (VPN) --proxy-server=socks5://127.0.0.1:10808'},
 {t:'04.09 22:11', lvl:'warn', text:'task_ok=0 → task_ok=1 (RestartCount, 61 s)'},
 {t:'04.09 22:09', lvl:'err', text:'ip_socks= (empty) ip_http= (empty) 40 s'}
]}
},
{
id:'umedia', name:'UmediaPlus', short:'TV', typeLabel:'Шлюз ТВ ↔ медиасервис · ump_server :8770',
status:'ok', statusText:'В сети', statusDetail:'/api/health ok · ТВ смотрит S01E03 · 1 конвертация идёт',
guardMode:'Планировщик', guard:'тик 10 мин · проверяет только наличие процессов · health ok · каталог 64 ч',
uptime:'1д 06ч', restarts:'0', lastRestart:'04.09 06:12 · сторож (gateway=False)', last:'12:31 · ТВ: first-frame 1,8 с',
restartHint:'Stop-Process ump_server → Start-ScheduledTask «UmediaPlus Gateway» · ждём :8770 до 180 с · рвёт конвертацию',
bars:'ggggggggggggggggggggyggg',
actions:[
 {label:'Перезапустить шлюз', kind:'primary', confirm:{body:'Stop-Process -Force рвёт конвертацию и текущий просмотр на ТВ (ТВ уйдёт в direct-режим). .part-файлы очистятся при старте.', verb:'Перезапустить'}},
 {label:'Поднять упавшее', kind:'default'},
 {label:'Пересобрать каталог', kind:'danger', confirm:{body:'POST /api/catalog/rebuild: минуты; при пустом кэше 15+ мин и риск бана umedia. 409, если уже идёт.', verb:'Пересобрать'}},
 {label:'Очистить кэш (dry-run)', kind:'default'},
 {label:'Логи', kind:'default'}
],
procs:[
 {name:'ump_server :8770', detail:'/api/health ok · аптайм 1д 06ч · bind 0.0.0.0 · UMP_TOKEN не задан', state:'жив', s:'ok'},
 {name:'TorrServer :8090', detail:'процесс жив · пробника нет — при падении запросы висят ~400 с', state:'жив', s:'ok'},
 {name:'Jackett :9117', detail:'процесс жив · ключ из ServerConfig.json · пустой ответ ≠ ошибка', state:'жив', s:'ok'},
 {name:'Сторож «UmediaPlus Gateway»', detail:'Ready · тик 12:30 · результат 0 · следующий 12:40 · _gw_autostart.log 0,3 МБ', state:'следит', s:'ok'},
 {name:'Каталог umedia', detail:'317 тайтлов · возраст 64 ч (макс 168) · direct, прокси 10.99.0.2 fallback', state:'кэш', s:'ok'},
 {name:'Конвертер PyAV', detail:'venv ump-python ok · 1 задача running · stall 300 с · бюджет 13,8 / 40 ГБ', state:'работает', s:'ok'},
 {name:'Сейчас на ТВ', detail:'«Ночной администратор» S01E03 · 41:12 / 52:00 · клиент [localhost] · poll 2 с', state:'▶ играет', s:'ok'}
],
counters:[
 {label:'prepare', value:'1 · 2', sub:'running · queued · ready 34 · error 1'},
 {label:'Диск prepared', value:'13,8 / 40 ГБ', sub:'мин. свободно 20 · свободно 212'},
 {label:'Загрузки', value:'4', sub:'379 МБ · /dl/'},
 {label:'Титры', value:'210', sub:'в анализе 3'},
 {label:'Каталог', value:'317', sub:'64 ч · пересборка при 168'},
 {label:'Ошибки за 30 мин', value:'0', sub:'warning · prepare · lost'}
],
table:{title:'Очереди prepare · downloads · credits', grid:'2fr 90px 100px 1.4fr 90px 120px', cols:['Задача','Тип','Статус','Прогресс','Размер',''], rows:[
 ['«Ночной администратор» S01E04 · 720p → h264', {t:'prepare',mono:true}, {t:'running',s:'ok'}, {t:'62 % · ещё 6 мин',bar:62}, '1,3 ГБ', {t:'стоп',s:'ok'}],
 ['«Ночной администратор» S01E05', {t:'prepare',mono:true}, {t:'queued',s:'idle'}, {t:'в очереди',bar:0}, '—', {t:'удалить',s:'ok'}],
 ['«Ночной администратор» S01E06', {t:'prepare',mono:true}, {t:'queued',s:'idle'}, {t:'в очереди',bar:0}, '—', {t:'удалить',s:'ok'}],
 ['«Столкновение» (2025)', {t:'prepare',mono:true}, {t:'error',s:'err'}, {t:'попытка 2 / 3 · converter stalled',s:'err'}, '—', {t:'retry · удалить',s:'ok'}],
 ['«Пингвины» S01E01–04', {t:'download',mono:true}, {t:'done',s:'ok'}, {t:'4 файла',bar:100}, '379 МБ', {t:'открыть',s:'ok'}],
 ['Титры · S01E01–E03', {t:'credits',mono:true}, {t:'analysed',s:'ok'}, 'confidence 0,91', '—', '']
]},
vars:[
 {k:'UMP_UMEDIA_CATALOG', v:'1', apply:'restart', src:'.env'},
 {k:'UMP_DATA_DIR', v:'C:\\Main\\Drive\\UmediaPlus\\gateway', apply:'locked', src:'CONFIG', flag:'переезд = потеря истории · тихий откат в %LOCALAPPDATA% при пропавшем диске'},
 {k:'UMP_PORT · UMP_BIND', v:'8770 · 0.0.0.0', apply:'locked', src:'CONFIG', flag:'ТВ жёстко ходит на 8770'},
 {k:'UMP_TOKEN', v:'не задан', apply:'restart', src:'.env', flag:'пусто = API без авторизации'},
 {k:'UMP_HTTP_PROXY', v:'http://10.99.0.2:8888', apply:'restart', src:'CONFIG · start-gateway.ps1:28', hot:true, flag:'правда = блок CONFIG в скрипте, а не .env'},
 {k:'UMP_TORRSERVER_URL', v:'http://127.0.0.1:8090', apply:'restart', src:'.env'},
 {k:'UMP_TORZNAB_URL', v:'http://127.0.0.1:9117/…/torznab/api', apply:'restart', src:'.env'},
 {k:'UMP_TORZNAB_KEY', v:'', secret:true, apply:'restart', src:'.env', flag:'автоподхват из ServerConfig.json'},
 {k:'UMP_PREPARED_GB · FLOOR_GB', v:'40 · 20', apply:'restart', src:'CONFIG', hot:true},
 {k:'UMP_PREPARE_AHEAD · CONTINUE · STALL_SEC', v:'2 · 2 · 300', apply:'restart', src:'CONFIG'},
 {k:'UMP_PYTHON', v:'C:\\Main\\Tools\\ump-python', apply:'restart', src:'CONFIG'},
 {k:'UMP_PARENTAL_MAXAGE · PIN', v:'12 · ', secret:true, apply:'restart', src:'CONFIG', flag:'unlock на лету, живёт до рестарта'},
 {k:'UMP_TMDB_KEY', v:'не задавать у шлюза', apply:'locked', src:'—', flag:'без HTTPS сборка каталога виснет · ключ у клиента'}
],
events:[
 {t:'12:31', lvl:'ok', kind:'biz', src:'tv', text:'ТВ [localhost]: resolve 0,6 с · first-frame 1,8 с · S01E03'},
 {t:'12:30', lvl:'ok', kind:'guard', src:'watchdog', text:'тик: gateway=True torr=True jackett=True · ничего не делаем'},
 {t:'11:12', lvl:'ok', kind:'sys', src:'prepare', text:'prepare: done S01E03 · 2,1 ГБ · 14 мин'},
 {t:'09:40', lvl:'warn', kind:'err', src:'umedia', text:'429 RateLimited (UmediaAdapter) → пауза 60 с, режим direct'},
 {t:'02:00', lvl:'ok', kind:'sys', src:'catalog', text:'Serving cached catalog: 317 тайтлов, возраст 64 ч'},
 {t:'вчера', lvl:'err', kind:'err', src:'prepare', text:'20:15 converter stalled > 300 с → killed · «Столкновение» retry 2 / 3'}
],
log:{files:['_gw_run.log','_gw_run.log.err','_gw_autostart.log','tv_debug.log'], tail:'последние 64 КБ · poll-строки ТВ отфильтрованы', lines:[
 {t:'12:30:00', lvl:'ok', text:'watchdog: gateway=True torr=True jackett=True (nothing to do)'},
 {t:'—', lvl:'ok', text:'Serving cached catalog: 317 titles, age 64h (max 168h)'},
 {t:'—', lvl:'ok', text:'prepare: running S01E04 720p→h264 62% eta 6m (budget 13.8/40 GB, free 212 GB)'},
 {t:'—', lvl:'warn', text:'warning: umedia 429 RateLimited — backoff 60s (direct)'},
 {t:'12:31:08', lvl:'ok', text:'[localhost] INFO resolve S01E03 ok 0.6s'},
 {t:'12:31:10', lvl:'ok', text:'[localhost] INFO first-frame 1.8s'},
 {t:'—', lvl:'err', text:'warning: prepare: converter stalled >300s — killed (retry 2/3) «Столкновение»'}
]}
},
{
id:'infobrain', name:'INFOBRAIN · ROAMit', short:'RT', typeLabel:'Стенд разработчика · rtserver + MySQL · тикеты Mantis',
status:'idle', statusText:'Остановлен', statusDetail:'rtserver.flg остался после taskkill — при старте будет ложная «авария» · MySQL80 работает',
guardMode:'Нет', guard:'сторожа нет · crash guard: rtserver.flg остался после taskkill — при старте будет ложная «авария» · MySQL80 работает',
uptime:'—', restarts:'—', lastRestart:'14.08 · падение rtserver (terminated unexpectedly)', last:'вчера 18:20 · rtserver остановлен (kill_servers.bat)',
restartHint:'wscript progs/silent_server_roamit.vbs · ждём LISTEN :4711 · перед стартом удалить .flg с событием «остановлен оператором»',
bars:'gggggg..................',
actions:[
 {label:'Запустить rtserver', kind:'primary', confirm:{body:'Сначала удалим crashguards/rtserver.flg (иначе ложная «авария» и письмо админу), затем wscript progs/silent_server_roamit.vbs. Ждём LISTEN :4711.', verb:'Запустить'}},
 {label:'Остановить (taskkill)', kind:'danger', confirm:{body:'Стоп только жёсткий: taskkill /IM rtserver.exe /F. Флаг crashguards/rtserver.flg останется — модуль удалит его и запишет событие «остановлен оператором», иначе при следующем старте будет ложная «авария».', verb:'Остановить'}},
 {label:'Движок по DISPID', kind:'default', confirm:{body:'rtdisp -I 1 (rtprechk) откроется отдельной консолью и зарегистрируется в сервере как задача. Сервер должен быть запущен — сейчас порт 4711 не слушает.', verb:'Запустить'}},
 {label:'Хвост rtserver.log', kind:'default'},
 {label:'Очистить data/work', kind:'danger', confirm:{body:'3388 файлов. Удаление по маске однажды снесло чужие данные — только по явному списку, сначала dry-run.', verb:'Показать список'}}
],
procs:[
 {name:'rtserver.exe · порт 4711', detail:'процесса нет · порт не слушает · последний статус вчера 18:00: Connections 2, Active 0, Pending 0', state:'остановлен', s:'idle'},
 {name:'crashguards/rtserver.flg', detail:'есть при остановленном процессе = «аварийное завершение» · создан вчера 09:02 · остался после kill_servers.bat', state:'остался', s:'warn'},
 {name:'MySQL80 · localhost:3306', detail:'Running · DSN ROAMit (32-bit) · схема roamit, 416 таблиц RT_* · дамп 1,35 ГБ', state:'работает', s:'ok'},
 {name:'Oracle XE 21c', detail:'службы Manual · остановлены · второй стенд, ~1,6 ГБ RAM', state:'выкл', s:'idle'},
 {name:'Движки rtdisp / rtfldisp', detail:'не запущены · DISPID 1 prechk · 8 verify · 20 pickup · регистрируются в TASKS сервера', state:'нет', s:'idle'},
 {name:'Last Activity Monitor', detail:'LAST_ACTIVITY_TIMEOUT 3600 с · только письмо, не рестарт · SMTP офлайн: DNS email.comfone.com', state:'письмо ✗', s:'warn'},
 {name:'GUI VAC / VQC', detail:'без сервера молча закрывается · VAC.exe roamit localhost 4711', state:'закрыт', s:'idle'}
],
counters:[
 {label:'Очередь RT_FILEQ', value:'0', sub:'prechk 0 · verify 0 · pickup 0'},
 {label:'data/in', value:'3', sub:'файла ждут сервер'},
 {label:'data/work', value:'3388', sub:'файлов · чистить по списку', s:'warn'},
 {label:'failed/in', value:'12', sub:'за неделю · RC 39 ×4', s:'warn'},
 {label:'ERROR за час', value:'0', sub:'сервер остановлен'},
 {label:'syslog', value:'1,4 ГБ', sub:'rollover 1024 КБ · не читать целиком'}
],
table:{title:'RT_TASKALERT · последние записи', grid:'110px 70px 90px 120px 2fr', cols:['TS','SYSNAME','TASK','MSGTYPE','Текст'], rows:[
 [{t:'вчера 09:02',mono:true}, {t:'KSA',mono:true}, {t:'rtserver',mono:true}, {t:'1 startup',s:'ok',mono:true}, 'Server started, port 4711, license OK'],
 [{t:'14.08 11:47',mono:true}, {t:'KSA',mono:true}, {t:'rtserver',mono:true}, {t:'3 abnormal',s:'err',mono:true}, 'rtserver KSA terminated unexpectedly (crash guard flag found)'],
 [{t:'14.08 11:47',mono:true}, {t:'KSA',mono:true}, {t:'rtserver',mono:true}, {t:'9 alert',s:'warn',mono:true}, 'Admin e-mail failed: cannot resolve email.comfone.com'],
 [{t:'12.08 15:30',mono:true}, {t:'KSA',mono:true}, {t:'rtprechk',mono:true}, {t:'9 alert',s:'warn',mono:true}, 'Last activity timeout 3600 s exceeded (task idle)'],
 [{t:'05.08 10:00',mono:true}, {t:'KSA',mono:true}, {t:'rtserver',mono:true}, {t:'10 license',s:'warn',mono:true}, 'License stamp: local build, valid until 31.12.2026']
]},
vars:[
 {k:'OWN_PMNID', v:'CHECF', apply:'restart', src:'roamit.ini'},
 {k:'DB · USER', v:'ROAMIT · dcuser', apply:'restart', src:'roamit.ini', hot:true, flag:'меняют при переключении MySQL ↔ Oracle XE · тест-коннект'},
 {k:'PASSWORD', v:'', secret:true, apply:'restart', src:'roamit.ini · скремблирован (sodb.c:102)'},
 {k:'LICENSE', v:'', secret:true, apply:'locked', src:'roamit.ini', flag:'штамп локальной сборки · ошибки видны в rtserver.log'},
 {k:'PREFIX', v:'RT_', apply:'restart', src:'roamit.ini'},
 {k:'LOGFILE_DIRECTORY · SYSTEM_LOGFILE_DIRECTORY', v:'data\\log\\ · data\\syslog\\', apply:'restart', src:'roamit.ini', flag:'путь с \\ в конце'},
 {k:'SERVER_PORT', v:'4711', apply:'restart', src:'RT_SYSPARM', flag:'в docs/module-map.md опечатка 4117'},
 {k:'LAST_ACTIVITY_TIMEOUT', v:'3600 с', apply:'restart', src:'RT_SYSPARM', hot:true, flag:'отрицательное = выкл · письмо, не рестарт'},
 {k:'STATUS_REPORT_FREQ', v:'3600 с · ключ -s', apply:'restart', src:'RT_SYSPARM'},
 {k:'LOGFILE_ROLLOVER · LOGFILE_BUFFER', v:'1024 КБ · 64', apply:'restart', src:'RT_SYSPARM'},
 {k:'ROAMITADMIN · SMTP*', v:'admin@comfone.com · email.comfone.com', apply:'restart', src:'RT_SYSPARM', flag:'офлайн — DNS-ошибка, некритично'},
 {k:'SMTPPWD', v:'', secret:true, apply:'locked', src:'RT_SYSPARM'},
 {k:'VAC_DB_HOST · PORT · USER · PWD', v:'localhost · 3306 · dcuser · ', secret:true, apply:'manual', src:'tests/shared/db.py:14'}
],
events:[
 {t:'вчера', lvl:'warn', kind:'guard', src:'crashguard', text:'18:20 rtserver остановлен через kill_servers.bat — rtserver.flg остался'},
 {t:'вчера', lvl:'ok', kind:'sys', src:'rtserver.log', text:'18:00 Connections: 2; Active commands: 0; Pending: 0 · Allocated memory 41 208 KB'},
 {t:'вчера', lvl:'warn', kind:'biz', src:'RT_FILEQ', text:'14:35 rtprechk: CDNORTCEASTM00123 → failed/in (RC 39, PMN NORTC) — тикет 0418377'},
 {t:'вчера', lvl:'ok', kind:'guard', src:'RT_TASKALERT', text:'09:02 startup: Server started, port 4711, license OK'},
 {t:'14.08', lvl:'err', kind:'guard', src:'RT_TASKALERT', text:'11:47 abnormal: rtserver KSA terminated unexpectedly'},
 {t:'14.08', lvl:'warn', kind:'err', src:'rtserver.log', text:'11:47 ERROR: SMTP send failed — cannot resolve email.comfone.com'}
],
log:{files:['rtserver.log','rtprechk · data/log/CHECFNORTC','syslog (1,4 ГБ)'], tail:'tail по байтам: последние 64 КБ через Seek, файл целиком не читаем · rollover 1024 КБ', lines:[
 {t:'04.09 18:00', lvl:'ok', text:'20260904.180001 INFO: Connections: 2; Active commands: 0; Pending commands: 0'},
 {t:'04.09 18:00', lvl:'ok', text:'20260904.180001 INFO: Allocated memory: 41208 KB'},
 {t:'04.09 14:35', lvl:'ok', text:'20260904.143512 INFO: TASKS: rtprechk 0, 09, Waiting for connect'},
 {t:'04.09 09:02', lvl:'ok', text:'20260904.090203 INFO: Server started, listening on 4711'},
 {t:'04.09 09:02', lvl:'ok', text:'20260904.090203 INFO: License OK (local build stamp)'},
 {t:'14.08 11:47', lvl:'err', text:'20260814.114701 ERROR: rtserver KSA terminated unexpectedly (crash guard flag found)'},
 {t:'14.08 11:47', lvl:'err', text:'20260814.114702 ERROR: SMTP: cannot resolve email.comfone.com'}
]},
tickets:{
skills:['/task-understanding','/implementation-plan','/mini-results','/ticket-results','/deep-review'],
claudeMode:'gui', prompts:[
 {id:'goal', label:'▶ Выполнить тикет', res:'Work results/{id}/ · Results EN + RU · Claude-review EN · патч', text:'/goal выполни данный тикет. Проведи Live тестирование. После выполнения вызови 3 волны workflow скептиков на Opus.\nПо результатам работы сделай подпапку с номером тикета в папке Work results и в этой подпапке сформируй Results на английском и русском языках + Claude-review на английском + патч в work results.'},
 {id:'final', label:'Сопроводительный текст', res:'1 предложение RU + EN: «Теперь… Изменения протестированы.»', text:'Сопроводительный текст 1 предложение на русском и английском формата:\n\nТеперь...\n\nИзменения протестированы.'}
],
items:[
 {id:'0418203', summary:'RCC: preloaded files shown twice in Error Handling', category:'RCC', mantis:'assigned', local:'implementing', branch:'GUI · 418203', handler:'dev1', reporter:'support-nordic', priority:'normal · minor', submitted:'28.08.2026', updated:'04.09.2026',
  desc:'В RCC → Error Handling предзагруженные файлы отображаются дважды после повторного открытия окна. Воспроизводится на стенде с дампом от 27.08, PMN NORTC.',
  notes:[{a:'support-nordic', ts:'03.09.2026 10:12', text:'Reproduced on test PMN NORTC with file CDNORTCEASTM00123; attached rtprechk log'},{a:'dev1', ts:'04.09.2026 09:40', text:'Причина — двойной вызов RefreshList() из OnInitDialog и OnTimer. Патч в ветке 418203, жду прогон tests/gui.'}],
  links:[{k:'ветка', v:'GUI · 418203'},{k:'патч', v:'Work results/0418203/rcc_errhandling.patch'},{k:'вложения', v:'rtprechk_20260903.log · errhandling.png'}],
  runs:[{skill:'/task-understanding', s:'ok', when:'02.09 14:10', res:'Plans/0418203-understanding.md'},{skill:'/implementation-plan', s:'ok', when:'03.09 11:02', res:'Plans/0418203-plan.md'},{skill:'/deep-review', s:'idle', when:'—', res:'не запускался'}]},
 {id:'0418377', summary:'rtprechk: RAP for TD file rejected with RC 39 (PMN NORTC)', category:'rtprechk', mantis:'new', local:'queued', branch:'—', handler:'—', reporter:'support-nordic', priority:'high · major', submitted:'03.09.2026', updated:'03.09.2026',
  desc:'Файл CDNORTCEASTM00123 отклоняется предпроверкой с RC 39 при валидной, по словам партнёра, конфигурации PMN NORTC в RT_PMNDCH.',
  notes:[{a:'support-nordic', ts:'03.09.2026 10:12', text:'Reproduced on test PMN NORTC with file CDNORTCEASTM00123; attached rtprechk log'}],
  links:[{k:'файл', v:'data/failed/in/CDNORTCEASTM00123'},{k:'лог движка', v:'data/log/CHECFNORTC/rtprechk_20260904.log'}],
  runs:[]},
 {id:'0418540', summary:'Aggregation delay parameter ignored after restart', category:'rtdisp', mantis:'resolved', local:'delivered', branch:'ROAMit · 418540', handler:'dev1', reporter:'support-ch', priority:'normal · minor', submitted:'21.08.2026', updated:'02.09.2026',
  desc:'После рестарта rtdisp параметр AGGR_DELAY из RT_PARAM читался до загрузки RT_DISPCONF — применялось значение по умолчанию.',
  notes:[{a:'dev1', ts:'02.09.2026 16:05', text:'Delivered: патч + Results EN/RU (docx), тест tests/rtdisp/test_aggr_delay.py'}],
  links:[{k:'патч', v:'Work results/0418540/rtdisp_aggr.patch'},{k:'docx', v:'Work results/0418540/Results_EN.docx · Results_RU.docx'}],
  runs:[{skill:'/ticket-results', s:'ok', when:'02.09 15:30', res:'Results_EN.docx · Results_RU.docx'},{skill:'/deep-review', s:'ok', when:'02.09 15:58', res:'review: 2 замечания, исправлены'}]}
]}
},
{
id:'parking', name:'Бот паркинга 7.57', short:'PK', typeLabel:'Telegram-бот · long polling · общий сторож с Print Studio',
status:'err', statusText:'Нет связи с Telegram', statusDetail:'3 сут · 37 720 попыток · процесс жив, сторож проверяет только процесс · прокси не задан',
guardMode:'watchdog.py (общий)', guard:'проверяет только наличие процесса, health нет — считает бота здоровым · Telegram недоступен без прокси',
uptime:'3д 02ч', restarts:'0', lastRestart:'02.09 10:08 · сторож, 3 неудачи', last:'12:41 · Связи с Telegram нет уже 4430 мин',
restartHint:'taskkill /PID 31244 /F → сторож поднимет за ~90 с · «поднимается…» до строки «Бот @… запущен» в bot.log · run.bat не запускать',
bars:'rrrrrrrrrrrrrrrrrrrrrrrr',
actions:[
 {label:'Перезапустить', kind:'primary', confirm:{body:'taskkill /PID 31244 /F — сторож поднимет бота за ~90 с. Защита от второй копии: run.bat не запущен (иначе 409 и бесконечная петля). Без прокси связь не восстановится.', verb:'Перезапустить'}},
 {label:'Прокси для процесса', kind:'default', confirm:{body:'Добавить HTTPS_PROXY=http://127.0.0.1:10809 в команду запуска parking_bot в BOTS (watchdog.py:120-132) и перезапустить сторож по инструкции в шапке. Затронет и Print Studio.', verb:'Добавить и перезапустить'}},
 {label:'Заявки без решения (4)', kind:'default'},
 {label:'Экспорт CSV', kind:'default'},
 {label:'Остановить насовсем', kind:'danger', confirm:{body:'Команды стоп нет: удалить запись из BOTS в watchdog.py и перезапустить сторож. 4 заявителя останутся без приветствия — 5-минутное окно потеряно.', verb:'Остановить'}}
],
procs:[
 {name:'Процесс parking_bot.py', detail:'PID 31244 · запущен 02.09 10:08 сторожем · python.exe -u · stdout → watchdog.out (0 байт)', state:'жив', s:'ok'},
 {name:'Связь с Telegram', detail:'нет с 02.09 10:41 · 4430 мин · 37 720 попыток · WARNING каждые ~2,3 мин · единственный источник — bot.log', state:'нет 3 сут', s:'err'},
 {name:'Прокси 127.0.0.1:10808 / 10809', detail:'слушают, curl через прокси → 302 · у процесса бота HTTPS_PROXY не задан', state:'не подключён', s:'warn'},
 {name:'Сторож pcb_watchdog', detail:'каждые 30 с · health=None: живость = наличие процесса · 3 неудачи → kill + start · коды выхода не различает', state:'слепое пятно', s:'warn'},
 {name:'run.bat', detail:'запасной режим с видимой консолью · не запущен · одновременно со сторожем недопустим (409)', state:'выкл', s:'idle'},
 {name:'parking.db', detail:'57 КБ · schema v4 · читать только ?mode=ro · бэкап parking.db.bak-v2 вручную', state:'ок', s:'ok'}
],
counters:[
 {label:'Заявки без решения', value:'4', sub:'SLA 5 мин — окно потеряно', s:'err'},
 {label:'Объявления на модерации', value:'1', sub:'ads pending'},
 {label:'Реестр мест', value:'5', sub:'владельцев 5 · не в чате 0'},
 {label:'WARNING за сутки', value:'620', sub:'все — «связи нет»', s:'warn'},
 {label:'Перезапусков', value:'0', sub:'за сутки · 96 за 26 дней'},
 {label:'Последнее действие', value:'02.09', sub:'10:39 · events MAX(ts)'}
],
table:{title:'events · последние (parking.db, read-only)', grid:'110px 170px 130px 2fr', cols:['TS','kind','user','details'], rows:[
 [{t:'02.09 10:39',mono:true}, {t:'join_request',mono:true,s:'warn'}, '@ivan_k', 'заявка в чат «Паркинг 7.57» — приветствие не отправлено'],
 [{t:'02.09 09:12',mono:true}, {t:'ad_published',mono:true,s:'ok'}, '@olga_m', 'сдам 2-14, 120 BYN/мес → тема «Объявления» 4876'],
 [{t:'01.09 21:40',mono:true}, {t:'spot_recorded',mono:true,s:'ok'}, '@den_v', '3-14 · auto · confidence high'],
 [{t:'01.09 21:40',mono:true}, {t:'approved_by_button',mono:true,s:'ok'}, 'admin', '@den_v принят в чат'],
 [{t:'31.08 12:00',mono:true}, {t:'ad_mirrored',mono:true,s:'ok'}, 'bot', '→ зеркало -1002664677469, тема 2'],
 [{t:'30.08 09:15',mono:true}, {t:'reply_forwarded',mono:true}, '@sergey_p', 'вопрос про пропуск → админу']
]},
vars:[
 {k:'bot_token', v:'', secret:true, apply:'restart', src:'config.json', flag:'только «задан / не задан» · getMe при старте'},
 {k:'admin_chat_id', v:'6052356526 (из БД; в JSON 0)', apply:'live', src:'config.json · meta · кнопка /id', hot:true},
 {k:'ads.chat_id · ads.topic_id', v:'-1001906571634 · 4876', apply:'live', src:'config.json · /topic', hot:true},
 {k:'ads.mirror_chat_id · mirror_topic_id', v:'-1002664677469 · 2 (только в БД)', apply:'live', src:'meta · /mirror'},
 {k:'ads.mode', v:'approve', apply:'restart', src:'config.json', flag:'auto = публикация без модерации — подтверждение'},
 {k:'ads.min_length · ads.show_last', v:'80 · 5', apply:'restart', src:'config.json'},
 {k:'auto_approve.enabled · min_confidence', v:'true · medium', apply:'restart', src:'config.json'},
 {k:'auto_approve.max_spot_number · min_floor · max_floor', v:'1000 · 1 · 4', apply:'restart', src:'config.json'},
 {k:'auto_approve.confirm_text', v:'Место {spot} записано, заявка одобрена', apply:'restart', src:'config.json', flag:'шаблон с {spot} — пробный .format()'},
 {k:'greeting_text', v:'Здравствуйте! Назовите номер машиноместа…', apply:'restart', src:'config.json', hot:true},
 {k:'limits.messages_per_hour', v:'10', apply:'restart', src:'config.json'},
 {k:'poll_timeout', v:'30', apply:'restart', src:'config.json'},
 {k:'HTTPS_PROXY (процесса)', v:'не задан', apply:'manual', src:'watchdog.py BOTS', hot:true, flag:'Telegram с этой машины доступен только через 127.0.0.1:10809 — бот прокси не настраивает'},
 {k:'meta.offset', v:'88214', apply:'locked', src:'parking.db', flag:'правка = повторная обработка → двойные приветствия'}
],
events:[
 {t:'12:41', lvl:'err', kind:'err', src:'bot.log', text:'Связи с Telegram нет уже 4430 мин (37 720 попыток) — процесс жив, сторож молчит'},
 {t:'02.09', lvl:'err', kind:'err', src:'bot.log', text:'10:41 Нет связи с Telegram: read timeout → повтор каждые 5 с'},
 {t:'02.09', lvl:'warn', kind:'biz', src:'events', text:'10:39 join_request @ivan_k — приветствие не отправлено, окно 5 мин потеряно'},
 {t:'02.09', lvl:'ok', kind:'guard', src:'watchdog', text:'10:08 parking_bot: перезапуск после 3 неудач · PID 31244 · «Бот @ParkingPilot10Bot запущен»'},
 {t:'01.09', lvl:'ok', kind:'biz', src:'events', text:'21:40 spot_recorded 3-14 (auto, high) → заявка @den_v одобрена'},
 {t:'23.08', lvl:'err', kind:'guard', src:'bot.log', text:'409 Conflict: вторая копия (run.bat + сторож) → код 1, сторож зациклился'}
],
log:{files:['bot.log','watchdog.log','watchdog.out (0 байт)'], tail:'последние 64 КБ · «связи нет» схлопывается в одну строку с счётчиком', lines:[
 {t:'12:41:03', lvl:'warn', text:'WARNING  Связи с Telegram нет уже 4430 мин (37720 попыток)'},
 {t:'12:38:44', lvl:'warn', text:'WARNING  Связи с Telegram нет уже 4428 мин (37700 попыток)'},
 {t:'12:36:25', lvl:'warn', text:'WARNING  Связи с Telegram нет уже 4425 мин (37680 попыток)'},
 {t:'02.09 10:41', lvl:'err', text:'WARNING  Нет связи с Telegram: The read operation timed out; повтор через 5 с'},
 {t:'02.09 10:39', lvl:'ok', text:'INFO     Заявка на вступление: @ivan_k (Паркинг 7.57 (Пилотная 10))'},
 {t:'02.09 10:08', lvl:'ok', text:'INFO     Бот @ParkingPilot10Bot запущен, offset 88214'},
 {t:'02.09 10:08', lvl:'err', text:'[watchdog] parking_bot: 3 неудач подряд — перезапуск'}
]}
}
];
