import { useState } from 'react';
import { useStore } from '@/app/store';
import { summaryText, T } from '@/lib/texts';
import { STATUS_ORDER, STATUS_LEGEND, statusColor } from './model';
import { Tile } from './Tile';
import { GameModeCard, useGameModeView } from './GameModeCard';
import { currentProblems, useCheckClock, type Problem } from './checks';
import type { ModuleView } from '@/bridge/ipc-types';
import './OverviewPage.css';

function counts(list: ModuleView[], problemsByModule: Record<string, Problem[]>) {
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
    if (s === 'err' || problemsByModule[m.id]?.some((p) => p.level === 'err')) err++;
    else if (s === 'degraded' || s === 'suspect' || problemsByModule[m.id]?.length) problems++;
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
  const [onlyProblems, setOnlyProblems] = useState(false);
  const [gamePanelOpen, setGamePanelOpen] = useState(false);
  const gameView = useGameModeView();
  const hasGameMode = Boolean(gameView && (gameView.has_standard || gameView.has_plus));
  const now = useCheckClock();
  const problems = Object.fromEntries(list.map((m) => [m.id, currentProblems(m, now)]));
  const affected = list.filter((m) => problems[m.id].length);
  const visible = onlyProblems ? affected : list;

  return (
    <section className="page">
      <div className="page__head">
        <div>
          <h1 className="page__title">{T.overview}</h1>
          <div className="page__sub">{summaryText(counts(list, problems))}</div>
        </div>
        <div className="page__aside">
          <div className="overview__filters" role="group" aria-label="Фильтр модулей">
            <button className="btn" aria-pressed={!onlyProblems} onClick={() => setOnlyProblems(false)}>Все</button>
            <button className="btn" aria-pressed={onlyProblems} onClick={() => setOnlyProblems(true)}>
              Требует внимания{affected.length > 0 ? ` · ${affected.length}` : ''}
            </button>
            {hasGameMode && (
              <button className="btn" aria-pressed={gamePanelOpen || gameView?.phase !== 'off'} onClick={() => setGamePanelOpen((v) => !v)}>
                Игровой режим{gameView?.phase === 'on' ? ' · вкл' : ''}
              </button>
            )}
          </div>
          <Legend />
        </div>
      </div>
      <GameModeCard view={gameView} forceOpen={gamePanelOpen} onClose={() => setGamePanelOpen(false)} />
      {onlyProblems && visible.length === 0 && <p className="overview__empty">Текущих проблем нет</p>}
      <div className="tiles">
        {visible.map((m) => (
          <Tile key={m.id} id={m.id} now={now} problems={problems[m.id]} showProblems={onlyProblems} />
        ))}
      </div>
    </section>
  );
}
