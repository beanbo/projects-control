import { useStore } from '@/app/store';
import { notifMarkRead } from '@/bridge/commands';
import { fmtTime } from '@/lib/format';
import { statusColor } from '@/features/modules/model';
import { selectUnread } from './selectors';
import './NotificationCenter.css';

/** Центр уведомлений (спека 3.4): непрочитанные по всем модулям, «Открыть →», «Прочитано». */
export function NotificationCenter() {
  const open = useStore((s) => s.notifOpen);
  const modules = useStore((s) => s.modules);
  const orderArr = useStore((s) => s.order);
  const settings = useStore((s) => s.settings);
  const openModule = useStore((s) => s.openModule);
  const closeNotif = useStore((s) => s.closeNotif);
  if (!open) return null;

  const items = selectUnread(modules, orderArr);
  const toasts = settings?.toasts;
  const summary = toasts
    ? [toasts.err && 'сбой', toasts.guard && 'сторож', toasts.warn && 'предупреждения', toasts.biz && 'события'].filter(Boolean).join(' · ') || 'выключены'
    : '';
  // «Не беспокоить» включается из трея; пока активно — тостов нет, события копятся здесь.
  const dndUntil = toasts && toasts.dnd_until_ms > Date.now() ? toasts.dnd_until_ms : 0;
  const foot = dndUntil
    ? `тихо до ${new Date(dndUntil).toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' })}`
    : summary;

  return (
    <>
      <div className="nc__scrim" onClick={closeNotif} />
      <aside className="nc">
        <div className="nc__head">
          <span>Уведомления</span>
          <button className="linkbtn" onClick={() => void notifMarkRead(null)}>
            Прочитано
          </button>
        </div>
        <div className="nc__list">
          {items.length === 0 && <div className="nc__empty">Непрочитанных нет</div>}
          {items.map((it, i) => (
            <div key={i} className="nc__item">
              <span className="nc__dot" style={{ background: statusColor(it.event.level === 'err' ? 'err' : 'suspect') }} />
              <div className="nc__body">
                <div className="nc__meta">
                  <span className="nc__mod">{it.moduleName}</span>
                  <span className="nc__time">{fmtTime(it.event.ts)}</span>
                  <span className="nc__src">{it.event.src}</span>
                </div>
                <div className="nc__text">{it.event.text}</div>
              </div>
              <button
                className="linkbtn"
                onClick={() => {
                  openModule(it.moduleId, 'events');
                }}
              >
                Открыть →
              </button>
            </div>
          ))}
        </div>
        <div className="nc__foot">Windows-уведомления: {foot} · настроить →</div>
      </aside>
    </>
  );
}
