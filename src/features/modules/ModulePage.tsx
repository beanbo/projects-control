import { useEffect, useMemo, useRef, useState } from 'react';
import { useStore } from '@/app/store';
import { agentReadout, checkIsStale, checkTime, useCheckClock } from './checks';
import type { ModuleTab } from '@/app/ui-slice';
import type { Action, Counter, DataTable, LogLine, ModuleView, Proc, Var } from '@/bridge/ipc-types';
import { statusColor } from './model';
import { barHeight, parseHealth } from './health';
import { logKey, logTime } from './log';
import { fmtTime, fmtDuration, count, NOUNS } from '@/lib/format';
import { applyHint, applyLabel, T } from '@/lib/texts';
import { enumOptions, validateVar } from '@/lib/validation';
import { actionRun, editsDiscard, logOpenInExplorer, logTail, uiViewChanged, varCopy, varPut, varReveal } from '@/bridge/commands';
import { computeVirtualWindow, LOG_ROW_HEIGHT, LOG_VIRTUAL_THRESHOLD } from './virtual';
import { TicketsTab } from '@/features/tickets/TicketsTab';
import './ModulePage.css';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

export function ModulePage({ id, tab }: { id: string; tab: ModuleTab }) {
  const m = useStore((s) => s.modules[id]);
  const navigate = useStore((s) => s.navigate);
  const openModule = useStore((s) => s.openModule);

  const hasTickets = m?.manifest.features.includes('tickets') ?? false;

  useEffect(() => {
    if (tab !== 'events') void uiViewChanged(id, tab, null);
  }, [id, tab]);

  if (!m) {
    return (
      <section className="page">
        <div className="page__head">
          <h1 className="page__title">{id}</h1>
        </div>
      </section>
    );
  }

  // Модуль в планах: агента ещё нет, показывать нечего. Вместо вкладок — что нужно
  // сделать, чтобы он ожил. Ни действий, ни опроса у такого модуля нет.
  if (m.manifest.planned) {
    return (
      <section className="mpage">
        <div className="mhead mhead--planned">
          <div className="mhead__left">
            <button className="mhead__back" onClick={() => navigate({ kind: 'overview' })}>
              ← Обзор
            </button>
            <div className="mhead__title">
              {m.manifest.name} <span className="mhead__type">{m.manifest.type}</span>
            </div>
            <div className="mhead__status mhead__status--planned">{T.planned}</div>
            <div className="mhead__detail">{T.plannedDetail}</div>
          </div>
        </div>
        <div className="planned">
          <div className="planned__title">Что нужно, чтобы модуль ожил</div>
          <ol className="planned__steps">
            <li>Написать агента в репозитории проекта — контракт и шаблоны лежат в папке <span className="mono">integration</span> репозитория пульта.</li>
            <li>Положить в корень проекта <span className="mono">pc-module.json</span> с адресом агента и убрать из него <span className="mono">"planned": true</span>.</li>
            <li>Прописать путь к манифесту в Настройках, в списке путей.</li>
          </ol>
          <div className="planned__note">
            Пока признак стоит, пульт этот модуль не опрашивает и не шлёт по нему уведомлений.
          </div>
        </div>
      </section>
    );
  }

  return (
    <section className="mpage">
      <ModuleHeader m={m} onBack={() => navigate({ kind: 'overview' })} />
      <div className="tabs">
        <TabBtn label="Состояние" active={tab === 'state'} onClick={() => openModule(id, 'state')} />
        <TabBtn label="Переменные" active={tab === 'vars'} onClick={() => openModule(id, 'vars')} badge={m.vars?.length} />
        <TabBtn label="События" active={tab === 'events'} onClick={() => openModule(id, 'events')} badge={m.attn.count} badgeErr={m.attn.err} />
        {hasTickets && <TabBtn label="Тикеты" active={tab === 'tickets'} onClick={() => openModule(id, 'tickets')} />}
      </div>
      <div className="tabbody">
        {tab === 'state' && <StateTab m={m} />}
        {tab === 'vars' && <VarsTab m={m} />}
        {tab === 'events' && <EventsTab m={m} />}
        {tab === 'tickets' && hasTickets && <TicketsTab id={id} />}
      </div>
    </section>
  );
}

