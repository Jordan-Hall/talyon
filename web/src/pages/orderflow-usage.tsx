// Staff with users.view: a month's order-flow use per member, as the hub's CSV.

import { useState } from "react";

import type { Admin } from "../api/admin";
import { friendlyError } from "../api/http";

/** The month before `now`, as `YYYY-MM` (last month is the usual one to report). */
export function lastMonth(now: Date): string {
  const d = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - 1, 1));
  return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, "0")}`;
}

function save(contents: string, name: string): void {
  const url = URL.createObjectURL(new Blob([contents], { type: "text/csv;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function OrderflowUsageDownload({ admin, now = () => new Date(), saveFile = save }: { admin: Admin; now?: () => Date; saveFile?: (contents: string, name: string) => void }) {
  const [month, setMonth] = useState(() => lastMonth(now()));
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  async function download() {
    setBusy(true); setNote("");
    try {
      const csv = await admin.orderflowUsageCsv(month);
      saveFile(csv, `orderflow-usage-${month}.csv`);
      setNote(`✓ Saved orderflow-usage-${month}.csv`);
    } catch (e) {
      setNote(`▲ The usage report did not download. ${friendlyError(e)}`);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="crm-orderflow-usage" aria-label="Order-flow usage">
      <label>
        Month
        <input type="month" value={month} onChange={(e) => setMonth(e.target.value)} />
      </label>{" "}
      <button type="button" disabled={busy || !month} onClick={() => void download()}>
        {busy ? "Downloading order-flow usage…" : "Download order-flow usage (CSV)"}
      </button>
      {note && <p role="status">{note}</p>}
    </section>
  );
}
