// The hub's order-flow reads (docs/ORDERFLOW.md, "Hub interface"):
// `GET /v1/orderflow` for what is on offer and `GET /v1/orderflow/history`
// for past frames (scrolling back, filling a gap, market replay).

import { array, bool, nullable, num, object, oneOf, str, unknownValue, withDefault, type Decoder, type Infer } from "../api/decode";
import { decodeFrame, type Frame, type Kind } from "./frames";

export type Call = <T>(path: string, decoder: Decoder<T>, opts?: { method?: "GET" | "PUT"; body?: unknown }) => Promise<T>;

const symbolDecoder = object({
  sym: str,
  source: withDefault(str, ""),
  pd: withDefault(num, 2),
  qd: withDefault(num, 8),
  lot: withDefault(num, 1),
  venues: withDefault(array(object({ id: num, label: str })), []),
  res: withDefault(array(num), [1000, 5000, 15000]),
});
export type OrderflowSymbol = Infer<typeof symbolDecoder>;

export const infoDecoder = object({
  enabled: withDefault(bool, false),
  symbols: withDefault(array(symbolDecoder), []),
  /** The brand's own licensed gold feed: offered here, and whether this member may receive it. */
  brand_gold: withDefault(object({ offered: withDefault(bool, false), certified: withDefault(bool, false) }), { offered: false, certified: false }),
});
export type OrderflowInfo = Infer<typeof infoDecoder>;

export function fetchInfo(call: Call): Promise<OrderflowInfo> {
  return call("/v1/orderflow", infoDecoder);
}

// ---- gold certification ----------------------------------------------------
// Exchange gold data is licensed for members who use it privately. A member
// answers these before the hub sends it (refusal reason "certify").

const certificationDecoder = object({
  status: oneOf(["non_professional", "professional"] as const),
  version: num,
  certified_ms: num,
});
export type Certification = Infer<typeof certificationDecoder>;

const certificationPageDecoder = object({
  version: num,
  questions: array(object({ key: str, question: str })),
  certification: withDefault(nullable(certificationDecoder), null),
});
export type CertificationPage = Infer<typeof certificationPageDecoder>;

export function fetchCertification(call: Call): Promise<CertificationPage> {
  return call("/v1/me/orderflow/certification", certificationPageDecoder);
}

/** Answers keyed by question; true means "yes". */
export async function sendCertification(call: Call, answers: Record<string, boolean>): Promise<Certification> {
  return (await call("/v1/me/orderflow/certification", object({ certification: certificationDecoder }), { method: "PUT", body: { answers } })).certification;
}

export interface HistoryQuery {
  sym: string;
  from: number;
  to: number;
  venues: readonly number[];
  kinds: readonly Kind[];
  /** Heat column length: 1000, 5000 or 15000 ms. */
  res: number;
}

export function historyPath(q: HistoryQuery): string {
  const p = new URLSearchParams({
    sym: q.sym,
    from: String(Math.floor(q.from)),
    to: String(Math.ceil(q.to)),
    venues: q.venues.join(","),
    kinds: q.kinds.join(","),
    res: String(q.res),
  });
  return `/v1/orderflow/history?${p.toString().replaceAll("%2C", ",")}`;
}

const historyDecoder = object({ frames: array(unknownValue), truncated: withDefault(bool, false) });

export interface History { frames: Frame[]; truncated: boolean; broken: number }

/** Past frames, oldest first. A broken frame is left out and counted. */
export async function fetchHistory(call: Call, q: HistoryQuery): Promise<History> {
  const raw = await call(historyPath(q), historyDecoder);
  const frames: Frame[] = [];
  let broken = 0;
  for (const v of raw.frames) {
    try {
      const f = decodeFrame(v);
      if (f) frames.push(f);
    } catch {
      broken++;
    }
  }
  return { frames: sortForReplay(frames), truncated: raw.truncated, broken };
}

/** The time a frame stands for, for replay order. Frames without one sort first. */
export function frameTime(f: Frame): number {
  switch (f.k) {
    case "heat": case "trades": case "dom": case "mark": return f.t;
    case "bar": return f.t + f.d;
    case "tape": return f.p[0]?.ms ?? 0;
    default: return -Infinity;
  }
}

/** Stable sort by time, so a replay plays in the order things happened. */
export function sortForReplay(frames: Frame[]): Frame[] {
  return frames.map((f, i) => ({ f, i, t: frameTime(f) })).sort((a, b) => a.t - b.t || a.i - b.i).map((x) => x.f);
}
