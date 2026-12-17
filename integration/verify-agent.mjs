#!/usr/bin/env node
// Быстрая проверка агента по контракту (integration/CONTRACT.md).
//
//   node verify-agent.mjs http://127.0.0.1:8181 [--token XXX] [--log bot.log]
//
// Печатает замечания теми же кодами, что покажет приложение в Настройках.
// Ничего не меняет: PUT и POST не вызываются, потому что у них есть побочный
// эффект. Проверка нужна для быстрого цикла; окончательный судья — таблица
// агентов в самом приложении.

const args = process.argv.slice(2);
const base = (args.find((a) => !a.startsWith('--')) || '').replace(/\/+$/, '');
const token = argOf('--token');
const logFile = argOf('--log');
const strict = args.includes('--strict');

function argOf(name) {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : null;
}

if (!base) {
  console.error('укажите адрес агента: node verify-agent.mjs http://127.0.0.1:8181');
  process.exit(2);
}

const STATUS = ['err', 'degraded', 'suspect', 'ok', 'idle'];
const EV_LEVEL = ['ok', 'warn', 'err'];
const EV_KIND = ['guard', 'err', 'biz', 'sys'];
const APPLY = ['live', 'restart', 'reload', 'manual', 'locked'];
const ACT_KIND = ['primary', 'default', 'danger'];
const VTYPE = ['string', 'int', 'bool', 'url', 'chat_id', 'path'];
const PLACEHOLDER = ['', '—', '-', 'нет', 'none', 'n/a', 'null'];
const HEALTH = new Set([...'goyr.']);
const LIMIT = {
  status_text: 40, status_detail: 200, restart_hint: 300, guard: 120,
  event_text: 500, event_src: 32, action_label: 60, confirm_body: 500,
  confirm_verb: 30, proc: 120, counter: 80, cell: 200, var_meta: 120,
};

const found = [];
const notes = [];
const add = (code, field, hint) => found.push({ code, field, hint });
const note = (s) => notes.push(s);

const isPlaceholder = (v) => typeof v === 'string' && PLACEHOLDER.includes(v.trim().toLowerCase());
const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

function checkText(v, field, limit, codeMissing) {
  if (v === undefined || v === null || v === '') {
    if (codeMissing) add(codeMissing, field);
    return;
  }
  if (typeof v !== 'string') return add('text_truncated', field, 'ожидалась строка');
  if ([...v].length > limit) add('text_truncated', field, `> ${limit} символов`);
}

function checkNumber(v, field) {
  if (v === undefined || v === null) return;
  if (isPlaceholder(v)) return add('number_placeholder', field, 'прочерк вместо числа: лучше не присылать поле');
  if (typeof v !== 'number') add('number_expected', field);
}

function checkTs(v, field, code) {
  if (v === undefined || v === null) return;
  if (typeof v !== 'string' || Number.isNaN(Date.parse(v))) add(code, field, 'ожидалось время ISO 8601 со смещением');
}

async function get(path, { timeout = 5000 } = {}) {
  const url = `${base}${path}`;
  const t0 = Date.now();
  const headers = token ? { 'X-PC-Token': token } : {};
  const res = await fetch(url, { headers, signal: AbortSignal.timeout(timeout) });
  const buf = Buffer.from(await res.arrayBuffer());
  const ms = Date.now() - t0;
  let json = null;
  try { json = JSON.parse(buf.toString('utf-8')); } catch { /* оставим null */ }
  return { res, json, bytes: buf.length, ms };
}

// ------------------------------------------------------------- транспорт

function checkBase() {
  let u;
  try { u = new URL(base); } catch { return add('transport', 'url', 'адрес не разбирается'); }
  if (u.protocol !== 'http:') add('transport', 'url', 'разрешён только http://');
  if (!['127.0.0.1', 'localhost', '[::1]', '::1'].includes(u.hostname)) {
    add('transport', 'url', `хост ${u.hostname} не петлевой — манифест не загрузится`);
  }
  if (u.username || u.password) add('transport', 'url', 'userinfo в адресе запрещён');
}

// --------------------------------------------------------------- разделы

