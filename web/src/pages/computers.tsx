import { useMemo, useState } from "react";
import { Computers, computerWords, type OwnComputer } from "../api/computers";
import { friendlyError } from "../api/http";
import { useApp } from "../app/context";
import { ErrorNote, Field, Loading, Notice, useLoad, useSubmit } from "../ui/ui";

/** The one command that installs, pairs and starts it, from this site's own address so a brand's members stay with their brand. */
export function InstallHelp({ site }: { site: string }) {
  const commands: [string, string, string][] = [
    ["Windows", "PowerShell", `$hub='${site}'; irm "$hub/pkg/computer/install.ps1" | iex`],
    ["Linux", "a terminal", `curl -fsSL ${site}/pkg/computer/install.sh | sh -s -- ${site}`],
  ];
  return (
    <details>
      <summary>Set up the computer first</summary>
      <p>On the computer that has Claude Code, run its command. It shows a code and waits. After that it starts by itself when you sign in to that computer.</p>
      {commands.map(([name, where, command]) => (
        <div key={name}>
          <p><strong>{name}</strong>, in {where}</p>
          <pre style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}><code>{command}</code></pre>
          <button type="button" aria-label={`Copy the ${name} command`} onClick={() => void navigator.clipboard.writeText(command).catch(() => undefined)}>Copy</button>
        </div>
      ))}
      <p className="muted">There is no Mac version yet.</p>
    </details>
  );
}

/** The code a computer shows, then whose computer it is, then the password. */
export function AddComputer({ onDone }: { onDone: (name: string | null) => void }) {
  const { hub } = useApp();
  const api = useMemo(() => new Computers(hub), [hub]);
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [found, setFound] = useState<string | null>(null);
  const next = useSubmit(async () => {
    if (found === null) setFound((await api.look(code.trim())).name);
    else {
      await api.pair(code.trim(), password);
      setPassword("");
      onDone(found);
    }
  });
  return (
    <form className="form" onSubmit={next.submit}>
      {found === null && <InstallHelp site={window.location.origin} />}
      {found === null ? (
        <Field label="Code" required maxLength={12} autoComplete="off" value={code} onValue={setCode} hint="The code the computer shows, such as ABCD-EFGH." />
      ) : (
        <>
          <p><strong>Add {found}?</strong></p>
          <p>It will be able to read your account and journal. It cannot change settings, arm a device or trade. Only continue if this code is on a computer of yours.</p>
          <Field label="Current password" type="password" autoComplete="current-password" required value={password} onValue={setPassword} />
        </>
      )}
      <ErrorNote message={next.error} />
      <button className="primary" disabled={next.busy}>{found === null ? "Continue" : "Add computer"}</button>
      <button type="button" disabled={next.busy} onClick={() => onDone(null)}>Cancel</button>
    </form>
  );
}

/** The member's own computers, whose AI answers on their other devices. */
export function OwnComputers() {
  const { hub } = useApp();
  const api = useMemo(() => new Computers(hub), [hub]);
  const [list, reload] = useLoad(() => api.list(), [api]);
  const [adding, setAdding] = useState(false);
  const [asking, setAsking] = useState<number | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  async function remove(c: OwnComputer) {
    try {
      await api.remove(c.id);
      setNotice(`${c.name} can no longer use your account.`);
    } catch (e) {
      setNotice(`The computer was not removed. ${friendlyError(e)}`);
    }
    setAsking(null);
    reload();
  }
  return (
    <section className="card" aria-labelledby="own-computers">
      <h2 id="own-computers">Your computers&rsquo; AI</h2>
      <p>Ask the AI installed on your own computer from any of your devices. It uses your subscription; your sign-in stays on that computer.</p>
      {notice && <Notice>{notice}</Notice>}
      {list.state === "loading" && <Loading what="your computers" />}
      {list.state === "failed" && <ErrorNote message={list.message} />}
      {list.state === "ready" && list.value.computers.length > 0 && (
        <ul>
          {list.value.computers.map((c) => (
            <li key={c.id}>
              <strong>{c.name}</strong> <span className="muted">{computerWords(c)}</span>{" "}
              {asking === c.id ? (
                <>
                  <button type="button" className="danger" onClick={() => void remove(c)}>Remove {c.name}</button>{" "}
                  <button type="button" onClick={() => setAsking(null)}>Keep it</button>
                </>
              ) : (
                <button type="button" aria-label={`Remove ${c.name}`} onClick={() => setAsking(c.id)}>Remove</button>
              )}
            </li>
          ))}
        </ul>
      )}
      {adding ? (
        <AddComputer onDone={(name) => { setAdding(false); if (name) setNotice(`${name} was added.`); reload(); }} />
      ) : (
        <button type="button" onClick={() => { setNotice(null); setAdding(true); }}>Add a computer</button>
      )}
    </section>
  );
}
