import { useState } from "react";
import { DISCLAIMER_TITLE, acceptDisclaimer, disclaimerAccepted, disclaimerParagraphs } from "./disclaimer";

/** Blocks the site until the visitor accepts the risk disclaimer once (per version). */
export function DisclaimerGate({ brand }: { brand: string }) {
  const [accepted, setAccepted] = useState(() => disclaimerAccepted());
  const [ticked, setTicked] = useState(false);
  if (accepted) return null;
  return (
    <div className="disclaimer-gate" role="dialog" aria-modal="true" aria-labelledby="disclaimer-title">
      <div className="disclaimer-card">
        <h2 id="disclaimer-title">{DISCLAIMER_TITLE}</h2>
        {disclaimerParagraphs(brand).map((p) => (
          <p key={p}>{p}</p>
        ))}
        <label className="disclaimer-tick">
          <input type="checkbox" checked={ticked} onChange={(e) => setTicked(e.target.checked)} /> I have read and accept
          this. I use {brand} at my own risk.
        </label>
        <button
          type="button"
          className="button primary"
          disabled={!ticked}
          onClick={() => {
            acceptDisclaimer();
            setAccepted(true);
          }}
        >
          Accept and continue
        </button>
      </div>
    </div>
  );
}

/** The disclaimer as a page section (Terms). */
export function DisclaimerText({ brand }: { brand: string }) {
  return (
    <section className="disclaimer-box">
      <h2>{DISCLAIMER_TITLE}</h2>
      {disclaimerParagraphs(brand).map((p) => (
        <p key={p}>{p}</p>
      ))}
    </section>
  );
}
