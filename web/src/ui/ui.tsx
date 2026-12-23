import { isListed } from "../app/seo";
import { siteOf } from "../api/types";
import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type InputHTMLAttributes,
  type ReactNode,
} from "react";

import { friendlyError } from "../api/http";
import { useApp } from "../app/context";
import { PageTitle, useFramed } from "../app/PageTitle";
import { Link } from "../app/router";

/** The views inside one page (Signals: Inbox, Performance…). Each is an address, so it can be linked and reloaded. */
export function SubTabs({ label, tabs }: { label: string; tabs: { to: string; label: string; current: boolean }[] }) {
  return (
    <nav className="subtabs" aria-label={label}>
      {tabs.map((t) => (
        <Link key={t.to} to={t.to} aria-current={t.current ? "page" : undefined}>
          {t.label}
        </Link>
      ))}
    </nav>
  );
}

type FieldProps = Omit<
  InputHTMLAttributes<HTMLInputElement>,
  "id" | "onChange" | "value"
> & {
  label: string;
  value: string;
  onValue: (v: string) => void;
  hint?: string | undefined;
};

/** A labelled input, with its hint read out by screen readers. */
export function Field({ label, value, onValue, hint, ...rest }: FieldProps) {
  const id = useId();
  const hintId = `${id}-hint`;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        value={value}
        onChange={(e) => onValue(e.target.value)}
        aria-describedby={hint ? hintId : undefined}
        {...rest}
      />
      {hint && (
        <p className="hint" id={hintId}>
          {hint}
        </p>
      )}
    </div>
  );
}

export function ErrorNote({ message }: { message: string | null }) {
  return message ? (
    <p className="error" role="alert">
      {message}
    </p>
  ) : null;
}

export function Notice({ children }: { children: ReactNode }) {
  return (
    <p className="notice" role="status">
      {children}
    </p>
  );
}

export function Page({
  title,
  intro,
  children,
}: {
  title: string;
  intro?: ReactNode;
  children: ReactNode;
}) {
  const { brand } = useApp();
  useEffect(() => {
    // A page search engines list keeps the title it is listed under.
    if (!isListed(window.location.pathname)) document.title = `${title} · ${siteOf(brand).name}`;
  }, [title, brand]);
  const framed = useFramed();
  return (
    <section className="page" aria-labelledby="page-title">
      <header className="page-heading">
        {!framed && <span className="eyebrow">{siteOf(brand).name}</span>}
        <PageTitle>{title}</PageTitle>
        {intro && <p className="intro">{intro}</p>}
      </header>
      {children}
    </section>
  );
}

/** A form submit that shows a busy state and a plain-English error. */
export function useSubmit(run: () => Promise<void>): {
  busy: boolean;
  error: string | null;
  submit: (e?: { preventDefault(): void }) => void;
  setError: (e: string | null) => void;
} {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = useCallback(
    (e?: { preventDefault(): void }) => {
      e?.preventDefault();
      if (busy) return;
      setBusy(true);
      setError(null);
      run()
        .catch((err: unknown) => setError(friendlyError(err)))
        .finally(() => setBusy(false));
    },
    [busy, run],
  );
  return { busy, error, submit, setError };
}

export type Loaded<T> =
  | { state: "loading" }
  | { state: "ready"; value: T }
  | { state: "failed"; message: string };

/** Load something when the page opens (and again when `deps` change). */
export function useLoad<T>(
  load: () => Promise<T>,
  deps: readonly unknown[],
  retainReadyOnReload = false,
): [Loaded<T>, () => void] {
  const [state, setState] = useState<Loaded<T>>({ state: "loading" });
  const [nonce, setNonce] = useState(0);
  const previousDeps = useRef(deps);
  useEffect(() => {
    let live = true;
    const sameResource = deps.length === previousDeps.current.length && deps.every((value, index) => Object.is(value, previousDeps.current[index]));
    previousDeps.current = [...deps];
    setState(previous => retainReadyOnReload && sameResource && previous.state === "ready" ? previous : { state: "loading" });
    load()
      .then((value) => live && setState({ state: "ready", value }))
      .catch(
        (e: unknown) =>
          live && setState({ state: "failed", message: friendlyError(e) }),
      );
    return () => {
      live = false;
    };
  }, [...deps, nonce]);
  const reload = useCallback(() => setNonce((n) => n + 1), []);
  return [state, reload];
}

export function Loading({ what }: { what: string }) {
  return (
    <p className="muted" aria-live="polite">
      Loading {what}…
    </p>
  );
}
