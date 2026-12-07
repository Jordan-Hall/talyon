import { useMemo, useState } from "react";
import { Problem } from "../api/http";
import { Security } from "../api/security";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { AccessTokens } from "./accessTokens";
import { OwnComputers } from "./computers";
import {
  ErrorNote,
  Field,
  Loading,
  Notice,
  Page,
  useLoad,
  useSubmit,
} from "../ui/ui";

type Editing =
  | { kind: "none" }
  | { kind: "password" }
  | { kind: "start-authenticator" }
  | { kind: "authenticator"; secret: string }
  | { kind: "start-email" }
  | { kind: "email" }
  | { kind: "off"; method: "totp" | "email" }
  | { kind: "recovery" }
  | { kind: "codes"; codes: string[] };

export function SecurityPage() {
  const { user } = useApp();
  return user?.must_change_password ? <ChooseOwnPassword /> : <SecuritySettings />;
}

/**
 * The first sign-in with a one-time password from staff: the member chooses
 * their own before anything else opens (the hub refuses everything else).
 */
function ChooseOwnPassword() {
  const { hub, brand, user } = useApp();
  const api = useMemo(() => new Security(hub), [hub]);
  const [password, setPassword] = useState("");
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const action = useSubmit(async () => {
    if (next !== repeat) throw new Problem("The new passwords do not match.");
    await api.changePassword(password, next);
    setPassword("");
    setNext("");
    setRepeat("");
    hub.session.passwordChosen();
  });
  return (
    <Page title="Choose your own password">
      <form className="form card" onSubmit={action.submit}>
        <p>
          {user?.email} was set up with a one-time password. Choose your own to
          finish signing in to {brand.name}; the one-time password stops working.
        </p>
        <Field label="One-time password" type="password" autoComplete="current-password" required value={password} onValue={setPassword} />
        <Field label="New password" type="password" autoComplete="new-password" required minLength={10} value={next} onValue={setNext} />
        <Field label="Repeat new password" type="password" autoComplete="new-password" required value={repeat} onValue={setRepeat} />
        <ErrorNote message={action.error} />
        <button className="primary" disabled={action.busy}>
          {action.busy ? "Saving…" : "Save my password"}
        </button>
      </form>
    </Page>
  );
}

