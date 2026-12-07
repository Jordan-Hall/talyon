// The short form a member answers before the brand's licensed gold order flow
// is sent to them (the hub refused with reason "certify"). Each question is a
// plain yes or no; anything but "no" to all of them means the exchange treats
// the member as professional, which the brand's licence does not cover.

import { useEffect, useState } from "react";

import { friendlyError } from "../api/http";
import { fetchCertification, sendCertification, type Call, type CertificationPage } from "./api";

export function CertificationForm({ call, onCertified }: { call: Call; onCertified: () => void }) {
  const [page, setPage] = useState<CertificationPage | null>(null);
  const [answers, setAnswers] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  useEffect(() => {
    let live = true;
    fetchCertification(call).then((p) => { if (live) setPage(p); }).catch((e: unknown) => { if (live) setNote(`Could not load the questions. ${friendlyError(e)}`); });
    return () => { live = false; };
  }, [call]);
  if (!page) return <p className="of-muted" role="status">{note || "Loading the questions…"}</p>;
  const complete = page.questions.every((q) => q.key in answers);
  async function submit() {
    setBusy(true); setNote("");
    try {
      const c = await sendCertification(call, answers);
      if (c.status === "non_professional") onCertified();
      else setNote("Your answers mean the exchange counts you as a professional user. Your brand's licence covers private use only, so gold order flow is not available to you here.");
    } catch (e) {
      setNote(`Your answers were not saved. ${friendlyError(e)}`);
    } finally {
      setBusy(false);
    }
  }
  return (
    <form className="of-certify" onSubmit={(e) => { e.preventDefault(); void submit(); }}>
      <p>Your brand pays the exchange for this data for members who use it privately. Answer these to confirm that is you.</p>
      {page.questions.map((q) => (
        <fieldset key={q.key}>
          <legend>{q.question}</legend>
          {([false, true] as const).map((v) => (
            <label key={String(v)}>
              <input type="radio" name={`of-cert-${q.key}`} checked={answers[q.key] === v} onChange={() => setAnswers((a) => ({ ...a, [q.key]: v }))} />{" "}
              {v ? "Yes" : "No"}
            </label>
          ))}
        </fieldset>
      ))}
      {note && <p className="of-caution" role="alert">▲ {note}</p>}
      <button type="submit" className="button primary" disabled={!complete || busy}>{busy ? "Saving your answers…" : "Save my answers"}</button>
    </form>
  );
}
