#!/usr/bin/env node
// Скелет агента Projects control. Только стандартная библиотека Node.
//
// Что править под проект помечено словом ПРАВИТЬ. Остальное — общая механика
// контракта, её менять не нужно.
//
// Запуск:   node agent.mjs
// Проверка: node ../../verify-agent.mjs http://127.0.0.1:8181

import { createServer } from 'node:http';
import { open, stat } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';

// ------------------------------------------------------------- настройки

const PORT = Number(process.env.PC_AGENT_PORT || 8181);
// Пусто — заголовок не проверяется. Заполните, если слушаете не только петлю.
const TOKEN = process.env.PC_AGENT_TOKEN ?? '';

// ПРАВИТЬ: логи проекта. Обычно достаточно указать их в pc-module.json —
// приложение прочитает хвост само. Здесь нужны, только если по свежести
// записи определяется живость.
const LOG_FILES = {
  // 'bot.log': String.raw`C:\путь\к\проекту\data\log\bot.log`,
};

// ПРАВИТЬ: команда перезапуска проекта.
const RESTART_CMD = ['powershell', ['-NoProfile', '-File', String.raw`C:\путь\к\проекту\restart.ps1`]];

const CHECK_EVERY_MS = 15_000; // ответ /status кэшируется на это время

const nowIso = () => new Date().toISOString();

// -------------------------------------------------------- живость проекта
// Единственное место, ради которого всё и затевалось. Наличие процесса
// уровнем ok не является: нужна настоящая проверка.

/** ПРАВИТЬ целиком. Вернуть { status, text, detail }.
 *  status — ровно одно из: err, degraded, suspect, ok, idle.
 *  Годные проверки: ответ health проекта, возраст последней записи в логе,
 *  успешный запрос к его API или базе. */
async function probe() {
  try {
    const path = Object.values(LOG_FILES)[0];
    if (!path || !existsSync(path)) {
      return { status: 'suspect', text: 'Нет данных', detail: 'проверять нечем: лог не найден' };
    }
    const ageSec = (Date.now() - (await stat(path)).mtimeMs) / 1000;
    if (ageSec > 15 * 60) {
      return { status: 'suspect', text: 'Лог молчит', detail: `последняя запись ${Math.floor(ageSec / 60)} мин назад` };
    }
    return { status: 'ok', text: 'В сети', detail: `лог свежий, ${Math.round(ageSec)} с назад` };
  } catch (e) {
    return { status: 'suspect', text: 'Проверка не прошла', detail: String(e.message).slice(0, 200) };
  }
}

let probeCache = { at: 0, value: { status: 'suspect', text: 'Нет данных', detail: 'ещё не проверяли' } };

async function probeCached() {
  if (Date.now() - probeCache.at > CHECK_EVERY_MS) {
    probeCache = { at: Date.now(), value: await probe() };
    health.record(probeCache.value.status);
  }
  return probeCache.value;
}

/** Полоска здоровья: 24 символа, один на час, свежий час справа. */
const health = {
  letter: { ok: 'g', degraded: 'o', suspect: 'y', err: 'r', idle: '.' },
  rank: 'royg.',
  slots: Array(24).fill('.'),
  hour: null,
  record(status) {
    const h = Math.floor(Date.now() / 3_600_000);
    if (this.hour === null) this.hour = h;
    while (this.hour < h) { this.slots = [...this.slots.slice(1), '.']; this.hour += 1; }
    const l = this.letter[status] ?? '.';
    const cur = this.slots[23];
    if (cur === '.' || this.rank.indexOf(l) < this.rank.indexOf(cur)) this.slots[23] = l;
  },
  value() { return this.slots.join(''); },
};

// ----------------------------------------------------------------- jobs

const JOBS = new Map();

/** Запустить действие. Повторный вызов во время работы отдаёт тот же job. */
function startAction(actionId) {
  for (const [jid, j] of JOBS) if (j.action === actionId && j.state === 'running') return jid;
  const jid = randomUUID().slice(0, 12);
  JOBS.set(jid, { action: actionId, state: 'running', output: '', started: nowIso() });
  runAction(jid, actionId);
  return jid;
}