function SecuritySettings() {
  const { hub } = useApp();
  const api = useMemo(() => new Security(hub), [hub]);
  const [status, reload] = useLoad(() => api.status(), [api]);
  const [editing, setEditing] = useState<Editing>({ kind: "none" });
  const [password, setPassword] = useState("");
  const [next, setNext] = useState("");
  const [repeat, setRepeat] = useState("");
  const [code, setCode] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  function finish(message: string, codes: string[] | null = null) {
    setEditing(codes?.length ? { kind: "codes", codes } : { kind: "none" });
    setNotice(message);
    setPassword("");
    setNext("");
    setRepeat("");
    setCode("");
    reload();
  }
  const action = useSubmit(async () => {
    switch (editing.kind) {
      case "password":
        if (next !== repeat)
          throw new Problem("The new passwords do not match.");
        await api.changePassword(password, next);
        finish("Password changed. Your other devices have been signed out.");
        break;
      case "start-authenticator": {
        const setup = await api.startAuthenticator(password);
        setPassword("");
        setEditing({ kind: "authenticator", secret: setup.secret });
        break;
      }
      case "authenticator":
        finish(
          "Authenticator enabled.",
          (await api.confirmAuthenticator(code.trim())).recovery_codes,
        );
        break;
      case "start-email":
        await api.startEmail(password);
        setPassword("");
        setEditing({ kind: "email" });
        break;
      case "email":
        finish(
          "Email sign-in codes enabled.",
          (await api.confirmEmail(code.trim())).recovery_codes,
        );
        break;
      case "off":
        await api.turnOff(password, editing.method);
        finish("Sign-in method turned off.");
        break;
      case "recovery":
        finish(
          "Your old recovery codes no longer work.",
          (await api.recovery(password)).recovery_codes,
        );
        break;
      case "none":
      case "codes":
        break;
      default: {
        const exhaustive: never = editing;
        return exhaustive;
      }
    }
  });
  function choose(e: Editing) {
    setPassword("");
    setNext("");
    setRepeat("");
    setCode("");
    action.setError(null);
    setNotice(null);
    setEditing(e);
  }
  const needsPassword = [
    "password",
    "start-authenticator",
    "start-email",
    "off",
    "recovery",
  ].includes(editing.kind);
  return (
    <Page title="Sign-in and security">
      <p>
        <Link to="/account">Your account</Link>
      </p>
      {notice && <Notice>{notice}</Notice>}
      {status.state === "loading" && <Loading what="your security settings" />}
      {status.state === "failed" && (
        <>
          <ErrorNote message={status.message} />
          <button onClick={reload}>Try again</button>
        </>
      )}
      {editing.kind === "none" && status.state === "ready" && (
        <div className="card">
          <h2>Password</h2>
          <button onClick={() => choose({ kind: "password" })}>
            Change password
          </button>
          <h2>Two-step sign-in</h2>
          <p>Authenticator app: {status.value.totp ? "On" : "Off"}</p>
          <button
            onClick={() =>
              choose(
                status.value.totp
                  ? { kind: "off", method: "totp" }
                  : { kind: "start-authenticator" },
              )
            }
          >
            {status.value.totp
              ? "Turn off authenticator"
              : "Set up authenticator"}
          </button>
          <p>Email codes: {status.value.email_codes ? "On" : "Off"}</p>
          <button
            disabled={!status.value.email_ready && !status.value.email_codes}
            onClick={() =>
              choose(
                status.value.email_codes
                  ? { kind: "off", method: "email" }
                  : { kind: "start-email" },
              )
            }
          >
            {status.value.email_codes
              ? "Turn off email codes"
              : "Set up email codes"}
          </button>
          {!status.value.email_ready && (
            <p className="muted">
              Email delivery is not configured. Ask the brand's staff.
            </p>
          )}
          {(status.value.totp || status.value.email_codes) && (
            <>
              <p>{status.value.recovery_left} recovery codes remain.</p>
              <button onClick={() => choose({ kind: "recovery" })}>
                Generate new recovery codes
              </button>
            </>
          )}
        </div>
      )}
      {editing.kind === "none" && <AccessTokens />}
      {editing.kind === "none" && <OwnComputers />}
      {editing.kind === "codes" && (
        <section className="card">
          <h2>Save your recovery codes</h2>
          <p>
            Keep these somewhere private. Each code works once. They are shown
            only here.
          </p>
          <ul>
            {editing.codes.map((c) => (
              <li key={c}>
                <code>{c}</code>
              </li>
            ))}
          </ul>
          <button onClick={() => choose({ kind: "none" })}>
            I have saved them
          </button>
        </section>
      )}
      {editing.kind !== "none" && editing.kind !== "codes" && (
        <form className="form card" onSubmit={action.submit}>
          <h2>
            {editing.kind === "password"
              ? "Change password"
              : editing.kind === "off"
                ? "Turn off this sign-in method"
                : editing.kind === "recovery"
                  ? "Replace recovery codes"
                  : "Confirm your sign-in method"}
          </h2>
          {needsPassword && (
            <Field
              label="Current password"
              type="password"
              autoComplete="current-password"
              required
              value={password}
              onValue={setPassword}
            />
          )}
          {editing.kind === "password" && (
            <>
              <Field
                label="New password"
                type="password"
                autoComplete="new-password"
                required
                minLength={10}
                value={next}
                onValue={setNext}
              />
              <Field
                label="Repeat new password"
                type="password"
                autoComplete="new-password"
                required
                value={repeat}
                onValue={setRepeat}
              />
            </>
          )}
          {editing.kind === "authenticator" && (
            <>
              <p>
                Add this setup key to your authenticator app, then enter its
                current code.
              </p>
              <code>{editing.secret}</code>
            </>
          )}
          {(editing.kind === "authenticator" || editing.kind === "email") && (
            <Field
              label={
                editing.kind === "email"
                  ? "Code from your email"
                  : "Authenticator code"
              }
              inputMode="numeric"
              autoComplete="one-time-code"
              required
              value={code}
              onValue={setCode}
            />
          )}
          <ErrorNote message={action.error} />
          <button className="primary" disabled={action.busy}>
            {action.busy ? "Saving…" : "Continue"}
          </button>
          <button
            type="button"
            disabled={action.busy}
            onClick={() => choose({ kind: "none" })}
          >
            Cancel
          </button>
        </form>
      )}
    </Page>
  );
}
