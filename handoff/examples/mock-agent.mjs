// Mock-агент Projects control: отдаёт данные 8 модулей из modules-data.js по контракту agent-contract.md.
// Запуск: node mock-agent.mjs  → http://127.0.0.1:8180/<module_id>/status | /events | /log | /vars | /actions | /data | /jobs/<id>
import http from 'node:http';
import { MODULES } from './modules-data.js';

const PORT = 8180;
const LEVEL = { ok: 'ok', warn: 'warn', err: 'err', idle: 'ok' };
const STATUS_MAP = { ok: 'ok', warn: 'suspect', degraded: 'degraded', suspect: 'suspect', err: 'err', idle: 'idle' };
const jobs = new Map();
const today = '2026-09-05';
const iso = (t) => /^\d\d:\d\d/.test(t) ? `${today}T${t.slice(0, 5)}:00+03:00` : `${today}T00:00:00+03:00`;
const bars = (b) => b ? b.replace(/y/g, 'y').replace(/\./g, '.') : null;

const status = (m) => ({
  ts: new Date().toISOString(), status: STATUS_MAP[m.status] || 'suspect', status_text: m.statusText, status_detail: m.statusDetail || '',
  guard: { mode: m.guardMode, text: m.guard }, uptime_sec: null, uptime_text: m.uptime, restarts_24h: m.restarts,
  last_restart: { text: m.lastRestart }, restart_hint: m.restartHint, health_24h: bars(m.bars),
  procs: (m.procs || []).map(p => ({ name: p.name, detail: p.detail, state: p.state, level: p.s === 'warn' ? 'suspect' : (p.s || 'idle') }))
});
const events = (m) => (m.events || []).map((e, i) => ({ ts: iso(e.t), level: LEVEL[e.lvl] || 'ok', kind: e.kind, src: e.src, text: e.text, dedupe: `${m.id}:${i}` }));
const vars = (m) => (m.vars || []).map(v => ({ name: v.k, value: v.secret ? null : v.v, secret: !!v.secret, source: v.src, apply: v.apply, hot: !!v.hot, type: /URL|LINK/i.test(v.k) ? 'url' : /^-?\d+$/.test(v.v || '') ? 'int' : /^(true|false)$/.test(v.v || '') ? 'bool' : 'string', flag: v.flag || null, writable: !['manual', 'locked'].includes(v.apply) }));
const actions = (m) => (m.actions || []).map((a, i) => ({ id: i === 0 ? 'restart' : a.label.toLowerCase().replace(/[^a-zа-я0-9]+/gi, '_'), label: a.label, kind: a.kind, confirm: a.confirm || null, timeout_sec: 90 }));
const data = (m) => ({ counters: (m.counters || []).map(k => ({ label: k.label, value: k.value, sub: k.sub, level: k.s === 'warn' ? 'suspect' : (k.s || null) })), table: m.table ? { title: m.table.title, columns: m.table.cols, rows: m.table.rows.map(r => r.map(c => typeof c === 'string' ? c : { t: c.t, level: c.s === 'warn' ? 'suspect' : c.s, mono: !!c.mono, bar: c.bar })) } : null });
const log = (m, q) => { const lines = (m.log && m.log.lines || []).map(l => `${l.t} ${l.text}`).join('\n'); return { file: q.get('file') || (m.log && m.log.files[0]), size: 1468006400, offset: 1468006400 - lines.length, text: lines, note: m.log && m.log.tail }; };

http.createServer((req, res) => {
  const url = new URL(req.url, `http://${req.headers.host}`);
  const [, id, part, sub] = url.pathname.split('/');
  const m = MODULES.find(x => x.id === id);
  const send = (code, body) => { res.writeHead(code, { 'content-type': 'application/json; charset=utf-8', 'access-control-allow-origin': '*', 'access-control-allow-methods': 'GET,PUT,POST,OPTIONS', 'access-control-allow-headers': '*' }); res.end(JSON.stringify(body)); };
  if (req.method === 'OPTIONS') return send(204, {});
  if (!m) return send(404, { error: 'module not found', modules: MODULES.map(x => x.id) });
  if (part === 'status') return send(200, status(m));
  if (part === 'events') return send(200, events(m));
  if (part === 'vars' && req.method === 'GET') return sub === undefined ? send(200, vars(m)) : send(200, { name: sub, value: 'demo-secret-value-not-real' });
  if (part === 'vars' && req.method === 'PUT') { const v = (m.vars || []).find(x => x.k === decodeURIComponent(sub)); if (!v) return send(404, {}); if (['manual', 'locked'].includes(v.apply)) return send(405, { error: 'not writable' }); return send(200, { applied: v.apply === 'live' ? 'live' : 'restart_required' }); }
  if (part === 'actions' && req.method === 'GET') return send(200, actions(m));
  if (part === 'actions' && req.method === 'POST') { const job = Math.random().toString(36).slice(2, 8); jobs.set(job, { state: 'running', output: `${sub}: started`, t: Date.now() }); return send(202, { job }); }
  if (part === 'jobs') { const j = jobs.get(sub); if (!j) return send(404, {}); if (Date.now() - j.t > 1800) { j.state = 'done'; j.output += '\nok'; } return send(200, { state: j.state, output: j.output }); }
  if (part === 'data') return send(200, data(m));
  if (part === 'log') return send(200, log(m, url.searchParams));
  send(404, { error: 'unknown path' });
}).listen(PORT, '127.0.0.1', () => console.log(`mock-agent: http://127.0.0.1:${PORT}/<id>/status · modules: ${MODULES.map(x => x.id).join(', ')}`));