/** Список выполняющихся заданий для GET /jobs (перезахват после перезапуска пульта). */
function listActiveJobs() {
  const out = [];
  for (const [jid, j] of JOBS) {
    if (j.state === 'running') out.push({ job: jid, action: j.action, state: j.state, started: j.started });
  }
  return out;
}

function runAction(jid, actionId) {
  const job = JOBS.get(jid);
  if (actionId !== 'restart') {
    Object.assign(job, { state: 'failed', output: `неизвестное действие ${actionId}` });
    return;
  }
  const [cmd, argv] = RESTART_CMD;
  const child = spawn(cmd, argv, { windowsHide: true });
  let out = '';
  const grab = (b) => { out = (out + b.toString()).slice(-2000); };
  child.stdout.on('data', grab);
  child.stderr.on('data', grab);
  child.on('error', (e) => Object.assign(job, { state: 'failed', output: String(e.message) }));
  child.on('close', (code) => Object.assign(job, { state: code === 0 ? 'done' : 'failed', output: out }));
}

// ------------------------------------------------------------ хвост лога

/** Хвост файла по байтам. Файл целиком не читаем никогда. */
async function tail(name, nbytes = 65536, before = null) {
  const path = LOG_FILES[name];
  if (!path || !existsSync(path)) return null;
  const size = (await stat(path)).size;
  const end = before === null ? size : Math.max(0, Math.min(Number(before), size));
  let start = Math.max(0, end - nbytes);
  const fh = await open(path, 'r');
  try {
    const buf = Buffer.alloc(end - start);
    await fh.read(buf, 0, buf.length, start);
    let slice = buf;
    if (start > 0) { // первая строка почти всегда обрезана — выбрасываем
      const nl = slice.indexOf(0x0a);
      if (nl >= 0) { start += nl + 1; slice = slice.subarray(nl + 1); }
      else { start = end; slice = Buffer.alloc(0); }
    }
    return { file: name, size, offset: start, text: slice.toString('utf-8') };
  } finally {
    await fh.close();
  }
}

// --------------------------------------------------------------- разделы

async function buildStatus() {
  const p = await probeCached();
  const checkedAt = nowIso();
  return {
    ts: checkedAt,
    status: p.status,
    status_text: p.text,      // до трёх слов, без техники
    status_detail: p.detail,  // техническая причина одной строкой
    guard: null,              // ПРАВИТЬ: сторож проекта, если он есть
    uptime_sec: null,
    restarts_24h: null,
    last_restart: null,
    restart_hint: 'перезапуск занимает около 20 с, в это время проект недоступен',
    health_24h: health.value(),
    // ПРАВИТЬ: реальные процессы и проверки проекта (id + checked_at + fresh_for_sec позволяют
    // выбирать проверку в Настройках уведомлений и видеть устаревание замера).
    procs: [
      {
        id: 'agent_alive',
        name: 'агент',
        detail: 'отвечает',
        state: 'жив',
        level: 'ok',
        checked_at: checkedAt,
        fresh_for_sec: Math.round(CHECK_EVERY_MS / 1000) * 3,
        next_step: 'Проверьте журнал агента и статус процесса',
      },
    ],
  };
}

/** ПРАВИТЬ: события проекта, обычно разбор своего лога.
 *  dedupe — необязательный ключ схлопывания; префикс pc: занят приложением. */
function buildEvents(since) {
  let events = [];
  if (since) events = events.filter((e) => e.ts > since);
  return events;
}

/** ПРАВИТЬ: настройки, которые оператор реально меняет.
 *  Секреты отдаются с value: null. */
function buildVars() {
  return [
    // { name: 'INVITE_LINK', value: 'https://t.me/+x', secret: false, source: '.env',
    //   apply: 'restart', hot: true, type: 'url', flag: '', writable: true },
  ];
}

/** ПРАВИТЬ: настоящее значение секрета, или null если такого нет. */
function revealVar(_name) { return null; }

