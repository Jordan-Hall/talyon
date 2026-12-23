// One panel over the page: from the bottom on a phone, in the middle on a wide
// screen. Escape and the backdrop close it, and focus goes back where it was.
import { useEffect, useId, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";

const FOCUSABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary, [tabindex="0"]';

export function Sheet({ title, onClose, onBack, children }: { title: string; onClose: () => void; onBack?: (() => void) | undefined; children: ReactNode }) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement;
    const scroll = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = scroll;
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);
  // Each step of a sheet starts at its first field, or at its title.
  useEffect(() => {
    const el = box.current;
    if (!el || el.contains(document.activeElement) && document.activeElement !== el) return;
    (el.querySelector<HTMLElement>("[data-first]") ?? el).focus();
  }, [title]);
  // On the page itself, so no page's own styles reach into it.
  return createPortal(
    <div className="sheet-scrim" onMouseDown={(e) => { if (e.target === e.currentTarget) close.current(); }}>
      <div
        ref={box}
        className="sheet"
        role="dialog"
        aria-modal="true"
        aria-labelledby={id}
        tabIndex={-1}
        onKeyDown={(e) => {
          if (e.key === "Escape") { e.stopPropagation(); close.current(); return; }
          if (e.key !== "Tab") return;
          const all = [...e.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)];
          const first = all[0], last = all.at(-1);
          if (!first || !last) return;
          if (e.shiftKey && (document.activeElement === first || document.activeElement === e.currentTarget)) { e.preventDefault(); last.focus(); }
          else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
        }}
      >
        <header className="sheet-head">
          {onBack && <button type="button" className="icon-button" aria-label="Back" onClick={onBack}>‹</button>}
          <h2 id={id}>{title}</h2>
          <button type="button" className="icon-button" aria-label="Close" onClick={onClose}>×</button>
        </header>
        {children}
      </div>
    </div>,
    document.body,
  );
}