function TabBtn({ label, active, onClick, badge, badgeErr }: { label: string; active: boolean; onClick: () => void; badge?: number; badgeErr?: boolean }) {
  return (
    <button className={cx('tab', active && 'tab--active')} onClick={onClick}>
      {label}
      {!!badge && <span className={cx('tab__badge', badgeErr && 'tab__badge--err')}>{badge}</span>}
    </button>
  );
}

function ModuleHeader({ m, onBack }: { m: ModuleView; onBack: () => void }) {
  const openConfirm = useStore((s) => s.openConfirm);
  const [actErr, setActErr] = useState<Record<string, string>>({});
  const st = m.status?.status ?? null;
  const actions = m.actions ?? [];
  const primary = actions.find((a) => a.kind === 'primary');
  const rest = actions.filter((a) => a.kind !== 'primary');
  const quickEnums = (m.vars ?? []).filter(
    (v) => v.hot && v.writable && !v.secret && v.apply === 'live' && m.transport.caps.put_var && (enumOptions(v.type)?.length ?? 0) >= 2,
  );

  const trigger = (a: Action) => {
    setActErr((cur) => {
      if (!cur[a.id]) return cur;
      const next = { ...cur };
      delete next[a.id];
      return next;
    });
    if (a.kind === 'primary' || a.kind === 'danger') {
      openConfirm({ moduleId: m.id as string, actionId: a.id, title: a.label, body: a.confirm?.body ?? '', verb: a.confirm?.verb ?? a.label, danger: a.kind === 'danger' });
    } else {
      void actionRun(m.id as string, a.id, false).catch((e) => {
        const msg = (e as { text?: string })?.text ?? 'не удалось запустить действие';
        setActErr((cur) => ({ ...cur, [a.id]: msg }));
      });
    }
  };
  const job = (a: Action) => m.jobs.find((j) => j.action_id === a.id);

  return (
    <div className="mhead">
      <div className="mhead__left">
        <button className="mhead__back" onClick={onBack}>
          ← Обзор
        </button>
        <div className="mhead__title">
          {m.manifest.name} <span className="mhead__type">{m.manifest.type}</span>
        </div>
        <div className="mhead__status" style={{ color: st ? statusColor(st) : 'var(--text-3)' }}>
          {m.status?.status_text ?? 'Нет данных'}
        </div>
        <div className="mhead__detail">{m.status?.status_detail}</div>
        {m.status?.guard && (
          <div className="mhead__guard">
            Сторож: {m.status.guard.mode}
            {m.status.guard.text ? ` · ${m.status.guard.text}` : ''}
          </div>
        )}
      </div>
      <div className="mhead__actions">
        {primary && (
          <div className="act">
            <button className="btn btn--primary act__primary" disabled={!!job(primary) && job(primary)!.state === 'running'} onClick={() => trigger(primary)}>
              {job(primary)?.state === 'running' ? 'Выполняется…' : primary.label}
            </button>
            <JobLine j={job(primary)} />
          </div>
        )}
        {quickEnums.map((v) => (
          <QuickEnumSwitch key={v.name} moduleId={m.id as string} v={v} />
        ))}
        <div className="act__row">
          {rest.map((a) => (
            <div key={a.id} className="act">
              <button className={cx('btn', a.kind === 'danger' && 'btn--danger-outline')} disabled={job(a)?.state === 'running'} onClick={() => trigger(a)}>
                {job(a)?.state === 'running' ? 'Выполняется…' : a.label}
              </button>
              <JobLine j={job(a)} />
              {actErr[a.id] && <div className="act__result act__result--err">{actErr[a.id]}</div>}
            </div>
          ))}
        </div>
        {m.status?.restart_hint && <div className="mhead__hint">{m.status.restart_hint}</div>}
      </div>
    </div>
  );
}

