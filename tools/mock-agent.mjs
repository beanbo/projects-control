// Mock-агент Projects control для разработки и тестов (приложение A архитектуры).
// Поведение по умолчанию совпадает с handoff/examples/mock-agent.mjs; данные — из handoff/examples/modules-data.js.
// Расширения — только под префиксом /_mock/ и переменными окружения:
//   POST /_mock/down/<id> | /_mock/up/<id>            — обрыв соединения (socket destroy) / восстановление
//   POST /_mock/slow/<id>?ms=3000                      — задержка ответов модуля
//   POST /_mock/hang/<id>                              — принять соединение и не отвечать
//   POST /_mock/garbage/<id>                           — HTML вместо JSON
//   POST /_mock/status/<id>?status=err|degraded|suspect|ok|idle   (пусто — сброс)
//   POST /_mock/event/<id>  (тело — Event)             — новое событие модуля
//   GET  /_mock/stats · POST /_mock/reset
//   MOCK_MODULES=30 (клоны <id>-2…), MOCK_STRICT=1 (поля строго по контракту), MOCK_CONTRACT=2 (X-PC-Contract), MOCK_TOKEN=<v> (401 без X-PC-Token), MOCK_PORT
import http from 'node:http';
import { MODULES as BASE } from '../handoff/examples/modules-data.js';

const PORT = +(process.env.MOCK_PORT || 8180);
const WANT = +(process.env.MOCK_MODULES || 0);
const STRICT = process.env.MOCK_STRICT === '1';
const CONTRACT = process.env.MOCK_CONTRACT || '1';
const TOKEN = process.env.MOCK_TOKEN || '';

const MODULES = [...BASE];
for (let i = 0; MODULES.length < WANT; i++) {
  const src = BASE[i % BASE.length];
  const n = Math.floor(i / BASE.length) + 2;
  MODULES.push({ ...src, id: `${src.id}-${n}`, name: `${src.name} ${n}` });
}

const LEVEL = { ok: 'ok', warn: 'warn', err: 'err', idle: 'ok' };
const STATUS_MAP = { ok: 'ok', warn: 'suspect', degraded: 'degraded', suspect: 'suspect', err: 'err', idle: 'idle' };
const STATUS_TEXT = { err: 'Сбой', degraded: 'Работает с проблемами', suspect: 'Подозрение', ok: 'В сети', idle: 'Остановлен' };
const jobs = new Map();
const today = new Date().toISOString().slice(0, 10);
const iso = (t) => (/^\d\d:\d\d/.test(t) ? `${today}T${t.slice(0, 5)}:00+03:00` : `${today}T00:00:00+03:00`);
const isoStrict = (t) => {
  if (/^\d\d:\d\d/.test(t)) return `${today}T${t.slice(0, 5)}:00+03:00`;
  const m = /^(\d\d)\.(\d\d)$/.exec(t);
  if (m) return `${today.slice(0, 4)}-${m[2]}-${m[1]}T00:00:00+03:00`;
  if (t === 'вчера') {
    const d = new Date(Date.now() - 86400e3);
    return `${d.toISOString().slice(0, 10)}T00:00:00+03:00`;
  }
  return `${today}T00:00:00+03:00`;
};
const uptimeSec = (s) => {
  const m = /(\d+)д\s*(\d+)ч/.exec(s || '');
  return m ? +m[1] * 86400 + +m[2] * 3600 : null;
};
const num = (s) => (/^-?\d+$/.test(String(s ?? '')) ? +s : null);
const latin = (label, i) => (i === 0 ? 'restart' : `action_${i}_${label.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '') || 'x'}`);

const ctl = new Map();
const state = (id) => {
  if (!ctl.has(id)) ctl.set(id, { down: false, slow: 0, hang: false, garbage: false, status: null, events: [] });
  return ctl.get(id);
};
const stats = { connections_accepted: 0, requests: 0, by_path: {} };

