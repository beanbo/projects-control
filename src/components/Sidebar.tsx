import { useStore } from '@/app/store';
import { count, NOUNS } from '@/lib/format';
import { guardedText, T } from '@/lib/texts';
import { statusColor } from '@/features/modules/model';
import { rankOf } from '@/features/modules/order';
import { barHeight, parseHealth } from '@/features/modules/health';
import type { ModuleView } from '@/bridge/ipc-types';
import pkg from '../../package.json';
import './Sidebar.css';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

const isGuarded = (m: ModuleView) => !!m.status?.guard?.mode;
const dotColor = (m: ModuleView) => (m.status ? statusColor(m.status.status) : 'var(--idle)');

function ModuleRow({ m, active }: { m: ModuleView; active: boolean }) {
  const openModule = useStore((s) => s.openModule);
  const bars = parseHealth(m.status?.health_24h);
  return (
    <div className={cx('mod', active && 'mod--active', m.manifest.planned && 'mod--planned')} onClick={() => openModule(m.id as string)}>
      <span className="mod__dot" style={{ background: dotColor(m) }} />
      <span className="mod__name">{m.manifest.name}</span>
      {m.attn.count > 0 && <span className={cx('mod__badge', m.attn.err ? 'mod__badge--err' : 'mod__badge--warn')}>{m.attn.count}</span>}
      {bars && (
        <span className="minibars" aria-hidden>
          {bars.map((b, i) => (
            <span key={i} className="minibars__b" style={{ background: statusColor(b.level), height: barHeight(b, 6, 8) }} />
          ))}
        </span>
      )}
    </div>
  );
}

/** Сайдбар 264 px: Обзор · Уведомления · Сторож · модули · Настройки (app-spec.md п. 3.1). */
export function Sidebar() {
  const route = useStore((s) => s.route);
  const notifOpen = useStore((s) => s.notifOpen);
  const modules = useStore((s) => s.modules);
  const order = useStore((s) => s.order);
  const update = useStore((s) => s.update);
  const navigate = useStore((s) => s.navigate);
  const toggleNotif = useStore((s) => s.toggleNotif);
  const hasUpdate = Boolean(
    update?.latest_version &&
    (update.phase === 'available' || update.phase === 'downloading' || update.phase === 'verifying' || update.phase === 'installing'),
  );

  const list = order.map((id) => modules[id]).filter(Boolean).sort((a, b) => rankOf(a) - rankOf(b));
  // Модули в планах — список дел: в счётчике модулей и в сводке сторожа не участвуют.
  const live = list.filter((m) => !m.manifest.planned);
  const attnTotal = live.reduce((a, m) => a + m.attn.count, 0);
  const guarded = live.filter(isGuarded).length;
  const activeId = route.kind === 'module' ? route.id : null;

  return (
    <aside className="sidebar">
      <div className={cx('nav', route.kind === 'overview' && !notifOpen && 'nav--active')} onClick={() => navigate({ kind: 'overview' })}>
        <span className="nav__label">{T.overview}</span>
        <span className="nav__meta">{count(live.length, NOUNS.module)}</span>
      </div>
      <div className={cx('nav', notifOpen && 'nav--active')} onClick={toggleNotif}>
        <span className="nav__label">{T.notifications}</span>
        {attnTotal > 0 && <span className="badge">{attnTotal}</span>}
      </div>
      <div className="guard">
        <div className="guard__text">
          <div className="guard__k">{T.guard}</div>
          <div className="guard__v">{guardedText(guarded, live.length)}</div>
        </div>
        <div className="guard__dots">
          {live.map((m) => (
            <span key={m.id as string} className="guard__dot" style={{ background: dotColor(m) }} />
          ))}
        </div>
      </div>
      <nav className="sidebar__mods">
        {list.map((m) => (
          <ModuleRow key={m.id as string} m={m} active={activeId === m.id} />
        ))}
      </nav>
      <div className={cx('nav', route.kind === 'settings' && 'nav--active')} onClick={() => navigate({ kind: 'settings' })}>
        <span className="nav__label">{T.settings}</span>
        <span className="nav__version">
          {hasUpdate && <span className="nav__upd-dot" title={`Доступно обновление v${update?.latest_version}`} />}
          v{pkg.version}
        </span>
      </div>
    </aside>
  );
}
