/** Приём потока `CoreMessage` (§4.2): подписка через `tauri::ipc::Channel`; в dev-браузере — фикстура. */
import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import type { CoreMessage } from '@/app/store';

let started = false;

function deliver(m: CoreMessage) {
  // Ленивый импорт store, чтобы избежать цикла на этапе загрузки модулей.
  void import('@/app/store').then(({ useStore }) => useStore.getState().applyCoreMessage(m));
}

async function subscribeOnce(): Promise<void> {
  const ch = new Channel<CoreMessage>();
  ch.onmessage = deliver;
  await invoke('core_subscribe', { channel: ch });
}

/** Первичная подписка. В dev-браузере (без Tauri) применяет статическую фикстуру. */
export async function connect(): Promise<void> {
  if (started) return;
  started = true;
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      try {
        const snap = (await import('../../tests/fixtures/snapshot.json')).default as unknown as CoreMessage;
        deliver(snap);
      } catch {
        // фикстуры нет — пустой экран
      }
    }
    return;
  }
  await subscribeOnce();
  reportFirstPaint();
}

/** Переподписка при разрыве `seq` (§4.2). */
export async function resubscribe(): Promise<void> {
  if (!isTauri()) return;
  await subscribeOnce();
}

function reportFirstPaint() {
  requestAnimationFrame(() => {
    const t = performance.now();
    void invoke('ui_ready', { firstPaintMs: t }).catch(() => {});
  });
}
