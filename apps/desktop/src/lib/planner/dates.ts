/** Local-calendar date helpers. Dates are `YYYY-MM-DD`, times `HH:MM`, weekdays 1 = Monday .. 7 = Sunday. */
const pad = (n: number) => String(n).padStart(2, "0");

export function ymd(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function parseYmd(s: string): Date {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y ?? 1970, (m ?? 1) - 1, d ?? 1);
}

export function addDays(s: string, n: number): string {
  const d = parseYmd(s);
  d.setDate(d.getDate() + n);
  return ymd(d);
}

/** Monday of the week containing `s`. */
export function mondayOf(s: string): string {
  const d = parseYmd(s);
  return addDays(s, -((d.getDay() + 6) % 7));
}

/** 1 = Monday .. 7 = Sunday. */
export function isoWeekday(s: string): number {
  return ((parseYmd(s).getDay() + 6) % 7) + 1;
}

export function toMinutes(hhmm: string): number {
  const [h, m] = hhmm.split(":").map(Number);
  return (h ?? 0) * 60 + (m ?? 0);
}

export function fromMinutes(min: number): string {
  const c = Math.max(0, Math.min(24 * 60 - 1, Math.round(min)));
  return `${pad(Math.floor(c / 60))}:${pad(c % 60)}`;
}

export function localMs(date: string, hhmm: string): number {
  const d = parseYmd(date);
  d.setMinutes(toMinutes(hhmm));
  return d.getTime();
}

/** `m:ss` or `h:mm:ss`. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

/** "in 1 h 05 min" / "in 12 min" / "in 40 s". */
export function untilLabel(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  if (s < 90) return `${s} s`;
  const m = Math.ceil(s / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${pad(m % 60)} min`;
}

export const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "Mon 3 Mar". */
export function dayLabel(s: string): string {
  const d = parseYmd(s);
  return `${WEEKDAYS[isoWeekday(s) - 1]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

/** "3 Mar - 9 Mar 2025" for a Monday. */
export function weekLabel(monday: string): string {
  const a = parseYmd(monday);
  const b = parseYmd(addDays(monday, 6));
  return `${a.getDate()} ${MONTHS[a.getMonth()]} – ${b.getDate()} ${MONTHS[b.getMonth()]} ${b.getFullYear()}`;
}

/** Relative label for due dates: "Today", "Tomorrow", "Yesterday", else `dayLabel`. */
export function relativeDay(date: string, today: string): string {
  if (date === today) return "Today";
  if (date === addDays(today, 1)) return "Tomorrow";
  if (date === addDays(today, -1)) return "Yesterday";
  return dayLabel(date);
}
