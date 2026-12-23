import { accountLabel } from "../api/paper-desk";
import { useDesk } from "../trading/desk";
import { ErrorNote } from "../ui/ui";

/** The one thing to do when no account is in use. `words` say what this page shows once one is. */
export function ConnectCard({ words }: { words: string }) {
  const { desk, accounts, link, problem } = useDesk();
  const connecting = link.state === "connecting";
  if (connecting || (accounts === null && !problem)) return <p role="status" className="trading-muted">{connecting ? "Opening your account…" : "Loading your accounts…"}</p>;
  const unanswered = desk.unanswered();
  const again = unanswered ?? accounts?.find((a) => link.state === "off" && a.id === link.last) ?? null;
  return (
    <section className="connect-card" aria-labelledby="connect-title">
      <h2 id="connect-title">{again ? `Continue with ${accountLabel(again)}` : "Connect an account"}</h2>
      <p>
        {unanswered ? "An order on this account has had no answer. Log in to check it before you place another. " : ""}
        {words} {again ? "" : "Use your MT5 account, or a paper account with pretend money."}
      </p>
      <ErrorNote message={problem} />
      <div className="row-actions">
        {again && (
          <button type="button" className="primary" onClick={() => (again.paper ? void desk.usePaper(again).catch(() => desk.open()) : desk.open({ at: "login", id: again.id }))}>
            {again.paper ? "Open it" : "Log in"}
          </button>
        )}
        <button type="button" className={again ? "" : "primary"} onClick={() => desk.open(again ? { at: "list" } : { at: "mt5" })}>{again ? "Choose another account" : "Connect an MT5 account"}</button>
        {!again && <button type="button" onClick={() => desk.open(accounts?.length ? { at: "list" } : { at: "paper" })}>{accounts?.length ? "Your accounts" : "New paper account"}</button>}
      </div>
    </section>
  );
}