const status = (m) => {
  const st = state(m.id);
  const s = st.status || STATUS_MAP[m.status] || 'suspect';
  const base = {
    ts: new Date().toISOString(),
    status: s,
    status_text: st.status ? STATUS_TEXT[st.status] : m.statusText,
    status_detail: m.statusDetail || '',
    restart_hint: m.restartHint,
    health_24h: m.bars || null,
    procs: (m.procs || []).map((p) => ({ name: p.name, detail: p.detail, state: p.state, level: p.s === 'warn' ? 'suspect' : p.s || 'idle' })),
  };
  if (STRICT) {
    return {
      ...base,
      guard: /^нет$/i.test(m.guardMode || '') ? null : { mode: m.guardMode, text: m.guard },
      uptime_sec: uptimeSec(m.uptime),
      restarts_24h: num(m.restarts),
      last_restart: m.lastRestart ? { ts: isoStrict(m.lastRestart.slice(0, 5)), by: 'guard', reason: m.lastRestart } : null,
    };
  }
  return {
    ...base,
    guard: { mode: m.guardMode, text: m.guard },
    uptime_sec: null,
    uptime_text: m.uptime,
    restarts_24h: m.restarts,
    last_restart: { text: m.lastRestart },
  };
};
const events = (m) => {
  const st = state(m.id);
  const own = (m.events || []).map((e, i) => ({
    ts: STRICT ? isoStrict(e.t) : iso(e.t),
    level: LEVEL[e.lvl] || 'ok',
    kind: e.kind,
    src: e.src,
    text: e.text,
    dedupe: `${m.id}:${i}`,
  }));
  return [...st.events, ...own];
};
const vars = (m) =>
  (m.vars || []).map((v) => ({
    name: v.k,
    value: v.secret ? null : v.v,
    secret: !!v.secret,
    source: v.src,
    apply: v.apply,
    hot: !!v.hot,
    type: /URL|LINK/i.test(v.k) ? 'url' : /^-?\d+$/.test(v.v || '') ? 'int' : /^(true|false)$/.test(v.v || '') ? 'bool' : 'string',
    flag: v.flag || null,
    writable: !['manual', 'locked'].includes(v.apply),
  }));
const actions = (m) =>
  (m.actions || []).map((a, i) => ({
    id: STRICT ? latin(a.label, i) : i === 0 ? 'restart' : a.label.toLowerCase().replace(/[^a-zа-я0-9]+/gi, '_'),
    label: a.label,
    kind: a.kind,
    confirm: a.confirm || (STRICT && a.kind !== 'default' ? { body: `${a.label}: последствия не описаны`, verb: a.label } : null),
    timeout_sec: 90,
  }));
const data = (m) => ({
  counters: (m.counters || []).map((k) => ({ label: k.label, value: k.value, sub: k.sub, level: k.s === 'warn' ? 'suspect' : k.s || null })),
  table: m.table
    ? {
        title: m.table.title,
        columns: m.table.cols,
        rows: m.table.rows.map((r) => r.map((c) => (typeof c === 'string' ? c : { t: c.t, level: c.s === 'warn' ? 'suspect' : c.s, mono: !!c.mono, bar: c.bar }))),
      }
    : null,
});
const log = (m, q) => {
  const lines = ((m.log && m.log.lines) || []).map((l) => `${l.t} ${l.text}`).join('\n');
  return { file: q.get('file') || (m.log && m.log.files[0]), size: 1468006400, offset: 1468006400 - lines.length, text: lines, note: m.log && m.log.tail };
};

const readBody = (req) =>
  new Promise((resolve) => {
    let b = '';
    req.on('data', (c) => (b += c));
    req.on('end', () => resolve(b));
  });

