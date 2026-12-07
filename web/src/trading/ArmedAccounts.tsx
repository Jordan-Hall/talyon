// What trades for the member now, on any of their devices, and a Disarm that
// reaches that device. Arming stays on the device that holds the login.

import { useCallback, useEffect, useState } from "react";

import { array, bool, num, object, str, unknownValue, type Infer } from "../api/decode";
import { useApp } from "../app/context";
import { ErrorNote, useSubmit } from "../ui/ui";

const armed = object({ login: num, server: str, device_name: str, disarming: bool });
const list = object({ leases: array(armed) });
type Armed = Infer<typeof armed>;

function ArmedRow({ account, onAsked }: { account: Armed; onAsked: () => Promise<void> }) {
  const { hub } = useApp();
  const where = account.device_name || "another device";
  const { busy, error, submit } = useSubmit(async () => {
    await hub.call("/v1/me/account-lease/disarm", unknownValue, {
      method: "POST",
      body: { login: account.login, server: account.server },
    });
    await onAsked();
  });
  return (
    <li className="card account">
      <div>
        <p className="account-login">{account.login}</p>
        <p className="muted small" role="status">
          {account.disarming
            ? `Waiting for ${where} to disarm. If it takes over two minutes, that device is offline or needs the latest app.`
            : `Armed on ${where}. Disarming leaves stops at the broker in place.`}
        </p>
      </div>
      <div className="account-actions">
        <button
          type="button"
          className="danger"
          disabled={busy || account.disarming}
          onClick={() => submit()}
          aria-label={`Disarm ${account.login}`}
        >
          {busy || account.disarming ? "Disarming…" : "Disarm"}
        </button>
        <ErrorNote message={error} />
      </div>
    </li>
  );
}

/** Nothing is shown while no device is armed. */
export function ArmedAccounts() {
  const { hub } = useApp();
  const [accounts, setAccounts] = useState<Armed[]>([]);
  const load = useCallback(async () => {
    try {
      const answer = await hub.call("/v1/me/account-leases", list);
      setAccounts(answer.leases);
    } catch {
      // Keep the last answer; the next look replaces it.
    }
  }, [hub]);
  const waiting = accounts.some((a) => a.disarming);
  useEffect(() => {
    void load();
    const timer = setInterval(() => {
      if (!document.hidden) void load();
    }, waiting ? 3_000 : 15_000);
    return () => clearInterval(timer);
  }, [load, waiting]);
  if (accounts.length === 0) return null;
  return (
    <section aria-labelledby="armed-title">
      <h2 id="armed-title">Trading now</h2>
      <ul className="list">
        {accounts.map((a) => (
          <ArmedRow key={`${a.login} ${a.server}`} account={a} onAsked={load} />
        ))}
      </ul>
    </section>
  );
}
