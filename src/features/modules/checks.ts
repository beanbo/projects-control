import { useEffect, useState } from 'react';
import type { ModuleView, Proc, Status5 } from '@/bridge/ipc-types';
import { fmtDateTime, fmtDuration } from '@/lib/format';

export function useCheckClock() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 5_000);
    return () => window.clearInterval(timer);
  }, []);
  return Math.max(now, Date.now());
}

export function checkIsStale(p: Proc, now: number): boolean {
  const checked = p.checked_at == null ? NaN : Date.parse(p.checked_at);
  if (!Number.isFinite(checked)) return p.fresh_for_sec != null;
  return checked > now || (p.fresh_for_sec != null && now - checked >= p.fresh_for_sec * 1_000);
}

export function checkTime(p: Proc, now: number): string {
  const checked = p.checked_at == null ? NaN : Date.parse(p.checked_at);
  if (!Number.isFinite(checked)) return 'Время проверки неизвестно';
  if (checked > now) return 'Проверьте часы агента';
  return `${fmtDateTime(p.checked_at)}${checkIsStale(p, now) ? ' · устарела' : ''}`;
}

export function agentReadout(m: ModuleView, now: number): string {
  const last = m.transport.last_ok ? Date.parse(m.transport.last_ok) : NaN;
  if (!Number.isFinite(last) || last > now) return 'Нет подтверждённого ответа агента';
  const age = Math.floor((now - last) / 1000);
  return `Ответ агента ${age < 60 ? `${age} с` : fmtDuration(age)} назад`;
}

export interface Problem {
  title: string;
  detail: string;
  nextStep?: string;
  level: Status5;
}

const isProblem = (s: Status5 | undefined) => s === 'err' || s === 'degraded' || s === 'suspect';

/** Состояние проверки не зависит от прочитанности ленты. */
export function currentProblems(m: ModuleView, now: number): Problem[] {
  const status = m.status;
  if (m.manifest.planned || status?.status === 'idle') return [];
  if (m.transport.state === 'Down') {
    return [{ title: 'Связь с агентом', detail: status?.status_detail || 'Агент не отвечает',
      nextStep: 'Проверьте, запущен ли агент', level: status?.status === 'err' ? 'err' : 'suspect' }];
  }
  const statusSection = m.transport.sections.status;
  if (statusSection?.state === 'err' && ['Decode', 'Auth'].includes(statusSection.kind)) {
    return [{ title: 'Проверка агента', detail: statusSection.text,
      nextStep: 'Проверьте адрес агента и настройку доступа', level: 'suspect' }];
  }
  const checks: Problem[] = (status?.procs ?? []).flatMap((p) => {
    if (p.level === 'idle') return [];
    if (checkIsStale(p, now)) {
      return [{ title: p.name, detail: checkTime(p, now), nextStep: p.next_step, level: 'suspect' as const }];
    }
    return p.id && isProblem(p.level)
      ? [{ title: p.name, detail: p.detail || p.state, nextStep: p.next_step, level: p.level }]
      : [];
  });
  if (status && isProblem(status.status) && checks.length === 0) {
    checks.push({ title: status.status_text, detail: status.status_detail, level: status.status });
  }
  return checks;
}
