import type { KeyboardEvent, MouseEvent } from 'react';
import { useStore } from '@/app/store';
import { statusColor } from './model';
import { barHeight, parseHealth } from './health';
import { count, fmtTime, NOUNS } from '@/lib/format';
import { T } from '@/lib/texts';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

/** Плитка Обзора (app-spec.md п. 3.2): состояние, полоска здоровья, последнее событие и primary-действие. */
export function Tile({ id }: { id: string }) {
  const m = useStore((s) => s.modules[id]);
  const openModule = useStore((s) => s.openModule);
  const openConfirm = useStore((s) => s.openConfirm);
  if (!m) return null;
  const st = m.status?.status ?? null;
  const bars = parseHealth(m.status?.health_24h);
  const framed = st === 'err' || st === 'degraded';
  const last = m.events[0];
  const planned = m.manifest.planned;

  // Плитка — не <button>: внутри футера живёт кнопка действия, вложенные кнопки недопустимы.
  const open = () => openModule(id);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      open();
    }
  };

  // Модуль в планах: агента ещё нет, показывать нечего. Плитка приглушена и
  // остаётся строкой списка дел — ни статуса, ни полоски, ни событий.
  if (planned) {
    return (
      <div className="tile tile--planned" role="button" tabIndex={0} onClick={open} onKeyDown={onKey}>
        <div className="tile__head">
          <div className="tile__name">{m.manifest.name}</div>
          <div className="tile__type">{m.manifest.type}</div>
        </div>
        <div className="tile__status">
          <span className="tile__word tile__word--planned">{T.planned}</span>
        </div>
        <div className="tile__detail">{T.plannedDetail}</div>
      </div>
    );
  }

  const primary = (m.actions ?? []).find((a) => a.kind === 'primary') ?? null;
  const job = primary ? m.jobs.find((j) => j.action_id === primary.id) : undefined;
  const busy = job?.state === 'running';
  // Действие с плитки — всегда через подтверждение (п. 3.6).
  const runPrimary = (e: MouseEvent) => {
    e.stopPropagation();
    if (!primary) return;
    openConfirm({
      moduleId: id,
      actionId: primary.id,
      title: primary.label,
      body: primary.confirm?.body ?? '',
      verb: primary.confirm?.verb ?? primary.label,
      danger: false,
    });
  };

  return (
    <div
      className={cx('tile', framed && 'tile--framed')}
      style={framed ? { borderColor: statusColor(st!) } : undefined}
      role="button"
      tabIndex={0}
      onClick={open}
      onKeyDown={onKey}
    >
      <div className="tile__head">
        <div className="tile__name">{m.manifest.name}</div>
        <div className="tile__type">{m.manifest.type}</div>
      </div>
      <div className="tile__status">
        <span className="tile__word" style={{ color: st ? statusColor(st) : 'var(--text-3)' }}>
          {m.status?.status_text ?? T.noData}
        </span>
        {m.attn.count > 0 && (
          <span className={cx('tile__badge', m.attn.err ? 'tile__badge--err' : 'tile__badge--warn')}>
            {count(m.attn.count, NOUNS.event)}
          </span>
        )}
      </div>
      <div className="tile__detail">{m.status?.status_detail || (st ? '' : T.noDataDetail)}</div>
      {m.status?.guard && (
        <div className="tile__guard">
          {T.guard}: {m.status.guard.mode}
          {m.status.guard.text ? ` · ${m.status.guard.text}` : ''}
        </div>
      )}
      {bars && (
        <div className="tile__bars" aria-hidden>
          {bars.map((b, i) => (
            <span key={i} className="tile__bar" style={{ background: statusColor(b.level), height: barHeight(b, 12, 20) }} />
          ))}
        </div>
      )}
      {(last || primary) && (
        <div className="tile__foot">
          <span className="tile__foot-text">
            {last && <span className="tile__foot-time">{fmtTime(last.ts)}</span>}
            {last?.text}
          </span>
          {primary && (
            <button className="tile__act" disabled={busy} onClick={runPrimary}>
              {busy ? 'Выполняется…' : primary.label}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