async function checkStatus() {
  const { res, json, bytes, ms } = await get('/status');
  if (!res.ok) return add('status', '/status', `HTTP ${res.status}`);
  if (!isObj(json)) return add('status', '/status', 'ожидался объект');
  if (bytes > 1_048_576) add('status', '/status', 'ответ больше 1 МБ — приложение его отбросит');
  if (ms > 2000) add('status', '/status', `ответ ${ms} мс, бюджет 2000 мс — кэшируйте проверки`);
  else note(`/status отвечает за ${ms} мс`);
  const contractHdr = res.headers.get('x-pc-contract');
  if (!contractHdr) {
    if (strict) add('contract', 'X-PC-Contract', 'рекомендуется заголовок X-PC-Contract: 1');
    else note('заголовок X-PC-Contract не передан (считается 1)');
  } else if (!/^\d+$/.test(contractHdr.trim())) {
    add('contract', 'X-PC-Contract', `некорректная версия контракта «${contractHdr}»`);
  } else {
    note(`X-PC-Contract: ${contractHdr.trim()}`);
  }

  if (!STATUS.includes(json.status)) add('status_unknown', 'status', `«${json.status}» — не одно из ${STATUS.join(', ')}`);
  checkText(json.status_text, 'status_text', LIMIT.status_text, 'status_text_missing');
  if (typeof json.status_text === 'string' && json.status_text.trim().split(/\s+/).length > 3) {
    add('status_text_long', 'status_text', 'больше трёх слов');
  }
  checkText(json.status_detail, 'status_detail', LIMIT.status_detail);
  checkText(json.restart_hint, 'restart_hint', LIMIT.restart_hint);
  checkTs(json.ts, 'ts', 'ts_invalid');
  checkNumber(json.uptime_sec, 'uptime_sec');
  checkNumber(json.restarts_24h, 'restarts_24h');

  if (json.guard !== undefined && json.guard !== null) {
    if (!isObj(json.guard)) add('guard_placeholder', 'guard', 'ожидался объект { mode, text } или null');
    else {
      if (isPlaceholder(json.guard.mode) || isPlaceholder(json.guard.text)) add('guard_placeholder', 'guard');
      checkText(json.guard.text, 'guard.text', LIMIT.guard);
    }
  }

  if (json.last_restart !== undefined && json.last_restart !== null) {
    if (!isObj(json.last_restart) || !json.last_restart.ts) add('last_restart_no_ts', 'last_restart');
    else checkTs(json.last_restart.ts, 'last_restart.ts', 'ts_invalid');
  }

  const h = json.health_24h;
  if (h !== undefined && h !== null) {
    if (typeof h !== 'string' || [...h].length !== 24) {
      add('health_invalid', 'health_24h', `нужно ровно 24 символа, пришло ${typeof h === 'string' ? [...h].length : typeof h}`);
    } else if ([...h].some((c) => !HEALTH.has(c))) {
      add('health_invalid', 'health_24h', 'допустимы только g o y r .');
    }
  }

  if (json.procs !== undefined && json.procs !== null) {
    const ids = new Set();
    if (!Array.isArray(json.procs)) add('proc_invalid', 'procs', 'ожидался массив');
    else json.procs.forEach((p, i) => {
      if (!isObj(p)) return add('proc_invalid', `procs[${i}]`);
      if (p.level !== undefined && !STATUS.includes(p.level)) add('proc_level_unknown', `procs[${i}].level`, `«${p.level}»`);
      checkText(p.name, `procs[${i}].name`, LIMIT.proc);
      checkText(p.detail, `procs[${i}].detail`, LIMIT.proc);
      checkText(p.next_step, `procs[${i}].next_step`, LIMIT.proc);
      if (p.id != null) {
        if (typeof p.id !== 'string' || !/^[a-z][a-z0-9_-]{0,63}$/i.test(p.id) || ids.has(p.id.toLowerCase())) {
          add('proc_id_invalid', `procs[${i}].id`);
        } else ids.add(p.id.toLowerCase());
      }
      if (p.checked_at != null && (typeof p.checked_at !== 'string' || p.checked_at.length > 48
          || !/T.*(?:Z|[+-]\d\d:\d\d)$/i.test(p.checked_at) || !Number.isFinite(Date.parse(p.checked_at)))) {
        add('proc_checked_at_invalid', `procs[${i}].checked_at`);
      }
      if (p.fresh_for_sec != null && (!Number.isInteger(p.fresh_for_sec) || p.fresh_for_sec < 1 || p.fresh_for_sec > 0xffffffff)) {
        add('proc_fresh_for_invalid', `procs[${i}].fresh_for_sec`);
      }
    });
  }
  return json;
}