const server = http.createServer(async (req, res) => {
  stats.requests++;
  const url = new URL(req.url, `http://${req.headers.host}`);
  const [, id, part, sub] = url.pathname.split('/');
  const headers = {
    'content-type': 'application/json; charset=utf-8',
    'x-pc-contract': CONTRACT,
    'access-control-allow-origin': '*',
    'access-control-allow-methods': 'GET,PUT,POST,OPTIONS',
    'access-control-allow-headers': '*',
  };
  const send = (code, body) => {
    res.writeHead(code, headers);
    res.end(JSON.stringify(body));
  };
  if (req.method === 'OPTIONS') return send(204, {});

  if (id === '_mock') {
    const target = sub ? MODULES.find((x) => x.id === sub) : null;
    if (part === 'stats') return send(200, { ...stats, modules: MODULES.length, strict: STRICT, contract: CONTRACT, token: !!TOKEN });
    if (part === 'reset') {
      ctl.clear();
      stats.connections_accepted = 0;
      stats.requests = 0;
      stats.by_path = {};
      return send(200, { ok: true });
    }
    if (!target) return send(404, { error: 'module not found', modules: MODULES.map((x) => x.id) });
    const st = state(target.id);
    switch (part) {
      case 'down':
        st.down = true;
        return send(200, { id: target.id, down: true });
      case 'up':
        Object.assign(st, { down: false, slow: 0, hang: false, garbage: false });
        return send(200, { id: target.id, down: false });
      case 'slow':
        st.slow = +(url.searchParams.get('ms') || 3000);
        return send(200, { id: target.id, slow: st.slow });
      case 'hang':
        st.hang = true;
        return send(200, { id: target.id, hang: true });
      case 'garbage':
        st.garbage = true;
        return send(200, { id: target.id, garbage: true });
      case 'status': {
        const s = url.searchParams.get('status') || '';
        if (s && !STATUS_TEXT[s]) return send(400, { error: 'status must be err|degraded|suspect|ok|idle' });
        st.status = s || null;
        return send(200, { id: target.id, status: st.status });
      }
      case 'event': {
        let ev = {};
        try {
          ev = JSON.parse((await readBody(req)) || '{}');
        } catch {
          return send(400, { error: 'body must be Event JSON' });
        }
        const n = st.events.length + 1;
        const e = { ts: new Date().toISOString(), level: 'warn', kind: 'sys', src: 'mock', text: `Тестовое событие ${n}`, dedupe: null, ...ev };
        st.events.unshift(e);
        return send(200, e);
      }
      default:
        return send(404, { error: 'unknown _mock handle' });
    }
  }

  const m = MODULES.find((x) => x.id === id);
  if (!m) return send(404, { error: 'module not found', modules: MODULES.map((x) => x.id) });
  stats.by_path[part] = (stats.by_path[part] || 0) + 1;
  const st = state(m.id);
  if (st.down) return req.socket.destroy();
  if (st.hang) return; // никогда не отвечаем
  if (TOKEN && req.headers['x-pc-token'] !== TOKEN) return send(401, { error: 'token required' });
  if (st.slow) await new Promise((r) => setTimeout(r, st.slow));
  if (st.garbage) {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'x-pc-contract': CONTRACT });
    return res.end('<html><body><h1>502 Bad Gateway</h1><p>mock garbage</p></body></html>');
  }

  if (part === 'status') return send(200, status(m));
  if (part === 'events') return send(200, events(m));
  if (part === 'vars' && req.method === 'GET') {
    if (sub === undefined) return send(200, vars(m));
    const name = decodeURIComponent(sub);
    const v = (m.vars || []).find((x) => x.k === name);
    if (!v) return send(404, {});
    return send(200, { name, value: v.secret ? 'demo-secret-value-not-real' : v.v });
  }
  if (part === 'vars' && req.method === 'PUT') {
    const v = (m.vars || []).find((x) => x.k === decodeURIComponent(sub));
    if (!v) return send(404, {});
    if (['manual', 'locked'].includes(v.apply)) return send(405, { error: 'not writable' });
    await readBody(req);
    return send(200, { applied: v.apply === 'live' ? 'live' : v.apply === 'reload' && STRICT ? 'reload_required' : 'restart_required' });
  }
  if (part === 'actions' && req.method === 'GET') return send(200, actions(m));
  if (part === 'actions' && req.method === 'POST') {
    const job = Math.random().toString(36).slice(2, 8);
    const action = decodeURIComponent(sub);
    jobs.set(job, { module: m.id, action, state: 'running', output: `${action}: started`, t: Date.now(), started: new Date().toISOString() });
    return send(202, { job });
  }
  if (part === 'jobs') {
    if (!sub) {
      const active = [];
      for (const [jid, j] of jobs) {
        if (j.module !== m.id) continue;
        if (Date.now() - j.t > 1800) {
          j.state = 'done';
          j.output += '\nok';
        }
        if (j.state === 'running') {
          active.push({ job: jid, action: j.action, state: j.state, started: j.started });
        }
      }
      return send(200, active);
    }
    const j = jobs.get(sub);
    if (!j) return send(404, {});
    if (Date.now() - j.t > 1800) {
      j.state = 'done';
      j.output += '\nok';
    }
    return send(200, { state: j.state, output: j.output });
  }
  if (part === 'data') return send(200, data(m));
  if (part === 'log') return send(200, log(m, url.searchParams));
  send(404, { error: 'unknown path' });
});
server.on('connection', () => stats.connections_accepted++);
server.listen(PORT, '127.0.0.1', () =>
  console.log(`mock-agent: http://127.0.0.1:${PORT}/<id>/status · modules: ${MODULES.length}${STRICT ? ' · strict' : ''}${TOKEN ? ' · token' : ''} · contract ${CONTRACT}`)
);
