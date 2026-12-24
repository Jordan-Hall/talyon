// The saved settings of an account that is not connected in this browser. The
// devices trading it pull each save, so it can be set up from anywhere.

import { useEffect, useRef, useState } from "react";

import { array, num, object, unknownValue, withDefault } from "../api/decode";
import { HubError } from "../api/http";
import { jsonObjectDecoder, type Json } from "../api/trading";
import { accountDecoder, type Account } from "../api/types";
import { useApp } from "../app/context";
import { ErrorNote, useSubmit } from "../ui/ui";
import { RiskControls, riskPatch, validateRiskSettings, type RiskField } from "./risk-controls";

const answer = object({ config: object({ version: num, settings: jsonObjectDecoder }), defaults: withDefault(jsonObjectDecoder, {}) });
/** An account never set up starts from the usual settings, as it does in the apps. */
const startFrom = ({ config, defaults }: ReturnType<typeof answer>): Saved => (Object.keys(config.settings).length ? config : { version: config.version, settings: defaults });
const list = object({ accounts: array(accountDecoder) });
type Saved = { version: number; settings: { [key: string]: Json } };

function Editor({ account }: { account: Account }) {
  const { hub } = useApp();
  const path = `/v1/accounts/${account.id}/config`;
  const [saved, setSaved] = useState<Saved | null>(null);
  const [edits, setEdits] = useState<ReadonlyMap<RiskField, Json>>(new Map());
  const [note, setNote] = useState("");
  const [tries, setTries] = useState(0);
  const [failed, setFailed] = useState(false);
  const left = useRef(false);
  useEffect(() => {
    left.current = false;
    return () => {
      left.current = true;
    };
  }, []);
  useEffect(() => {
    let live = true;
    setFailed(false);
    hub
      .call(path, answer)
      .then((a) => {
        if (live) setSaved(startFrom(a));
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [hub, path, tries]);

  const patched = (settings: Saved["settings"]) =>
    [...edits].reduce((s, [field, value]) => riskPatch(s, field, value), settings);

  const { busy, error, submit } = useSubmit(async () => {
    if (!saved || edits.size === 0) return;
    // Only what was changed here goes over the newest copy: another device may have saved meanwhile.
    for (let attempt = 0; ; attempt++) {
      const now = startFrom(await hub.call(path, answer));
      const settings = patched(now.settings);
      validateRiskSettings(settings);
      try {
        await hub.call(path, unknownValue, {
          method: "PUT",
          body: { base_version: now.version, settings, source: "web" },
        });
        if (left.current) return;
        setSaved({ version: now.version + 1, settings });
        setEdits(new Map());
        setNote("Saved. Your devices pick it up when they are next online.");
        return;
      } catch (e) {
        if (attempt >= 2 || !(e instanceof HubError && e.status === 409)) throw e;
      }
    }
  });

  if (failed)
    return (
      <>
        <ErrorNote message="Could not load this account's settings. Check your connection and try again." />
        <button type="button" onClick={() => setTries((n) => n + 1)}>
          Try again
        </button>
      </>
    );
  if (!saved)
    return (
      <p className="trading-muted" role="status">
        Loading settings…
      </p>
    );
  return (
    <form onSubmit={submit}>
      <RiskControls
        settings={patched(saved.settings)}
        disabled={busy}
        onChange={(field, value) => {
          setEdits((m) => new Map(m).set(field, value));
          setNote("");
        }}
      />
      <ErrorNote message={error} />
      {note && <p role="status">{note}</p>}
      <button disabled={busy || edits.size === 0}>{busy ? "Saving…" : "Save protections"}</button>
    </form>
  );
}

/** Nothing is shown for a member without an account. */
export function StoredSettings() {
  const { hub } = useApp();
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [chosen, setChosen] = useState(0);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    hub
      .call("/v1/accounts", list)
      .then((a) => {
        if (live) setAccounts(a.accounts);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [hub]);
  const account = accounts.find((a) => a.id === chosen) ?? accounts[0];
  if (failed) return <ErrorNote message="Could not load your accounts. Reload the page to try again." />;
  if (!account) return null;
  return (
    <section aria-labelledby="stored-settings-title">
      <h2 id="stored-settings-title">Saved settings</h2>
      <p className="trading-muted">
        What you save here reaches every device that trades this account. You don't need to connect it on this page.
      </p>
      {accounts.length > 1 && (
        <label>
          Account
          <select value={account.id} onChange={(e) => setChosen(Number(e.target.value))}>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.login} on {a.server}
              </option>
            ))}
          </select>
        </label>
      )}
      <Editor key={account.id} account={account} />
    </section>
  );
}