async function checkEvents() {
  const { res, json } = await get('/events?limit=200');
  if (res.status === 404) return note('/events не реализован — приложение просто не покажет ленту');
  if (!res.ok) return add('events', '/events', `HTTP ${res.status}`);
  if (!Array.isArray(json)) return add('events', '/events', 'ожидался массив');
  json.forEach((e, i) => {
    if (!isObj(e)) return add('event_text_missing', `events[${i}]`, 'ожидался объект');
    checkTs(e.ts, `events[${i}].ts`, 'event_ts_invalid');
    if (e.level !== undefined && !EV_LEVEL.includes(e.level)) add('event_level_unknown', `events[${i}].level`, `«${e.level}»`);
    if (e.kind !== undefined && !EV_KIND.includes(e.kind)) add('event_kind_unknown', `events[${i}].kind`, `«${e.kind}»`);
    checkText(e.text, `events[${i}].text`, LIMIT.event_text, 'event_text_missing');
    checkText(e.src, `events[${i}].src`, LIMIT.event_src);
    if (typeof e.dedupe === 'string' && e.dedupe.startsWith('pc:')) {
      add('dedupe_reserved', `events[${i}].dedupe`, 'префикс pc: занят приложением');
    }
  });
  // since обязан сужать выдачу
  if (json.length) {
    const future = new Date(Date.now() + 86400000).toISOString();
    const { json: empty } = await get(`/events?limit=200&since=${encodeURIComponent(future)}`);
    if (Array.isArray(empty) && empty.length) add('events', '/events?since', 'since не сужает выдачу');
  }
  note(`/events: ${Array.isArray(json) ? json.length : 0} записей`);
}

async function checkVars() {
  const { res, json } = await get('/vars');
  if (res.status === 404) return note('/vars не реализован — вкладка переменных будет пустой');
  if (!res.ok) return add('vars', '/vars', `HTTP ${res.status}`);
  if (!Array.isArray(json)) return add('vars', '/vars', 'ожидался массив');
  json.forEach((v, i) => {
    if (!isObj(v)) return add('var_name_missing', `vars[${i}]`);
    if (!v.name) add('var_name_missing', `vars[${i}].name`);
    checkText(v.name, `vars[${i}].name`, LIMIT.var_meta);
    checkText(v.flag, `vars[${i}].flag`, LIMIT.var_meta);
    checkText(v.source, `vars[${i}].source`, LIMIT.var_meta);
    if (v.apply !== undefined && !APPLY.includes(v.apply)) add('var_apply_unknown', `vars[${i}].apply`, `«${v.apply}»`);
    if (v.type !== undefined && v.type !== null) {
      const t = String(v.type);
      if (!VTYPE.includes(t) && !t.startsWith('enum:')) add('var_type_unknown', `vars[${i}].type`, `«${t}»`);
    }
    if (v.secret === true && v.value !== null && v.value !== undefined) {
      add('secret_leak', `vars[${i}].value`, 'секрет обязан отдаваться как null — это утечка');
    }
    if (typeof v.secret !== 'boolean' && v.secret !== undefined) add('bool_expected', `vars[${i}].secret`);
    if (typeof v.hot !== 'boolean' && v.hot !== undefined) add('bool_expected', `vars[${i}].hot`);
    if (typeof v.writable !== 'boolean' && v.writable !== undefined) add('bool_expected', `vars[${i}].writable`);
    if ((v.apply === 'manual' || v.apply === 'locked') && v.writable === true) {
      add('vars', `vars[${i}].writable`, 'для manual и locked должно быть false');
    }
  });
  note(`/vars: ${json.length} переменных, секретов ${json.filter((v) => v && v.secret).length}`);
}

