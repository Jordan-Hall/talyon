// The marks this build ships with, by brand. A logo the brand uploaded to its
// hub comes before these, and a brand with neither shows its first letter.
import type { ReactNode } from "react";

const WING = "M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z";

/** Talyon's three talons. The wings take the text colour, so they read on light and dark. */
function Talyon() {
  return (
    <svg viewBox="0 0 100 100" width={32} height={32} aria-hidden="true" className="mark-talyon">
      <path fill="currentColor" fillRule="evenodd" d={WING} />
      <path fill="currentColor" fillRule="evenodd" transform="matrix(-1 0 0 1 100 0)" d={WING} />
      <path className="mark-gold" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z" />
    </svg>
  );
}

const MARKS: Record<string, () => ReactNode> = { talyon: Talyon };

export function BrandMark({ id, name }: { id: string; name: string }) {
  const Mark = Object.hasOwn(MARKS, id) ? MARKS[id] : undefined;
  return Mark ? <Mark /> : <span className="brand-mark" aria-hidden="true">{name.charAt(0).toUpperCase()}</span>;
}
