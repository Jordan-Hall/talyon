import { useState } from "react";
import type { Trading, UnfinishedOrder } from "../api/trading";
import { planAnswerDecoder } from "../api/trading";
import { unknownValue } from "../api/decode";
import { friendlyError } from "../api/http";

const sentence = (s: string) => `${s.trim().replace(/\.$/, "")}.`;

/** Orders that stopped half-way: what is in place, what is not, and one press to finish or cancel. Nothing is sent before that. */
export function UnfinishedOrders({ api, orders, refresh }: { api: Pick<Trading, "core">; orders: readonly UnfinishedOrder[]; refresh: () => unknown }) {
  const [busy, setBusy] = useState("");
  const [said, setSaid] = useState("");
  const press = async (o: UnfinishedOrder, finish: boolean) => {
    setBusy(o.id);
    setSaid("");
    try {
      if (finish) {
        const a = await api.core(`/orders/plan/${o.id}/finish`, planAnswerDecoder, "POST", {});
        setSaid(a.ok ? "Done. Everything is in place." : `Still not finished. ${sentence(a.stopped ?? (a.missing.join(". ") || "Check your trades"))}`);
      } else {
        await api.core(`/orders/plan/${o.id}/cancel`, unknownValue, "POST", {});
        setSaid("Done. Nothing more is sent.");
      }
    } catch (e) {
      setSaid(friendlyError(e));
    } finally {
      setBusy("");
      await refresh();
    }
  };
  if (!orders.length && !said) return null;
  return (
    <>
      {orders.map((o) => (
        <section key={o.id} role="alert" className="trading-alert-banner" aria-label={o.title}>
          <h2>{o.title}</h2>
          {o.in_place.length > 0 && <><h3>In place</h3><ul>{o.in_place.map((w) => <li key={w}>{sentence(w)}</li>)}</ul></>}
          <h3>Not in place</h3>
          <ul>{o.missing.map((w) => <li key={w}>{sentence(w)}</li>)}</ul>
          {o.finish_note && <p>{o.finish ? `${o.finish}: ${o.finish_note}` : o.finish_note}</p>}
          {o.cancel && <p>{o.cancel}: {o.cancel_note}</p>}
          <div className="trading-actions">
            {o.finish && <button className="btn-primary" disabled={busy !== ""} onClick={() => void press(o, true)}>{busy === o.id ? "Working…" : o.finish}</button>}
            {o.cancel && <button className="btn-compact" disabled={busy !== ""} onClick={() => void press(o, false)}>{o.cancel}</button>}
          </div>
        </section>
      ))}
      {said && <p role="status" className="trading-note">{said}</p>}
    </>
  );
}

/** A change in the balance the broker's history never explained: what was seen, what was made of it, and what can be done. */
export function BalanceWarning({ api, words, refresh }: { api: Pick<Trading, "core">; words: string; refresh: () => unknown }) {
  if (!words) return null;
  return (
    <section role="alert" className="trading-alert-banner" aria-label="Your balance changed">
      <p>{words}</p>
      <div className="trading-actions">
        <a className="btn-compact" href="/rules">Open Rules</a>
        <button className="btn-compact" onClick={() => void api.core("/warning/read", unknownValue, "POST", {}).then(refresh, refresh)}>OK</button>
      </div>
    </section>
  );
}