async function checkActions() {
  const { res, json } = await get('/actions');
  if (res.status === 404) return note('/actions не реализован — кнопок у модуля не будет');
  if (!res.ok) return add('actions', '/actions', `HTTP ${res.status}`);
  if (!Array.isArray(json)) return add('actions', '/actions', 'ожидался массив');
  let primary = 0;
  json.forEach((a, i) => {
    if (!isObj(a)) return add('action_label_missing', `actions[${i}]`);
    if (typeof a.id !== 'string' || !/^[\x20-\x7E]+$/.test(a.id)) add('action_id_non_ascii', `actions[${i}].id`);
    checkText(a.label, `actions[${i}].label`, LIMIT.action_label, 'action_label_missing');
    if (a.kind !== undefined && !ACT_KIND.includes(a.kind)) add('action_kind_unknown', `actions[${i}].kind`, `«${a.kind}»`);
    if (a.kind === 'primary') primary += 1;
    if ((a.kind === 'primary' || a.kind === 'danger')) {
      if (!isObj(a.confirm) || !a.confirm.body) add('confirm_missing', `actions[${i}].confirm`, 'обязателен для primary и danger');
      else {
        checkText(a.confirm.body, `actions[${i}].confirm.body`, LIMIT.confirm_body);
        checkText(a.confirm.verb, `actions[${i}].confirm.verb`, LIMIT.confirm_verb);
      }
    }
    checkNumber(a.timeout_sec, `actions[${i}].timeout_sec`);
  });
  if (primary > 1) add('actions', '/actions', `primary должна быть одна, найдено ${primary}`);
  note(`/actions: ${json.length} действий`);
}

async function checkJobs() {
  const { res, json } = await get('/jobs');
  if (res.status === 404) return note('/jobs не реализован (опционально, нужен для перезахвата долгих job)');
  if (!res.ok) return add('jobs', '/jobs', `HTTP ${res.status}`);
  if (!Array.isArray(json)) return add('jobs', '/jobs', 'ожидался массив');
  const JOB_STATES = ['running', 'done', 'failed'];
  json.forEach((j, i) => {
    if (!isObj(j)) return add('jobs', `jobs[${i}]`, 'ожидался объект { job, action, state }');
    if (typeof j.job !== 'string' || !j.job.trim()) add('jobs', `jobs[${i}].job`, 'требуется непустой id задания');
    if (typeof j.action !== 'string' || !j.action.trim()) add('jobs', `jobs[${i}].action`, 'требуется id действия');
    if (j.state !== undefined && !JOB_STATES.includes(j.state)) add('job_state_unknown', `jobs[${i}].state`, `«${j.state}»`);
    checkTs(j.started, `jobs[${i}].started`, 'ts_invalid');
  });
  note(`/jobs: ${json.length} активных заданий`);
}

async function checkData() {
  const { res, json } = await get('/data');
  if (res.status === 404) return note('/data не реализован — счётчиков и таблицы не будет');
  if (!res.ok) return add('data', '/data', `HTTP ${res.status}`);
  if (!isObj(json)) return add('data', '/data', 'ожидался объект');
  const cs = json.counters;
  if (cs !== undefined && cs !== null) {
    if (!Array.isArray(cs)) add('counter_invalid', 'counters', 'ожидался массив');
    else cs.forEach((c, i) => {
      if (!isObj(c) || c.label === undefined || c.value === undefined) return add('counter_invalid', `counters[${i}]`, 'нужны label и value');
      checkText(c.label, `counters[${i}].label`, LIMIT.counter);
      checkText(c.sub, `counters[${i}].sub`, LIMIT.counter);
      if (c.level !== undefined && c.level !== null && !STATUS.includes(c.level)) add('counter_level_unknown', `counters[${i}].level`, `«${c.level}»`);
    });
  }
  const t = json.table;
  if (t !== undefined && t !== null) {
    if (!isObj(t) || !Array.isArray(t.columns) || !Array.isArray(t.rows)) {
      add('row_invalid', 'table', 'нужны columns и rows массивами');
    } else {
      if (t.widths !== undefined && t.widths !== null) {
        if (!Array.isArray(t.widths)) add('table_width_invalid', 'table.widths', 'ожидался массив');
        else t.widths.forEach((w, i) => {
          if (typeof w !== 'string' || !/^(auto|\d+(?:\.\d+)?(px|%|fr|ch|rem))$/.test(w.trim())) {
            add('table_width_invalid', `table.widths[${i}]`, `«${w}» — ожидалось auto или число с px/%/fr/ch/rem`);
          }
        });
      }
      if (t.rows.length > 50) add('table_truncated', 'table.rows', `${t.rows.length} строк, приложение оставит 50`);
      t.rows.slice(0, 50).forEach((r, i) => {
        if (!Array.isArray(r)) return add('row_invalid', `table.rows[${i}]`);
        if (r.length !== t.columns.length) add('row_invalid', `table.rows[${i}]`, `${r.length} ячеек против ${t.columns.length} колонок`);
        r.forEach((cell, j) => {
          if (typeof cell === 'string') return checkText(cell, `table.rows[${i}][${j}]`, LIMIT.cell);
          if (!isObj(cell)) return add('row_invalid', `table.rows[${i}][${j}]`, 'ячейка — строка или объект { t, level, mono, bar }');
          checkText(cell.t, `table.rows[${i}][${j}].t`, LIMIT.cell);
          if (cell.level !== undefined && cell.level !== null && !STATUS.includes(cell.level)) add('cell_level_unknown', `table.rows[${i}][${j}].level`);
        });
      });
    }
  }
}

