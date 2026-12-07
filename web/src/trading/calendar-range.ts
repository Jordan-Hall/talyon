/** Day, week or month: how much of the economic calendar one view shows. All dates are UTC days. */
export type CalendarSpan = "Day" | "Week" | "Month";

const DAY = 86_400_000;

/** Midnight UTC of the day holding `ms`. */
export function utcDay(ms: number): number {
  return Math.floor(ms / DAY) * DAY;
}

/** The days a span shows around `anchor`: one day, Monday to Sunday, or the calendar month. */
export function spanDays(span: CalendarSpan, anchor: number): number[] {
  const a = utcDay(anchor);
  let from = a,
    to = a;
  if (span === "Week") {
    const dow = (new Date(a).getUTCDay() + 6) % 7; // Monday = 0
    from = a - dow * DAY;
    to = from + 6 * DAY;
  } else if (span === "Month") {
    const d = new Date(a);
    from = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1);
    to = Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 1) - DAY;
  }
  const out: number[] = [];
  for (let t = from; t <= to; t += DAY) out.push(t);
  return out;
}

/** The month as rows of seven, Monday first; null pads days outside it. */
export function monthGrid(anchor: number): (number | null)[][] {
  const days = spanDays("Month", anchor);
  const lead = (new Date(days[0] ?? utcDay(anchor)).getUTCDay() + 6) % 7;
  const cells: (number | null)[] = [...Array<null>(lead).fill(null), ...days];
  while (cells.length % 7) cells.push(null);
  const rows: (number | null)[][] = [];
  for (let i = 0; i < cells.length; i += 7) rows.push(cells.slice(i, i + 7));
  return rows;
}

/** One step back (-1) or forward (1) by the span. */
export function stepSpan(span: CalendarSpan, anchor: number, by: number): number {
  const a = utcDay(anchor);
  if (span === "Day") return a + by * DAY;
  if (span === "Week") return a + by * 7 * DAY;
  const d = new Date(a);
  const y = d.getUTCFullYear(),
    m = d.getUTCMonth() + by;
  const last = new Date(Date.UTC(y, m + 1, 0)).getUTCDate();
  return Date.UTC(y, m, Math.min(d.getUTCDate(), last));
}
