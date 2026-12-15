import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import appIcon from '@/assets/app-icon.svg';
import { useStore } from '@/app/store';
import './TitleBar.css';

function useWindowControls() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void win.isMaximized().then(setMaximized);
    void win.onResized(() => void win.isMaximized().then(setMaximized)).then((u) => {
      if (disposed) u();
      else unlisten = u;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
  return {
    maximized,
    minimize: () => isTauri() && void getCurrentWindow().minimize(),
    toggleMaximize: () => isTauri() && void getCurrentWindow().toggleMaximize(),
    close: () => isTauri() && void getCurrentWindow().close(),
  };
}

/** Кастомный заголовок 36 px: марка · имя · свернуть / развернуть / закрыть. */
export function TitleBar() {
  const w = useWindowControls();
  const update = useStore((s) => s.update);
  const navigate = useStore((s) => s.navigate);
  const showUpdateChip = Boolean(
    update?.latest_version &&
    (update.phase === 'available' || update.phase === 'downloading' || update.phase === 'verifying' || update.phase === 'installing'),
  );
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar__brand" data-tauri-drag-region>
        <img className="titlebar__logo" src={appIcon} width={16} height={16} alt="" />
        <span className="titlebar__name">Projects control</span>
      </div>
      <div className="titlebar__right">
        {showUpdateChip && update?.latest_version && (
          <button
            type="button"
            className="titlebar__upd"
            onClick={() => navigate({ kind: 'settings' })}
            title={`Доступно обновление v${update.latest_version}`}
          >
            {update.phase === 'downloading'
              ? `↓ v${update.latest_version}…`
              : update.phase === 'installing'
                ? `Установка v${update.latest_version}…`
                : `↑ v${update.latest_version}`}
          </button>
        )}
        <div className="titlebar__controls">
        <button type="button" className="wc" onClick={w.minimize} title="Свернуть" aria-label="Свернуть">
          <span className="wc__min" />
        </button>
        <button
          type="button"
          className="wc"
          onClick={w.toggleMaximize}
          title={w.maximized ? 'Восстановить' : 'Развернуть'}
          aria-label={w.maximized ? 'Восстановить' : 'Развернуть'}
        >
          <span className={w.maximized ? 'wc__restore' : 'wc__max'} />
        </button>
        <button type="button" className="wc wc--close" onClick={w.close} title="Закрыть" aria-label="Закрыть">
          <span className="wc__close" />
        </button>
        </div>
      </div>
    </header>
  );
}
