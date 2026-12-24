// One signal: what it says in plain English, and the channel's own message.
// Every piece of text is rendered as text by React, never as HTML.

import type { Signal } from "../api/types";
import { describe, kindLabel } from "./describe";

const WHEN = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short" });

export function formatWhen(ms: number): string {
  return WHEN.format(new Date(ms));
}

const STOP_LINE = /^(Emergency stop|Stop)\b/;
const TARGET_LINE = /^Targets?\b/;

function lineClass(line: string, index: number): string {
  if (index === 0) return "signal-line signal-line-main";
  if (STOP_LINE.test(line)) return "signal-line signal-line-row is-stop";
  if (TARGET_LINE.test(line)) return "signal-line signal-line-row is-target";
  return "signal-line signal-line-row";
}

export function SignalCard({ signal, showChannel = true }: { signal: Signal; showChannel?: boolean }) {
  const lines = describe(signal);
  const side = signal.call?.side ?? null;
  return (
    <article className="card signal" aria-label={`${kindLabel(signal)} from ${signal.channel || "a channel"}`}>
      <header className="signal-head">
        <span className={`tag tag-${signal.kind}${side ? ` tag-${side}` : ""}`}>
          {signal.kind === "call" && side ? <span aria-hidden="true">{side === "buy" ? "▲ " : "▼ "}</span> : null}
          {kindLabel(signal)}
        </span>
        {showChannel && <span className="signal-channel">{signal.channel || "Channel"}</span>}
        <time className="muted" dateTime={new Date(signal.at_ms).toISOString()}>
          {formatWhen(signal.at_ms)}
        </time>
      </header>
      <ul className="signal-lines">
        {lines.map((line, i) => (
          <li key={i} className={lineClass(line, i)}>{line}</li>
        ))}
      </ul>
      {(signal.edited || signal.voice) && (
        <p className="muted small">
          {signal.edited && "The channel corrected this message. "}
          {signal.voice && "Read from a voice note, so a number may be misheard."}
        </p>
      )}
      {signal.text && (
        <details className="original">
          <summary>The channel said</summary>
          <p className="original-text">{signal.text}</p>
        </details>
      )}
    </article>
  );
}
