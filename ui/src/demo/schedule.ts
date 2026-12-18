import type { JobSchedule } from "../lib/api";

export function nextRun(s: JobSchedule, after: number): number | null {
  if (s.kind === "interval") return after + s.minutes * 60;
  const m = /^(\d{1,2}):(\d{2})$/.exec(s.at.trim());
  if (!m || s.days.length === 0) return null;
  const start = new Date(after * 1000);
  for (let offset = 0; offset <= 7; offset++) {
    const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + offset, Number(m[1]), Number(m[2]));
    if (s.days.includes((d.getDay() + 6) % 7) && d.getTime() / 1000 > after) return Math.floor(d.getTime() / 1000);
  }
  return null;
}
