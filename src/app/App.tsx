import { useEffect } from 'react';
import { Shell } from '@/components/Shell';
import { useStore } from './store';
import { connect } from '@/bridge/core';
import { moduleRefresh, refreshAll, uiIntentAck, updateStatus, type UpdateView } from '@/bridge/commands';
import { OverviewPage } from '@/features/modules/OverviewPage';
import { ModulePage } from '@/features/modules/ModulePage';
import { SettingsPage } from '@/features/settings/SettingsPage';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { ErrorBoundary } from '@/components/ErrorBoundary';
import { NotificationCenter } from '@/features/notifications/NotificationCenter';
import type { ModuleTab } from './ui-slice';

/** Маршруты: overview | module/:id/:tab | settings — состояние в слайсе ui. */
export default function App() {
  const route = useStore((s) => s.route);
  const pending = useStore((s) => s.pendingIntent);

  useEffect(() => {
    void connect();
    void updateStatus().then((u) => useStore.getState().setUpdate(u)).catch(() => {});
    // Навигация из меню трея и события обновлений.
    let unNav: (() => void) | undefined;
    let unUpd: (() => void) | undefined;
    void import('@tauri-apps/api/event')
      .then(async ({ listen }) => {
        unNav = await listen<string>('pc:navigate', (e) => {
          const s = useStore.getState();
          if (e.payload === 'settings') s.navigate({ kind: 'settings' });
          else if (e.payload === 'notifications') { s.navigate({ kind: 'overview' }); s.toggleNotif(); }
        });
        unUpd = await listen<UpdateView>('pc:update', (e) => {
          useStore.getState().setUpdate(e.payload);
        });
      })
      .catch(() => {});
    return () => {
      unNav?.();
      unUpd?.();
    };
  }, []);

  // Глобальные клавиатурные шорткаты: Esc, Alt+←, F5/Ctrl+R, Ctrl+F.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const s = useStore.getState();
      if (e.key === 'Escape') {
        if (s.confirm) return; // ConfirmDialog обрабатывает сам с учётом busy
        if (s.notifOpen) {
          e.preventDefault();
          s.closeNotif();
        }
        return;
      }
      if (e.altKey && e.key === 'ArrowLeft') {
        if (s.route.kind !== 'overview') {
          e.preventDefault();
          s.navigate({ kind: 'overview' });
        }
        return;
      }
      if (e.key === 'F5' || ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'r')) {
        e.preventDefault();
        if (s.route.kind === 'module') void moduleRefresh(s.route.id);
        else void refreshAll();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'f') {
        if (s.route.kind === 'module' && (s.route.tab === 'events' || s.route.tab === 'state')) {
          e.preventDefault();
          window.dispatchEvent(new CustomEvent('pc:focus-search'));
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  // Интент активации тоста: навигация + диалог + подтверждение получения (§3.6).
  useEffect(() => {
    if (!pending) return;
    const { intent, token } = pending;
    const s = useStore.getState();
    if (intent.kind === 'OpenModule') {
      s.openModule(intent.id as string, (intent.tab as ModuleTab) ?? 'events');
    } else if (intent.kind === 'ConfirmAction') {
      s.openModule(intent.id as string, 'state');
      const m = useStore.getState().modules[intent.id as string];
      const a = m?.actions?.find((x) => x.id === intent.action_id);
      s.openConfirm({
        moduleId: intent.id as string,
        actionId: intent.action_id,
        title: a?.label ?? intent.action_id,
        body: a?.confirm?.body ?? '',
        verb: a?.confirm?.verb ?? (a?.label ?? 'Подтвердить'),
        danger: a?.kind === 'danger',
      });
    }
    void uiIntentAck(Number(token));
    useStore.setState({ pendingIntent: null });
  }, [pending?.token]);

  return (
    <ErrorBoundary>
      <Shell>
        {route.kind === 'overview' && <OverviewPage />}
        {route.kind === 'module' && <ModulePage key={route.id} id={route.id} tab={route.tab} />}
        {route.kind === 'settings' && <SettingsPage />}
      </Shell>
      <NotificationCenter />
      <ConfirmDialog />
    </ErrorBoundary>
  );
}
