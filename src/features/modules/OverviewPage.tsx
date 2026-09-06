import { useStore } from '@/app/store';
import { fmtTime } from '@/lib/format';
import { summaryText, T } from '@/lib/texts';
import { STATUS_ORDER, STATUS_LEGEND, statusColor } from './model';
import { Tile } from './Tile';
import type { ModuleView } from '@/bridge/ipc-types';
import './OverviewPage.css';

function counts(list: ModuleView[]) {
  let err = 0,
    problems = 0,
    ok = 0,
    idle = 0,
    planned = 0;
  for (const m of list) {
    if (m.manifest.planned) {
      planned++; // список дел, а не работающий модуль: в счёт статусов не идёт
      continue;
    }
    const s = m.status?.status;
    if (s === 'err') err++;
    else if (s === 'degraded' || s === 'suspect') problems++;
    else if (s === 'ok') ok++;
    else if (s === 'idle') idle++;
  }
  return { total: list.length - planned, err, problems, ok, idle, planned };
}

function Legend() {
  return (
    <div className="legend">
      {STATUS_ORDER.map((s) => (
        <span key={s} className="legend__item">
          <span className="legend__dot" style={{ background: statusColor(s) }} />
          {STATUS_LEGEND[s]}
        </span>
      ))}
    </div>
  );
}

/** Обзор (app-spec.md п. 3.2): сводка, время последнего опроса, легенда, сетка плиток. */
export function OverviewPage() {
  const modules = useStore((s) => s.modules);
  const order = useStore((s) => s.order);
  const list = order.map((id) => modules[id]).filter(Boolean);
  const lastOk = list.map((m) => m.transport.last_ok).filter(Boolean).sort().at(-1) ?? null;

  return (
    <section className="page">
      <div className="page__head">
        <div>
          <h1 className="page__title">{T.overview}</h1>
          <div className="page__sub">{summaryText(counts(list))}</div>
        </div>
        <div className="page__aside">
          <span className="page__pollat">
            {lastOk ? `опрос ${fmtTime(lastOk)} · ` : ''}сортировка по серьёзности
          </span>
          <Legend />
        </div>
      </div>
      <div className="tiles">
        {order.map((id) => (
          <Tile key={id} id={id} />
        ))}
      </div>
    </section>
  );
}