/** ПРАВИТЬ: сохранить значение в источник.
 *  Вернуть live | restart_required | reload_required | rejected,
 *  либо null для нередактируемой переменной — ответим 405. */
function putVar(_name, _value) { return null; }

function buildActions() {
  return [
    {
      id: 'restart',
      label: 'Перезапустить',
      kind: 'primary',
      // В confirm.body пишем последствия, а не описание команды.
      confirm: { body: 'Проект будет недоступен около 20 с', verb: 'Перезапустить' },
      timeout_sec: 90,
    },
  ];
}

/** ПРАВИТЬ: от трёх до семи счётчиков и одна таблица не длиннее 50 строк.
 *  Опционально в table можно указать widths (например ['2fr', '100px', '80px']). */
function buildData() {
  return { counters: [], table: null };
}

// ----------------------------------------------------------------- сервер

const json = (res, code, payload) => {
  const body = Buffer.from(JSON.stringify(payload), 'utf-8');
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'X-PC-Contract': '1',
    'Content-Length': body.length,
  });
  res.end(body);
};

const readBody = (req) => new Promise((resolve) => {
  let b = '';
  req.on('data', (c) => { b += c; });
  req.on('end', () => resolve(b));
});

const server = createServer(async (req, res) => {
  try {
    if (TOKEN && req.headers['x-pc-token'] !== TOKEN) return json(res, 401, { error: 'token' });
    const u = new URL(req.url, `http://127.0.0.1:${PORT}`);
    const parts = u.pathname.split('/').filter(Boolean).map(decodeURIComponent);
    const m = req.method;

    if (m === 'GET' && parts.length === 1) {
      if (parts[0] === 'status') return json(res, 200, await buildStatus());
      if (parts[0] === 'events') return json(res, 200, buildEvents(u.searchParams.get('since')));
      if (parts[0] === 'vars') return json(res, 200, buildVars());
      if (parts[0] === 'actions') return json(res, 200, buildActions());
      if (parts[0] === 'jobs') return json(res, 200, listActiveJobs());
      if (parts[0] === 'data') return json(res, 200, buildData());
      if (parts[0] === 'log') {
        const t = await tail(
          u.searchParams.get('file') ?? '',
          Number(u.searchParams.get('bytes') ?? 65536),
          u.searchParams.get('before'),
        );
        return t ? json(res, 200, t) : json(res, 404, { error: 'нет такого файла' });
      }
    }
    if (m === 'GET' && parts.length === 3 && parts[0] === 'vars' && parts[2] === 'reveal') {
      const v = revealVar(parts[1]);
      return v === null ? json(res, 404, { error: 'нет такого секрета' }) : json(res, 200, { value: v });
    }
    if (m === 'GET' && parts.length === 2 && parts[0] === 'jobs') {
      const j = JOBS.get(parts[1]);
      return j ? json(res, 200, { state: j.state, output: j.output }) : json(res, 404, { error: 'нет такого задания' });
    }
    if (m === 'PUT' && parts.length === 2 && parts[0] === 'vars') {
      let value;
      try { value = JSON.parse((await readBody(req)) || '{}').value; }
      catch { return json(res, 400, { error: 'тело не json' }); }
      const applied = putVar(parts[1], value);
      return applied === null ? json(res, 405, { error: 'только чтение' }) : json(res, 200, { applied });
    }
    if (m === 'POST' && parts.length === 2 && parts[0] === 'actions') {
      const known = new Set(buildActions().map((a) => a.id));
      if (!known.has(parts[1])) return json(res, 404, { error: 'нет такого действия' });
      return json(res, 200, { job: startAction(parts[1]) });
    }
    json(res, 404, { error: 'нет такого пути' });
  } catch (e) {
    json(res, 500, { error: String(e.message) });
  }
});

await probeCached(); // первый замер до первого запроса
server.listen(PORT, '127.0.0.1', () => console.log(`pc-agent: http://127.0.0.1:${PORT}/status`));
