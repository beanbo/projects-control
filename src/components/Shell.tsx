import type { ReactNode } from 'react';
import { useStore } from '@/app/store';
import { TitleBar } from './TitleBar';
import { Sidebar } from './Sidebar';
import './Shell.css';

function NoticeBar() {
  const notices = useStore((s) => s.notices);
  const dismiss = useStore((s) => s.dismissNotice);
  if (notices.length === 0) return null;
  return (
    <div className="notices" role="status" aria-live="polite">
      {notices.map((n, i) => (
        <div key={`${n.key}:${i}`} className={`notice notice--${n.level.toLowerCase()}`}>
          <span className="notice__text">{n.text}</span>
          <button type="button" className="notice__close" onClick={() => dismiss(i)} aria-label="Скрыть уведомление">
            ✕
          </button>
        </div>
      ))}
    </div>
  );
}

/** Оболочка: заголовок 36 · сайдбар 264 · контент. */
export function Shell({ children }: { children: ReactNode }) {
  return (
    <div className="shell">
      <TitleBar />
      <div className="shell__body">
        <Sidebar />
        <main className="shell__content">
          <NoticeBar />
          {children}
        </main>
      </div>
    </div>
  );
}