async function checkLog(name) {
  const { res, json } = await get(`/log?file=${encodeURIComponent(name)}&bytes=65536`);
  if (res.status === 404) return note(`/log?file=${name} — 404; если логи указаны в манифесте, это нормально`);
  if (!res.ok) return add('log_meta_invalid', '/log', `HTTP ${res.status}`);
  if (!isObj(json)) return add('log_meta_invalid', '/log', 'ожидался объект');
  if (typeof json.size !== 'number' || typeof json.offset !== 'number') add('log_meta_invalid', '/log', 'нужны числовые size и offset');
  if (typeof json.text !== 'string') add('log_text_missing', '/log');
  else {
    const bytes = Buffer.byteLength(json.text, 'utf-8');
    if (bytes > 80_000) add('log_meta_invalid', '/log', `вернулось ${bytes} байт при запросе 65536 — читается не хвост`);
    if (typeof json.size === 'number' && typeof json.offset === 'number' && json.size > 65536 && json.offset === 0) {
      add('log_meta_invalid', '/log', 'offset 0 при большом файле — похоже, файл читается целиком');
    }
    note(`/log: файл ${json.size} байт, отдано ${bytes} с offset ${json.offset}`);
  }
}

// ------------------------------------------------------------------ main

(async () => {
  console.log(`проверяю ${base}\n`);
  checkBase();
  try {
    await checkStatus();
    await checkEvents();
    await checkVars();
    await checkActions();
    await checkJobs();
    await checkData();
    if (logFile) await checkLog(logFile);
  } catch (e) {
    add('transport', base, `агент недоступен: ${e.message}`);
  }

  for (const n of notes) console.log(`  · ${n}`);
  if (notes.length) console.log('');

  if (!found.length) {
    console.log('замечаний нет — можно добавлять путь к манифесту в Настройки приложения');
    console.log('не проверено здесь (есть побочный эффект): PUT переменной, POST действия, опрос /jobs');
  } else {
    // Повторы одного кода схлопываем: показываем до трёх примеров.
    const byCode = new Map();
    for (const f of found) {
      if (!byCode.has(f.code)) byCode.set(f.code, []);
      byCode.get(f.code).push(f);
    }
    console.log(`замечаний: ${found.length} (кодов: ${byCode.size})\n`);
    for (const [code, list] of byCode) {
      for (const f of list.slice(0, 3)) {
        console.log(`  [${code}] ${f.field}${f.hint ? ` — ${f.hint}` : ''}`);
      }
      if (list.length > 3) console.log(`  [${code}] … и ещё ${list.length - 3} в том же духе`);
    }
    console.log('\nописание кодов — раздел 11 в CONTRACT.md');
  }

  process.exitCode = found.length ? 1 : 0;
  // Закрыть пул keep-alive соединений, иначе процесс висит до таймаута,
  // а немедленный process.exit() роняет libuv на закрывающемся сокете.
  const dispatcher = globalThis[Symbol.for('undici.globalDispatcher.1')];
  if (dispatcher && typeof dispatcher.close === 'function') await dispatcher.close();
})();
