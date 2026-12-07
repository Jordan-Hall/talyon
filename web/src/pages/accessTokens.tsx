import { useMemo, useState } from "react";
import { Problem } from "../api/http";
import { Security, type AccessToken } from "../api/security";
import { useApp } from "../app/context";
import { ErrorNote, Field, Loading, Notice, useLoad, useSubmit } from "../ui/ui";

/** What an assistant may be allowed to do; reading is always included. */
const PERMISSIONS = [
  { id: "settings", label: "Change settings, strategies and channels", hint: "An armed device follows these changes, so they can lead to trades." },
  { id: "views", label: "Save and open chart views", hint: "" },
  { id: "alerts", label: "Add and change price alerts", hint: "" },
  { id: "disarm", label: "Ask a device to disarm", hint: "It can never arm one, or place or close a trade." },
] as const;
const NAMES: Record<string, string> = { read: "read", settings: "settings", views: "chart views", alerts: "alerts", disarm: "disarm", computer: "your computer's AI" };
const LASTS = [["7", "1 week"], ["30", "1 month"], ["90", "3 months"], ["365", "1 year"]] as const;

const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

/** Tokens a member gives to their own AI assistant, so it can use their account over MCP. */
export function AccessTokens() {
  const { hub } = useApp();
  const api = useMemo(() => new Security(hub), [hub]);
  const [list, reload] = useLoad(() => api.accessTokens(), [api]);
  const [open, setOpen] = useState(false);
  const [made, setMade] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [scopes, setScopes] = useState<readonly string[]>([]);
  const [days, setDays] = useState("90");
  const [password, setPassword] = useState("");
  const [asking, setAsking] = useState<number | null>(null);
  const address = `${location.origin}/v1/mcp`;

  const create = useSubmit(async () => {
    const { token } = await api.createAccessToken({ password, name: name.trim(), scopes: [...scopes], days: Number(days) });
    setPassword("");
    setName("");
    setScopes([]);
    setOpen(false);
    setMade(token);
    reload();
  });
  async function remove(t: AccessToken) {
    try {
      await api.deleteAccessToken(t.id);
      setNotice(`${t.name} can no longer use your account.`);
    } catch (e) {
      setNotice(e instanceof Problem ? e.message : "The token was not deleted. Try again.");
    }
    setAsking(null);
    reload();
  }
  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      setNotice(`${what} copied.`);
    } catch {
      setNotice("Copying is blocked here: select the text and copy it.");
    }
  }

  return (
    <section className="card" aria-labelledby="access-tokens">
      <h2 id="access-tokens">AI assistants</h2>
      <p>
        Let an assistant that supports MCP read your account, and change only
        what you allow. Give it this address and an access token.
      </p>
      <p>
        <code>{address}</code>{" "}
        <button type="button" onClick={() => void copy(address, "Address")}>Copy address</button>
      </p>
      {notice && <Notice>{notice}</Notice>}
      {made && (
        <div role="group" aria-label="New access token">
          <p>Copy your token now. It is shown only here; keep it as private as your password.</p>
          <p><code style={{ overflowWrap: "anywhere" }}>{made}</code></p>
          <button type="button" className="primary" onClick={() => void copy(made, "Token")}>Copy token</button>{" "}
          <button type="button" onClick={() => setMade(null)}>I have saved it</button>
        </div>
      )}
      {list.state === "loading" && <Loading what="your access tokens" />}
      {list.state === "failed" && <ErrorNote message={list.message} />}
      {list.state === "ready" && list.value.tokens.length > 0 && (
        <ul>
          {list.value.tokens.map((t) => (
            <li key={t.id}>
              <strong>{t.name}</strong>: {t.scopes.map((s) => NAMES[s] ?? s).join(", ")}.{" "}
              <span className="muted">
                Ends {day(t.expires_ms)}. {t.last_used_ms ? `Last used ${day(t.last_used_ms)}.` : "Not used yet."}
              </span>{" "}
              {asking === t.id ? (
                <>
                  <button type="button" className="danger" onClick={() => void remove(t)}>Delete {t.name}</button>{" "}
                  <button type="button" onClick={() => setAsking(null)}>Keep it</button>
                </>
              ) : (
                <button type="button" aria-label={`Delete ${t.name}`} onClick={() => setAsking(t.id)}>Delete</button>
              )}
            </li>
          ))}
        </ul>
      )}
      {!open && !made && (
        <button type="button" onClick={() => { setNotice(null); setOpen(true); }}>Create access token</button>
      )}
      {open && (
        <form className="form" onSubmit={create.submit}>
          <Field label="Name" required maxLength={60} value={name} onValue={setName} hint="What will use it, so you know which one to delete." />
          <fieldset>
            <legend>It can read your account. Also allow it to:</legend>
            {PERMISSIONS.map((p) => (
              <label key={p.id} style={{ display: "block" }}>
                <input
                  type="checkbox"
                  checked={scopes.includes(p.id)}
                  onChange={(e) => setScopes(e.target.checked ? [...scopes, p.id] : scopes.filter((s) => s !== p.id))}
                />{" "}
                {p.label}
                {p.hint && <span className="hint" style={{ display: "block" }}>{p.hint}</span>}
              </label>
            ))}
          </fieldset>
          <label className="field">
            Lasts
            <select value={days} onChange={(e) => setDays(e.target.value)}>
              {LASTS.map(([d, words]) => <option key={d} value={d}>{words}</option>)}
            </select>
          </label>
          <Field label="Current password" type="password" autoComplete="current-password" required value={password} onValue={setPassword} />
          <ErrorNote message={create.error} />
          <button className="primary" disabled={create.busy}>{create.busy ? "Creating…" : "Create access token"}</button>
          <button type="button" disabled={create.busy} onClick={() => { setPassword(""); setOpen(false); }}>Cancel</button>
        </form>
      )}
      <p className="muted">Changing your password or signing out everywhere deletes every token.</p>
    </section>
  );
}
