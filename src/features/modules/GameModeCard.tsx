import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  gameModeDismiss,
  gameModeOpenConfig,
  gameModePreview,
  gameModeToggle,
  gameModeView,
  type GameModeKind,
  type GameTarget,
  type GameView,
} from '@/bridge/commands';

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

const STEP_LABEL: Record<string, string> = {
  snapshot: 'Снимок целей',
  stop_elevated: 'Остановка служб (UAC)',
  stop_tasks: 'Отключение задач',
  stop_pause_services: 'Пауза служб',
  stop_apps: 'Закрытие приложений',
  stop_docker_wsl: 'Остановка Docker / WSL2',
  stop_vm: 'Остановка ВМ',
  stop_vms: 'Остановка ВМ',
  stop_service: 'Пауза службы',
  restore_vm: 'Запуск ВМ',
  restore_vms: 'Запуск ВМ',
  restore_elevated: 'Восстановление служб (UAC)',
  restore_docker_wsl: 'Запуск Docker / WSL2',
  restore_pause_services: 'Восстановление служб',
  restore_service: 'Запуск службы',
  restore_tasks: 'Включение задач',
  restore_apps: 'Запуск приложений',
  restore_apps_late: 'Запуск зависимых клиентов',
  ready_vm: 'Ожидание гостевой ОС',
  ready_vms: 'Ожидание гостевой ОС',
};

export function useGameModeView(): GameView | null {
  const [view, setView] = useState<GameView | null>(null);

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

  return view;
}

export function GameModeCard({ view, forceOpen = false, onClose }: { view: GameView | null; forceOpen?: boolean; onClose?: () => void }) {
  const [showInactive, setShowInactive] = useState(false);
  const [selectedMode, setSelectedMode] = useState<GameModeKind>('plus');
  const [preview, setPreview] = useState<GameTarget[] | null>(null);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [previewErr, setPreviewErr] = useState<string | null>(null);

  useEffect(() => {
    if (!view) return;
    if (view.mode) {
      setSelectedMode(view.mode);
    } else if (!view.has_plus && view.has_standard) {
      setSelectedMode('standard');
    }
  }, [view?.mode, view?.has_plus, view?.has_standard]);

  if (!view) return null;
  const liveTargets: GameTarget[] = view.targets?.length
    ? view.targets
    : [view.vm, view.service].filter((t): t is GameTarget => t != null);
  const activeRun = view.phase !== 'off' || liveTargets.length > 0 || Boolean(view.error);
  if (!activeRun && !forceOpen) return null;

  const currentMode: GameModeKind = view.mode ?? (selectedMode === 'plus' && view.has_plus ? 'plus' : 'standard');
  const isPlus = currentMode === 'plus';
  const title = isPlus ? 'Игровой режим+' : 'Игровой режим';
  const targets = liveTargets.length > 0 ? liveTargets : (preview ?? []);
  const activeCount = targets.filter((t) => t.state !== 'originally_off').length;
  const stoppedCount = targets.filter((t) => t.state === 'stopped').length;
  const restoredCount = targets.filter((t) => t.state === 'restored' || t.state === 'guest_ready' || t.state === 'service_ready' || t.state === 'restored_earlier').length;
  const failedCount = targets.filter((t) => t.state === 'failed').length;
  const inactiveCount = targets.length - activeCount;

  const visibleTargets = isPlus && !showInactive && inactiveCount > 0 && activeCount > 0
    ? targets.filter((t) => t.state !== 'originally_off')
    : targets;

  const canEnable = view.phase === 'off' && (isPlus ? Boolean(view.has_plus) : Boolean(view.has_standard));
  const canRestore = view.phase === 'on' || view.phase === 'needs_restore';
  const steps = view.steps ?? [];

  const runPreview = async (mode: GameModeKind) => {
    setPreviewBusy(true);
    setPreviewErr(null);
    try {
      const list = await gameModePreview(mode);
      setPreview(list);
    } catch (e) {
      setPreviewErr(typeof e === 'string' ? e : (e as { text?: string })?.text ?? 'Не удалось получить список целей');
    } finally {
      setPreviewBusy(false);
    }
  };

  const dismiss = () => {
    setPreview(null);
    setPreviewErr(null);
    void gameModeDismiss();
    onClose?.();
  };

  return (
    <section className="overview__game" aria-label={title} aria-live="polite">
      <div className="overview__game-heading">
        <div className="overview__game-title">
          <strong>{title}</strong>
          <span>{PHASE[view.phase]}</span>
          {view.phase === 'off' && view.has_standard && view.has_plus && (
            <div className="chips">
              <button
                type="button"
                className={`chip${selectedMode === 'standard' ? ' chip--active' : ''}`}
                onClick={() => { setSelectedMode('standard'); setPreview(null); setPreviewErr(null); }}
              >
                Стандартный
              </button>
              <button
                type="button"
                className={`chip${selectedMode === 'plus' ? ' chip--active' : ''}`}
                onClick={() => { setSelectedMode('plus'); setPreview(null); setPreviewErr(null); }}
              >
                Режим+
              </button>
            </div>
          )}
        </div>
        <div className="overview__game-actions">
          {view.phase === 'off' && (
            <>
              <button type="button" className="btn btn--sm" disabled={previewBusy} onClick={() => void runPreview(currentMode)}>
                {previewBusy ? 'Проверяю…' : 'Проверить цели'}
              </button>
              <button
                type="button"
                className="btn btn--sm"
                onClick={() =>
                  void gameModeOpenConfig(currentMode).catch((e) =>
                    setPreviewErr(typeof e === 'string' ? e : (e as { text?: string })?.text ?? 'Не удалось открыть конфиг'),
                  )
                }
              >
                Конфиг
              </button>
              {canEnable && (
                <button type="button" className="btn btn--sm btn--primary" onClick={() => void gameModeToggle(currentMode)}>
                  Включить
                </button>
              )}
              <button type="button" className="btn btn--sm" onClick={dismiss}>
                Скрыть
              </button>
            </>
          )}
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
      {targets.length > 0 && (
        <div className="overview__game-summary">
          {view.phase === 'off' && liveTargets.length === 0
            ? `Сейчас запущено и будет остановлено: ${activeCount} из ${targets.length}`
            : view.phase === 'restoring'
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
              <span className="game-target__state">
                {view.phase === 'off' && liveTargets.length === 0
                  ? (target.state === 'originally_off' ? 'Не запущено' : 'Будет остановлено')
                  : (STEP[target.state] ?? 'Статус неизвестен')}
              </span>
              {target.detail && <small>{target.detail}</small>}
            </li>
          ))}
        </ul>
      )}
      {steps.length > 0 && (
        <details className="overview__game-steps">
          <summary>Журнал шагов ({steps.length})</summary>
          <ul>
            {steps.map((s, i) => (
              <li key={`${s.step}:${i}`} className={s.ok ? undefined : 'game-target--failed'}>
                <span>{STEP_LABEL[s.step] ?? s.step}</span>
                <span className="mono">{s.ms >= 1000 ? `${(s.ms / 1000).toFixed(1)} с` : `${s.ms} мс`}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {previewErr && <p>{previewErr}</p>}
      {view.error && !targets.some((t) => t.detail === view.error) && <p>{view.error}</p>}
    </section>
  );
}
