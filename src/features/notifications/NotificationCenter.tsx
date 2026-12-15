import { useStore } from '@/app/store';
import { notifMarkRead } from '@/bridge/commands';
import { fmtTime } from '@/lib/format';
import { unreadText } from '@/lib/texts';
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
  const navigate = useStore((s) => s.navigate);
  const closeNotif = useStore((s) => s.closeNotif);
  if (!open) return null;

  const items = selectUnread(modules, orderArr);
  const unread = items.reduce((total, group) => total + group.count, 0);
  const toasts = settings?.toasts;
  const summary = toasts?.selected_checks_only ? 'по выбранным проверкам' : toasts
    ? [toasts.err && 'сбой', toasts.guard && 'сторож', toasts.warn && 'предупреждения', toasts.biz && 'события'].filter(Boolean).join(' · ') || 'выключены'
    : '';
  // «Не беспокоить» включается из трея; пока активно — тостов нет, события копятся здесь.
  const dndUntil = toasts && toasts.dnd_until_ms > Date.now() ? toasts.dnd_until_ms : 0;
  const foot = !toasts?.enabled ? 'выключены' : dndUntil
    ? `тихо до ${new Date(dndUntil).toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' })}`
    : summary;

  return (
    <>
      <div className="nc__scrim" onClick={closeNotif} />
      <aside className="nc">
        <div className="nc__head">
          <div>
            <div className="nc__title">Уведомления</div>
            <div className="nc__sub">{unreadText(unread)} · по всем модулям</div>
          </div>
          <div className="nc__headacts">
            <button className="btn" onClick={() => void notifMarkRead(null)}>
              Прочитано
            </button>
            <button className="nc__close" onClick={closeNotif} aria-label="Закрыть">
              ✕
            </button>
          </div>
        </div>
        <div className="nc__list">
          {items.length === 0 && <div className="nc__empty">Непрочитанных нет</div>}
          {items.map((it) => (
            <div key={it.key} className="nc__item" role="button" tabIndex={0} onClick={() => openModule(it.moduleId, 'events')} onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openModule(it.moduleId, 'events'); } }}>
              <span className="nc__dot" style={{ background: statusColor(it.event.level === 'err' ? 'err' : 'suspect') }} />
              <div className="nc__body">
                <div className="nc__meta">
                  <span className="nc__mod">{it.moduleName}</span>
                  <span className="nc__when">
                    {fmtTime(it.event.ts)} · {it.event.src}
                  </span>
                  {it.count > 1 && <span className="nc__repeat" aria-label={unreadText(it.count)}>×{it.count}</span>}
                </div>
                <div className="nc__text" title={it.event.text}>{it.event.text}</div>
              </div>
              <span className="nc__open">Открыть →</span>
            </div>
          ))}
        </div>
        <div className="nc__foot" role="button" tabIndex={0} onClick={() => { closeNotif(); navigate({ kind: 'settings' }); }} onKeyDown={(e) => { if (e.key === 'Enter') { closeNotif(); navigate({ kind: 'settings' }); } }}>
          <span className="nc__foottext">Windows-уведомления: {foot}</span>
          <span className="nc__footlink">настроить →</span>
        </div>
      </aside>
    </>
  );
}
