import { useStore } from '@/app/store';
import { statusColor } from './model';
import { barHeight, parseHealth } from './health';
import { fmtTime } from '@/lib/format';
import { T } from '@/lib/texts';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

/** Плитка Обзора (app-spec.md п. 3.2). Действия — шаг 2; здесь состояние и полоска здоровья. */
export function Tile({ id }: { id: string }) {
  const m = useStore((s) => s.modules[id]);
  const openModule = useStore((s) => s.openModule);
  if (!m) return null;
  const st = m.status?.status ?? null;
  const bars = parseHealth(m.status?.health_24h);
  const framed = st === 'err' || st === 'degraded';
  const last = m.events[0];
  const planned = m.manifest.planned;

  // Модуль в планах: агента ещё нет, показывать нечего. Плитка приглушена и
  // остаётся строкой списка дел — ни статуса, ни полоски, ни событий.
  if (planned) {
    return (
      <button className="tile tile--planned" onClick={() => openModule(id)}>
        <div className="tile__head">
          <div className="tile__name">{m.manifest.name}</div>
          <div className="tile__type">{m.manifest.type}</div>
        </div>
        <div className="tile__status">
          <span className="tile__word tile__word--planned">{T.planned}</span>
        </div>
        <div className="tile__detail">{T.plannedDetail}</div>
      </button>
    );
  }

  return (
    <button
      className={cx('tile', framed && 'tile--framed')}
      style={framed ? { borderColor: statusColor(st!) } : undefined}
      onClick={() => openModule(id)}
    >
      <div className="tile__head">
        <div className="tile__name">{m.manifest.name}</div>
        <div className="tile__type">{m.manifest.type}</div>
      </div>
      <div className="tile__status">
        <span className="tile__word" style={{ color: st ? statusColor(st) : 'var(--text-3)' }}>
          {m.status?.status_text ?? T.noData}
        </span>
        {m.attn.count > 0 && <span className={cx('tile__badge', m.attn.err ? 'tile__badge--err' : 'tile__badge--warn')}>{m.attn.count}</span>}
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
      {last && (
        <div className="tile__foot">
          <span className="tile__foot-time">{fmtTime(last.ts)}</span>
          <span className="tile__foot-text">{last.text}</span>
        </div>
      )}
    </button>
  );
}
