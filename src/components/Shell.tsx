import type { ReactNode } from 'react';
import { TitleBar } from './TitleBar';
import { Sidebar } from './Sidebar';
import './Shell.css';

/** Оболочка: заголовок 36 · сайдбар 264 · контент. */
export function Shell({ children }: { children: ReactNode }) {
  return (
    <div className="shell">
      <TitleBar />
      <div className="shell__body">
        <Sidebar />
        <main className="shell__content">{children}</main>
      </div>
    </div>
  );
}
