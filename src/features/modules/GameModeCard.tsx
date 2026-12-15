import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { gameModeToggle, gameModeView, type GameTarget, type GameView } from '@/bridge/commands';

const PHASE = {
  off: 'Выключен',
  enabling: 'Включается',
  on: 'Включён',
  restoring: 'Восстановление',
  needs_restore: 'Требуется восстановление',
} satisfies Record<GameView['phase'], string>;

const STEP: Record<string, string> = {
  waiting: 'Ожидает',
  stopping: 'Останавливается',
  stopped: 'Остановлено',
  originally_off: 'Было выключено',
  starting: 'Запускается',
  waiting_for_guest: 'ВМ запущена, ждём ответа гостевой ОС',
  guest_ready: 'Гостевая ОС отвечает',
  service_ready: 'HTTP-проверка пройдена',
  restored: 'Восстановлено',
  restored_earlier: 'Восстановлено ранее',
  failed: 'Требуется проверка',
};

const CATEGORY: Record<string, string> = {
  vm: 'ВМ',
  docker: 'Контейнеры',
  service: 'Служба',
  win_service: 'Служба Windows',
  task: 'Задача',
  app: 'Приложение',
};

export function GameModeCard() {
  const [view, setView] = useState<GameView | null>(null);
  const [showInactive, setShowInactive] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let sequence = 0;
    const read = async () => {
      const request = ++sequence;
      const snapshot = await gameModeView().catch(() => null);
      if (!disposed && request === sequence) setView(snapshot);
    };
    const stop = listen('pc-game-mode', () => void read()).then((unlisten) => {
      if (!disposed) void read();
      return unlisten;
    }).catch(() => { if (!disposed) void read(); });
    return () => {
      disposed = true;
      void stop.then((unlisten) => unlisten?.());
    };
  }, []);

  if (!view) return null;
  const targets: GameTarget[] = view.targets?.length
    ? view.targets
    : [view.vm, view.service].filter((t): t is GameTarget => t != null);
  if (view.phase === 'off' && targets.length === 0 && !view.error) return null;

  const isPlus = view.mode === 'plus';
  const title = isPlus ? 'Игровой режим+' : 'Игровой режим';
  const activeCount = targets.filter((t) => t.state !== 'originally_off').length;
  const stoppedCount = targets.filter((t) => t.state === 'stopped').length;
  const restoredCount = targets.filter((t) => t.state === 'restored' || t.state === 'guest_ready' || t.state === 'service_ready' || t.state === 'restored_earlier').length;
  const failedCount = targets.filter((t) => t.state === 'failed').length;
  const inactiveCount = targets.length - activeCount;

  const visibleTargets = isPlus && !showInactive && inactiveCount > 0 && activeCount > 0
    ? targets.filter((t) => t.state !== 'originally_off')
    : targets;

  const canRestore = view.phase === 'on' || view.phase === 'needs_restore';

  return (
    <section className="overview__game" aria-label={title} aria-live="polite">
      <div className="overview__game-heading">
        <div className="overview__game-title">
          <strong>{title}</strong>
          <span>{PHASE[view.phase]}</span>
        </div>
        <div className="overview__game-actions">
          {isPlus && inactiveCount > 0 && activeCount > 0 && (
            <button type="button" className="btn btn--sm" onClick={() => setShowInactive((v) => !v)}>
              {showInactive ? 'Скрыть выключенные' : `Было выключено: ${inactiveCount}`}
            </button>
          )}
          {canRestore && (
            <button
              type="button"
              className="btn btn--sm"
              onClick={() => void gameModeToggle(view.mode ?? undefined)}
            >
              {view.phase === 'needs_restore' ? 'Повторить восстановление' : 'Выключить'}
            </button>
          )}
        </div>
      </div>
      {isPlus && targets.length > 0 && (
        <div className="overview__game-summary">
          {view.phase === 'restoring'
            ? `Восстановлено: ${restoredCount} из ${activeCount}`
            : `Остановлено: ${stoppedCount} из ${activeCount}`}
          {failedCount > 0 ? ` · Ошибок: ${failedCount}` : ''}
        </div>
      )}
      {visibleTargets.length > 0 && (
        <ul className={isPlus ? 'overview__game-list overview__game-list--plus' : 'overview__game-list'}>
          {visibleTargets.map((target, i) => (
            <li key={`${target.category ?? ''}:${target.name}:${i}`} className={`game-target game-target--${target.state}`}>
              <span className="game-target__name">
                {isPlus && target.category && CATEGORY[target.category] && (
                  <em className="game-target__cat">{CATEGORY[target.category]}</em>
                )}
                {target.name}
              </span>
              <span className="game-target__state">{STEP[target.state] ?? 'Статус неизвестен'}</span>
              {target.detail && <small>{target.detail}</small>}
            </li>
          ))}
        </ul>
      )}
      {view.error && !targets.some((t) => t.detail === view.error) && <p>{view.error}</p>}
    </section>
  );
}