function QuickEnumSwitch({ moduleId, v }: { moduleId: string; v: Var }) {
  const opts = enumOptions(v.type) ?? [];
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const pick = async (opt: string) => {
    if (busy || opt === v.value) return;
    setBusy(opt);
    setErr(null);
    try {
      await varPut(moduleId, v.name, opt);
    } catch (x) {
      setErr((x as { text?: string })?.text ?? 'не удалось переключить');
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="qenum">
      <div className="qenum__head">
        <span className="qenum__label">{v.flag || v.name}</span>
        {busy && <span className="qenum__busy">переключаю…</span>}
      </div>
      <div className="qenum__group" role="group" aria-label={v.flag || v.name}>
        {opts.map((opt) => {
          const active = v.value === opt;
          return (
            <button
              key={opt}
              type="button"
              className={cx('qenum__btn', active && 'qenum__btn--active')}
              aria-pressed={active}
              disabled={!!busy}
              onClick={() => void pick(opt)}
            >
              {opt}
            </button>
          );
        })}
      </div>
      {err && <div className="act__result act__result--err">{err}</div>}
    </div>
  );
}

function JobLine({ j }: { j?: { state: string; output: string } }) {
  if (!j || j.state === 'running') return null;
  const text = j.state === 'done' ? 'готово' : j.state === 'failed' ? `ошибка: ${j.output}` : j.state === 'timeout' ? 'не дождались ответа' : 'результат неизвестен';
  return <div className={cx('act__result', j.state !== 'done' && 'act__result--err')}>{text}</div>;
}

// ---------- Состояние ----------
function HealthBars({ h, min, range, height }: { h: string | null | undefined; min: number; range: number; height: number }) {
  const bars = parseHealth(h);
  if (!bars) return null;
  return (
    <div className="hbars" style={{ height }} aria-hidden>
      {bars.map((b, i) => (
        <span key={i} className="hbars__b" style={{ background: statusColor(b.level), height: barHeight(b, min, range) }} />
      ))}
    </div>
  );
}

/** Подпись над полоской: «аптайм 4д 11ч · 0 рестартов за 24 ч · последний: …». */
function healthCaption(s: NonNullable<ModuleView['status']>): string {
  const parts: string[] = [];
  if (s.uptime_sec != null) parts.push(`аптайм ${fmtDuration(s.uptime_sec)}`);
  if (s.restarts_24h != null) parts.push(`${count(s.restarts_24h, NOUNS.restart)} за 24 ч`);
  if (s.last_restart?.reason) parts.push(`последний: ${s.last_restart.reason}`);
  return parts.join(' · ');
}

function StateTab({ m }: { m: ModuleView }) {
  const s = m.status;
  const now = useCheckClock();
  const caption = s ? healthCaption(s) : '';
  return (
    <div className="state">
      {s && (parseHealth(s.health_24h) || caption) && (
        <div className="state__health">
          <div className="state__caption">
            <span>−24 ч</span>
            <span className="state__caption-mid">{caption}</span>
            <span>сейчас</span>
          </div>
          <HealthBars h={s.health_24h} min={16} range={24} height={40} />
        </div>
      )}
      <div className="state__grid">
        <div className="card">
          <div className="card__title">Процессы и проверки</div>
          <div className="proc__agent">{agentReadout(m, now)}</div>
          {(s?.procs ?? []).map((p: Proc, i) => {
            const stale = checkIsStale(p, now);
            const color = statusColor(stale ? 'suspect' : p.level);
            return <div key={p.id ?? i} className="proc">
              <span className="proc__dot" style={{ background: color }} />
              <div className="proc__body">
                <div className="proc__name">{p.name}</div>
                <div className="proc__detail">{p.detail}</div>
                <div className="proc__detail" style={stale ? { color } : undefined}>{checkTime(p, now)}</div>
                {(stale || p.level === 'degraded' || p.level === 'err' || p.level === 'suspect') && p.next_step &&
                  <div className="proc__detail">{p.next_step}</div>}
              </div>
              <span className="proc__state" style={{ color }}>
                {stale ? 'устарела' : p.state}
              </span>
            </div>;
          })}
        </div>
        <div className="counters">
          {(m.data?.counters ?? []).map((c: Counter, i) => (
            <div key={i} className="counter">
              <div className="counter__label">{c.label}</div>
              <div className="counter__val" style={{ color: c.level ? statusColor(c.level) : undefined }}>
                {c.value}
              </div>
              <div className="counter__sub">{c.sub}</div>
            </div>
          ))}
        </div>
      </div>
      {m.data?.table && <DataTableView t={m.data.table} />}
    </div>
  );
}

function DataTableView({ t }: { t: DataTable }) {
  const [all, setAll] = useState(false);
  const [query, setQuery] = useState('');
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onFocus = () => searchRef.current?.focus();
    window.addEventListener('pc:focus-search', onFocus);
    return () => window.removeEventListener('pc:focus-search', onFocus);
  }, []);
  const needle = query.trim().toLowerCase();
  const filtered = useMemo(() => {
    if (!needle) return t.rows;
    return t.rows.filter((r) => r.some((cell) => cell.t.toLowerCase().includes(needle)));
  }, [t.rows, needle]);
  const rows = needle || all ? filtered : filtered.slice(0, 4);
  const copyCell = (key: string, text: string) => {
    if (!text) return;
    void navigator.clipboard?.writeText(text).then(() => {
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey((cur) => (cur === key ? null : cur)), 1200);
    }).catch(() => {});
  };
  return (
    <div className="card card--table">
      <div className="dtable__head">
        <span>{t.title}</span>
        <div className="dtable__controls">
          {t.rows.length > 4 && (
            <input
              ref={searchRef}
              type="search"
              className="dtable__search"
              placeholder="Фильтр строк…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          )}
          {!needle && t.rows.length > 4 && (
            <button className="linkbtn" onClick={() => setAll((v) => !v)}>
              {all ? 'свернуть' : `все (${t.rows.length}) →`}
            </button>
          )}
        </div>
      </div>
      <div className="dtable">
        <table>
          <thead>
            <tr>
              {t.columns.map((c, i) => (
                <th key={i} style={t.widths?.[i] ? { width: t.widths[i] } : undefined}>
                  {c}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.length === 0 && (
              <tr>
                <td colSpan={Math.max(1, t.columns.length)} className="dtable__empty">
                  ничего не найдено
                </td>
              </tr>
            )}
            {rows.map((r, i) => (
              <tr key={i}>
                {r.map((cell, j) => {
                  const key = `${i}:${j}`;
                  return (
                    <td
                      key={j}
                      className={cx(cell.mono && 'mono', 'dtable__cell', copiedKey === key && 'dtable__cell--copied')}
                      style={{ color: cell.level ? statusColor(cell.level) : undefined }}
                      title={cell.t ? 'Нажмите, чтобы скопировать' : undefined}
                      onClick={() => copyCell(key, cell.t)}
                    >
                      {cell.t}
                      {copiedKey === key && <span className="dtable__copied">✓</span>}
                      {cell.bar != null && (
                        <span className="dtable__bar">
                          <span style={{ width: `${Math.max(0, Math.min(100, cell.bar))}%` }} />
                        </span>
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

// ---------- Переменные ----------
function VarsTab({ m }: { m: ModuleView }) {
  const openConfirm = useStore((s) => s.openConfirm);
  const [discardBusy, setDiscardBusy] = useState(false);
  const [discardErr, setDiscardErr] = useState<string | null>(null);
  const vars = m.vars ?? [];
  const pendingEdits = m.edits.filter((e) => e.applied === 'restart_required' || e.applied === 'reload_required');
  const hasRestart = pendingEdits.some((e) => e.applied === 'restart_required');
  const hasReloadAction = (m.actions ?? []).some((a) => a.id.toLowerCase() === 'reload');
  const useReload = !hasRestart && hasReloadAction;
  const hot = vars.filter((v) => v.hot);
  const other = vars.filter((v) => !v.hot);

  const onDiscard = async () => {
    if (discardBusy) return;
    setDiscardBusy(true);
    setDiscardErr(null);
    try {
      await editsDiscard(m.id as string);
    } catch (e) {
      setDiscardErr((e as { text?: string })?.text ?? 'не удалось откатить правки');
    } finally {
      setDiscardBusy(false);
    }
  };

  return (
    <div className="vars">
      <div className="vars__banner">
        <span>
          Секреты скрыты — показать по действию, авто-скрытие 10 с. <span className="apply--restart">перезапуск</span> — применится после
          перезапуска · <span className="apply--live">на лету</span> — сразу · <span className="apply--reload">reload</span> — перезагрузка
          интеграции · <span className="apply--manual">руками</span> — только на сервере · <span className="apply--locked">не менять</span> —
          только чтение.
        </span>
        {pendingEdits.length > 0 && (
          <div className="vars__apply">
            <span>
              {count(pendingEdits.length, NOUNS.change)} · {useReload ? 'после перезагрузки' : 'после перезапуска'}
            </span>
            <button
              className="btn btn--primary"
              disabled={discardBusy}
              onClick={() =>
                openConfirm(
                  useReload
                    ? {
                        moduleId: m.id as string,
                        applyReload: true,
                        title: 'Перезагрузить и применить',
                        body: 'Перезагрузка применит сохранённые правки переменных.',
                        verb: 'Перезагрузить',
                        danger: false,
                      }
                    : {
                        moduleId: m.id as string,
                        applyRestart: true,
                        title: 'Перезапустить и применить',
                        body: 'Перезапуск применит сохранённые правки переменных.',
                        verb: 'Перезапустить',
                        danger: false,
                      },
                )
              }
            >
              {useReload ? 'Перезагрузить и применить' : 'Перезапустить и применить'}
            </button>
            <button className="btn" disabled={discardBusy} onClick={() => void onDiscard()}>
              {discardBusy ? 'Откатываю…' : 'Отменить'}
            </button>
          </div>
        )}
      </div>
      {discardErr && <div className="vars__err" role="alert">{discardErr}</div>}
      <VarGroup title="Часто меняют" vars={hot} m={m} open />
      <VarGroup title="Остальные" vars={other} m={m} />
    </div>
  );
}

function VarGroup({ title, vars, m, open }: { title: string; vars: Var[]; m: ModuleView; open?: boolean }) {
  const [expanded, setExpanded] = useState(!!open);
  if (vars.length === 0) return null;
  const secrets = vars.filter((v) => v.secret).length;
  const restarts = vars.filter((v) => v.apply === 'restart').length;
  return (
    <div className="card card--rows">
      <button className="vargroup__head" onClick={() => setExpanded((v) => !v)}>
        <span className="vargroup__title">
          <span>{title}</span>
          <span className="vargroup__meta">
            {vars.length}
            {restarts ? ` · ${restarts} требуют перезапуска` : ''}
            {secrets ? ` · ${count(secrets, NOUNS.secret)}` : ''}
          </span>
        </span>
        <span className="vargroup__toggle">{expanded ? 'свернуть' : 'развернуть'}</span>
      </button>
      {expanded && (
        <>
          <div className="varhead">
            <span>Имя · источник</span>
            <span>Значение</span>
            <span>Применение</span>
            <span />
          </div>
          {vars.map((v) => <VarRow key={v.name} v={v} m={m} />)}
        </>
      )}
    </div>
  );
}

function VarRow({ v, m }: { v: Var; m: ModuleView }) {
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState('');
  const [err, setErr] = useState<string | null>(null);
  const [rowErr, setRowErr] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [revealed, setRevealed] = useState<string | null>(null);
  const revealTimer = useRef<ReturnType<typeof setTimeout>>();
  const copyTimer = useRef<ReturnType<typeof setTimeout>>();
  const edit = m.edits.find((e) => e.name === v.name);

  useEffect(
    () => () => {
      clearTimeout(revealTimer.current);
      clearTimeout(copyTimer.current);
    },
    [],
  );

  const opts = enumOptions(v.type);
  const save = async () => {
    const e = validateVar(v.type, value);
    if (e) {
      setErr(e);
      return;
    }
    try {
      await varPut(m.id as string, v.name, value);
      setEditing(false);
      setRowErr(null);
    } catch (x) {
      setErr((x as { text?: string })?.text ?? 'ошибка');
    }
  };
  const reveal = async () => {
    setRowErr(null);
    try {
      const r = await varReveal(m.id as string, v.name);
      setRevealed(r.value);
      clearTimeout(revealTimer.current);
      revealTimer.current = setTimeout(() => setRevealed(null), 10000);
    } catch (x) {
      setRowErr((x as { text?: string })?.text ?? 'не удалось показать секрет');
    }
  };
  const copy = async () => {
    setRowErr(null);
    try {
      await varCopy(m.id as string, v.name);
      setCopied(true);
      clearTimeout(copyTimer.current);
      copyTimer.current = setTimeout(() => setCopied(false), 1500);
    } catch (x) {
      setRowErr((x as { text?: string })?.text ?? 'не удалось скопировать');
    }
  };

  return (
    <div className={cx('varrow', edit && 'varrow--edited')}>
      <div className="varrow__name">
        {v.name}
        <span className="varrow__src">{v.source}</span>
      </div>
      <div className="varrow__value">
        {editing ? (
          <div className="vareditor">
            {opts ? (
              <select
                className={cx('vareditor__in', err && 'vareditor__in--err')}
                value={opts.includes(value) ? value : opts[0]}
                onChange={(e) => { setValue(e.target.value); setErr(validateVar(v.type, e.target.value)); }}
              >
                {opts.map((opt) => (
                  <option key={opt} value={opt}>
                    {opt}
                  </option>
                ))}
              </select>
            ) : (
              <input className={cx('vareditor__in', err && 'vareditor__in--err')} value={value} placeholder={v.value ?? ''} onChange={(e) => { setValue(e.target.value); setErr(validateVar(v.type, e.target.value)); }} />
            )}
            <div className="vareditor__foot">
              <span className={cx('vareditor__note', err && 'vareditor__note--err')}>{err ?? applyHint(v.apply)}</span>
              <span className="vareditor__btns">
                <button className="btn" onClick={() => setEditing(false)}>
                  Отмена
                </button>
                <button className="btn btn--primary" onClick={save}>
                  Сохранить
                </button>
              </span>
            </div>
          </div>
        ) : (
          <>
            {v.secret ? (
              <span className="mono">{revealed ?? '••••••'}</span>
            ) : (
              <span className="mono">{v.value || '—'}</span>
            )}
            {edit && <span className="varrow__mark">изменено · {applyLabel(v.apply)}</span>}
            {v.flag && <span className="varrow__flag">{v.flag}</span>}
            {rowErr && <span className="varrow__err">{rowErr}</span>}
          </>
        )}
      </div>
      <div className={cx('varrow__apply', `apply--${v.apply}`)}>{applyLabel(v.apply)}</div>
      <div className="varrow__acts">
        {!editing && (
          <>
            {v.writable && m.transport.caps.put_var ? (
              <button className="linkbtn" onClick={() => { setEditing(true); setErr(null); setRowErr(null); setValue(opts && !opts.includes(v.value ?? '') ? opts[0] : (v.value ?? '')); }}>
                изменить
              </button>
            ) : (
              <span className="varrow__ro">только чтение</span>
            )}
            {v.secret && m.transport.caps.reveal && (
              <button className="linkbtn" onClick={() => void reveal()}>
                показать
              </button>
            )}
            {!v.secret && (
              <button className="linkbtn" onClick={() => void copy()}>
                {copied ? 'скопировано ✓' : 'копировать'}
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

// ---------- События ----------
type EventFilter = 'all' | 'err' | 'guard' | 'biz';
function EventsTab({ m }: { m: ModuleView }) {
  const [filter, setFilter] = useState<EventFilter>('all');
  const events = m.events.filter((e) => {
    if (filter === 'all') return true;
    if (filter === 'err') return e.level === 'err';
    if (filter === 'guard') return e.kind === 'guard';
    return e.kind === 'biz';
  });
  return (
    <div className="events">
      <div className="card card--rows feed">
        <div className="card__head">
          <span>Лента событий</span>
          <div className="chips">
            {(['all', 'err', 'guard', 'biz'] as EventFilter[]).map((f) => (
              <button key={f} className={cx('chip', filter === f && 'chip--active')} onClick={() => setFilter(f)}>
                {{ all: 'Все', err: 'Ошибки', guard: 'Сторож', biz: 'Проект' }[f]}
              </button>
            ))}
          </div>
        </div>
        <div className="feed__rows">
          {events.length === 0 && <div className="feed__empty">событий нет</div>}
          {events.map((e, i) => (
            <div key={i} className="feed__row">
              <span className="feed__time">{fmtTime(e.ts)}</span>
              <span className="feed__dot" style={{ background: statusColor(e.level === 'err' ? 'err' : e.level === 'warn' ? 'suspect' : 'ok') }} />
              <span className="feed__body">
                <span className="feed__text">{e.text}{e.repeat > 1 ? ` ×${e.repeat}` : ''}</span>
                <span className="feed__src">{e.src}</span>
              </span>
            </div>
          ))}
        </div>
      </div>
      <LogConsole m={m} />
    </div>
  );
}

const LVL_LABEL: Record<string, string> = { ok: 'INFO', note: 'NOTE', warn: 'WARN', err: 'ERR' };

type LevelFilter = 'all' | 'warn' | 'err';
function LogConsole({ m }: { m: ModuleView }) {
  const logs = m.manifest.logs;
  const [file, setFile] = useState<string | null>(logs[0] ?? null);
  const [lvl, setLvl] = useState<LevelFilter>('all');
  const [query, setQuery] = useState('');
  const [follow, setFollow] = useState(true);
  const [copied, setCopied] = useState(false);
  const [logErr, setLogErr] = useState<string | null>(null);
  const [moreNote, setMoreNote] = useState<string | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportH, setViewportH] = useState(440);
  const win = useStore((s) => (file ? s.logs[logKey(m.id as string, file)] : undefined));
  const setLogWindow = useStore((s) => s.setLogWindow);
  const prependLog = useStore((s) => s.prependLog);
  const scroller = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const moreTimer = useRef<ReturnType<typeof setTimeout>>();

  useEffect(() => () => clearTimeout(moreTimer.current), []);

  useEffect(() => {
    const onFocus = () => searchRef.current?.focus();
    window.addEventListener('pc:focus-search', onFocus);
    return () => window.removeEventListener('pc:focus-search', onFocus);
  }, []);

  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => setViewportH(el.clientHeight || 440));
    ro.observe(el);
    setViewportH(el.clientHeight || 440);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    setLogErr(null);
    setMoreNote(null);
    void uiViewChanged(m.id as string, 'events', file);
    if (!file) return;
    let alive = true;
    logTail(m.id as string, file)
      .then((t) => {
        if (!alive) return;
        setLogWindow(m.id as string, t);
        setLogErr(null);
      })
      .catch((e) => {
        if (!alive) return;
        setLogErr((e as { text?: string })?.text ?? 'не удалось прочитать хвост лога');
      });
    return () => {
      alive = false;
    };
  }, [m.id, file]);

  const needle = query.trim().toLowerCase();
  const lines = useMemo(() => {
    const all = win?.lines ?? [];
    return all.filter((l: LogLine) => {
      const okLvl = lvl === 'all' ? true : lvl === 'err' ? l.level === 'err' : l.level === 'err' || l.level === 'warn';
      if (!okLvl) return false;
      if (!needle) return true;
      return l.text.toLowerCase().includes(needle) || (l.ts ?? '').toLowerCase().includes(needle);
    });
  }, [win, lvl, needle]);

  useEffect(() => {
    if (!follow || !scroller.current) return;
    scroller.current.scrollTop = scroller.current.scrollHeight;
    setScrollTop(scroller.current.scrollTop);
  }, [lines.length, follow, file]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    setScrollTop(el.scrollTop);
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 28;
    if (!atBottom && follow) setFollow(false);
  };

  const virtualized = lines.length > LOG_VIRTUAL_THRESHOLD;
  const vwin = virtualized ? computeVirtualWindow(lines.length, scrollTop, viewportH) : null;
  const visibleLines = vwin ? lines.slice(vwin.start, vwin.end) : lines;

  const loadMore = async () => {
    if (!file || !win) return;
    setFollow(false);
    setLogErr(null);
    setMoreNote(null);
    try {
      const chunk = await logTail(m.id as string, file, win.start);
      const ok = prependLog(m.id as string, chunk);
      if (!ok) {
        setMoreNote('новых строк нет');
        clearTimeout(moreTimer.current);
        moreTimer.current = setTimeout(() => setMoreNote(null), 3000);
      }
    } catch (e) {
      setLogErr((e as { text?: string })?.text ?? 'не удалось догрузить лог');
    }
  };

  const copyVisible = () => {
    if (lines.length === 0) return;
    const text = lines
      .map((l) => `${logTime(l.ts)} ${LVL_LABEL[l.level] ?? ''} ${l.text}${l.repeat > 1 ? ` ×${l.repeat}` : ''}`.trim())
      .join('\n');
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    }).catch(() => {});
  };

  return (
    <div className="console">
      <div className="console__head">
        <div className="chips">
          {logs.map((f) => (
            <button key={f} className={cx('chip', file === f && 'chip--active')} onClick={() => setFile(f)}>
              {f}
            </button>
          ))}
        </div>
        <div className="chips">
          {(['all', 'warn', 'err'] as LevelFilter[]).map((f) => (
            <button key={f} className={cx('chip', lvl === f && 'chip--active')} onClick={() => setLvl(f)}>
              {{ all: 'все', warn: 'WARN+', err: 'ERR' }[f]}
            </button>
          ))}
          <button className={cx('chip', follow && 'chip--active')} onClick={() => setFollow((v) => !v)} title="Автопрокрутка к свежим строкам">
            следить
          </button>
        </div>
      </div>
      {win && (
        <div className="console__toolbar">
          <input
            ref={searchRef}
            type="search"
            className="console__search"
            placeholder="Поиск по загруженному хвосту… (Ctrl+F)"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {needle && (
            <>
              <span className="console__matches">{lines.length} из {win.lines.length}</span>
              <button type="button" className="linkbtn" onClick={() => setQuery('')}>сбросить</button>
            </>
          )}
        </div>
      )}
      {logErr && <div className="console__err" role="alert">{logErr}</div>}
      {win && win.gapBefore != null && <div className="console__gap">пропущено {Math.round(win.gapBefore / 1024)} КБ — лог растёт быстрее обновления</div>}
      <div className={cx('console__body', virtualized && 'console__body--virt')} ref={scroller} onScroll={onScroll}>
        {!win && !logErr && <div className="console__empty">{file ? 'хвост лога не прочитан' : 'в манифесте нет файлов логов'}</div>}
        {win && lines.length === 0 && <div className="console__empty">по фильтру строк нет</div>}
        {vwin && vwin.topPad > 0 && <div style={{ height: vwin.topPad }} aria-hidden />}
        {visibleLines.map((l, idx) => {
          const i = vwin ? vwin.start + idx : idx;
          return (
            <div
              key={i}
              className={cx('logline', `logline--${l.level}`, virtualized && 'logline--virt')}
              style={virtualized ? { height: LOG_ROW_HEIGHT } : undefined}
              title={virtualized ? l.text : undefined}
            >
              <span className="logline__ts" title={l.ts ?? ''}>{logTime(l.ts)}</span>
              <span className="logline__lvl">{LVL_LABEL[l.level] ?? ''}</span>
              <span className="logline__text">{l.text}{l.repeat > 1 ? ` ×${l.repeat}` : ''}</span>
            </div>
          );
        })}
        {vwin && vwin.bottomPad > 0 && <div style={{ height: vwin.bottomPad }} aria-hidden />}
        {win && <div className="console__caret">▍</div>}
      </div>
      {win && (
        <div className="console__foot">
          <span className="console__footinfo">
            {count(lines.length, NOUNS.line)} · хвост 64 КБ по байтам · {win.encoding.locked ? win.encoding.encoding : 'кодировка не определена (ASCII)'} · размер{' '}
            {win.size >= 1048576 ? `${Math.round(win.size / 1048576)} МБ` : `${Math.max(1, Math.round(win.size / 1024))} КБ`}
          </span>
          <div className="console__footacts">
            {moreNote && <span className="console__note">{moreNote}</span>}
            {file && (
              <button
                className="linkbtn"
                onClick={() =>
                  void logOpenInExplorer(m.id as string, file).catch((e) =>
                    setLogErr((e as { text?: string })?.text ?? 'не удалось открыть файл в проводнике'),
                  )
                }
              >
                файл ↗
              </button>
            )}
            <button className="linkbtn" disabled={lines.length === 0} onClick={copyVisible}>
              {copied ? 'скопировано ✓' : 'копировать'}
            </button>
            {win.start > 0 && (
              <button className="linkbtn" onClick={() => void loadMore()}>
                ещё 64 КБ ↑
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
