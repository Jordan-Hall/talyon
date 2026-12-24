// Sign in, the second sign-in step, create an account, what comes next, and
// reset a password. The same accounts as the brand's apps: one login works in both.

import { useCallback, useEffect, useId, useRef, useState, type FormEvent, type InputHTMLAttributes, type ReactNode } from "react";

import "./auth.css";
import { isHouse } from "../brand/house";
import { SitePage } from "../site/SitePage";
import mark from "../site/img/mark-dark.webp";
import { siteOf, type Challenge, type MfaMethod, type SignInResult } from "../api/types";
import { useApp } from "../app/context";
import { takeReturn } from "../app/return-to";
import { Link, navigate } from "../app/router";
import { ErrorNote, Notice, useSubmit } from "../ui/ui";
import { SocialSignIn } from "./social";

const MIN_PASSWORD = 10;
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** The sign-in pages: the form, with the setting-up notes beside it on a wide screen. */
function AuthPage({ title, intro, aside, children }: { title: string; intro?: ReactNode; aside?: ReactNode; children: ReactNode }) {
  const { brand } = useApp();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    document.title = `${title} · ${siteOf(brand).name}`;
    // Each step starts at its first box, as it would on a fresh page.
    box.current?.querySelector<HTMLInputElement>("input:not([type=radio])")?.focus();
  }, [title, brand]);
  return (
    <SitePage>
      <section className={aside ? "st-wrap st-auth has-aside" : "st-wrap st-auth"} aria-labelledby="page-title">
        <div className="st-auth-main" ref={box}>
          <h1 id="page-title" className="st-h2">{title}</h1>
          {intro && <p className="st-p">{intro}</p>}
          {children}
        </div>
        {aside && (
          <aside className="st-aside st-dark">
            {isHouse(brand) && <img src={mark} alt="" width={1000} height={981} decoding="async" />}
            {aside}
          </aside>
        )}
      </section>
    </SitePage>
  );
}

type BoxProps = Omit<InputHTMLAttributes<HTMLInputElement>, "id" | "onChange" | "value"> & {
  label: string;
  value: string;
  onValue: (v: string) => void;
  hint?: string;
  problem?: string | null;
};

/** A labelled box whose own problem shows beneath it once it is left or sent. */
function Box({ label, value, onValue, hint, problem, type, ...rest }: BoxProps) {
  const id = useId();
  const [shown, setShown] = useState(false);
  const [caps, setCaps] = useState(false);
  const secret = type === "password";
  const note = problem ?? (secret && caps ? "Caps Lock is on." : hint);
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <div className="auth-box">
        <input
          id={id}
          type={secret && shown ? "text" : type}
          value={value}
          onChange={(e) => onValue(e.target.value)}
          onKeyUp={(e) => setCaps(secret && e.getModifierState("CapsLock"))}
          aria-invalid={problem ? true : undefined}
          aria-describedby={`${id}-note`}
          {...(type === "email" || secret ? { autoCapitalize: "none", spellCheck: false } : {})}
          {...rest}
        />
        {secret && (
          <button type="button" className="auth-show" aria-label={shown ? "Hide password" : "Show password"} onClick={() => setShown(!shown)}>
            {shown ? "Hide" : "Show"}
          </button>
        )}
      </div>
      <p className={problem ? "auth-problem" : "hint"} id={`${id}-note`} aria-live="polite">
        {note}
      </p>
    </div>
  );
}

/** Which boxes have been left, so a problem never shows while someone is still typing it. */
function useLeft() {
  const [left, setLeft] = useState<Record<string, boolean>>({});
  return {
    seen: (box: string, problem: string | null) => (left[box] ? problem : null),
    leave: (box: string, value: string) => () => {
      if (value) setLeft((l) => ({ ...l, [box]: true }));
    },
    all: (...boxes: string[]) => setLeft(Object.fromEntries(boxes.map((b) => [b, true]))),
  };
}

const emailProblem = (v: string) => (EMAIL.test(v.trim()) ? null : "Enter a full email address, like name@example.com.");
const passwordProblem = (v: string) => {
  const more = MIN_PASSWORD - v.length;
  return more <= 0 ? null : `${more} more ${more === 1 ? "character" : "characters"} needed.`;
};
const newPasswordHint = (v: string) => (v ? (passwordProblem(v) ?? "Long enough.") : `At least ${MIN_PASSWORD} characters. Three unrelated words work well.`);

/** The four steps. `now` is the one in hand; a visitor signing in has none. */
function Steps({ now }: { now?: number }) {
  const { brand } = useApp();
  const steps = [
    brand.registration === "open"
      ? ["Make an account", "Your name, email and a password."]
      : ["Get your login", `${siteOf(brand).name} gives these out.`],
    ["Connect MT5, or don’t yet", "Use the broker you have, or stay on pretend money."],
    ["Write your rules", "Two or three is plenty. You can skip this too."],
    ["Switch trading on", "Nothing trades until you do."],
  ];
  return (
    <ol className="st-setup" aria-label="Getting set up">
      {steps.map(([name, text], i) => (
        <li
          key={name}
          className={i === (now ?? 0) ? "is-now" : now !== undefined && i < now ? "is-done" : undefined}
          aria-current={i === now ? "step" : undefined}
        >
          <span className="st-num">{i + 1}</span>
          <div>
            <strong>{name}</strong>
            {text}
          </div>
        </li>
      ))}
    </ol>
  );
}

/** Straight after an account is made: what is left to do, in order. */
export function WelcomePage() {
  const { user } = useApp();
  return (
    <AuthPage
      title="Your account is ready"
      intro={`You are signed in as ${user?.email ?? ""}. Password reset codes go there, so check it is spelled right.`}
      aside={<Steps now={1} />}
    >
      <div className="auth-next">
        <Link to="/trade" className="st-btn">
          Connect your MT5 account
        </Link>
        <Link to="/app" className="st-btn2">
          Get the app
        </Link>
        <Link to="/paper">Practise with pretend money first</Link>
      </div>
    </AuthPage>
  );
}

export function SignInPage() {
  const { hub, brand } = useApp();
  const name = siteOf(brand).name;
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [challenge, setChallenge] = useState<Challenge | null>(null);
  const left = useLeft();
  const next = useCallback((result: SignInResult) => {
    if (result.kind === "second-step") setChallenge(result.challenge);
    else navigate(takeReturn(), true);
  }, []);
  const { busy, error, submit } = useSubmit(async () => next(await hub.signIn(email, password)));
  const send = (e: FormEvent) => {
    e.preventDefault();
    left.all("email", "password");
    if (!emailProblem(email) && password) submit();
  };

  if (challenge) return <SecondStep challenge={challenge} email={email.trim()} onRestart={() => setChallenge(null)} />;

  return (
    <AuthPage title="Welcome back" intro={`The same login works on the ${name} website and in its apps.`} aside={<Steps />}>
      <form className="st-form" onSubmit={send} noValidate>
        <Box
          label="Email"
          type="email"
          autoComplete="username"
          value={email}
          onValue={setEmail}
          onBlur={left.leave("email", email)}
          problem={left.seen("email", emailProblem(email))}
        />
        <Box
          label="Password"
          type="password"
          autoComplete="current-password"
          value={password}
          onValue={setPassword}
          problem={left.seen("password", password ? null : "Enter your password.")}
        />
        <p className="auth-forgot">
          <Link to="/reset-password">Forgot your password?</Link>
        </p>
        <ErrorNote message={error} />
        <button className="st-btn" type="submit" disabled={busy}>
          {busy ? "Signing in…" : "Sign in"}
        </button>
      </form>
      <SocialSignIn onResult={next} />
      <p className="st-p auth-other">
        {brand.registration === "open" ? (
          <>
            New to {name}? <Link to="/create-account">Create an account</Link>
          </>
        ) : (
          `Need a login? Ask ${name} for one.`
        )}
      </p>
    </AuthPage>
  );
}

const METHOD_LABEL: Record<MfaMethod, string> = {
  totp: "Authenticator app",
  email: "Code by email",
  recovery: "Recovery code",
};

function SecondStep({ challenge, email, onRestart }: { challenge: Challenge; email: string; onRestart: () => void }) {
  const { hub } = useApp();
  const [method, setMethod] = useState<MfaMethod>(challenge.methods[0] ?? "totp");
  const [code, setCode] = useState("");
  const [sent, setSent] = useState(false);
  const { busy, error, submit } = useSubmit(async () => {
    await hub.answerSecondStep(challenge.mfa_token, method, code);
    navigate(takeReturn(), true);
  });
  const sender = useSubmit(async () => {
    await hub.emailSignInCode(challenge.mfa_token);
    setSent(true);
  });
  const hint: Record<MfaMethod, string> = {
    totp: "The 6-digit code your authenticator app shows now.",
    email: `The 6-digit code we email to ${email || "you"}.`,
    recovery: "One of the codes you saved when you turned on two-step sign-in. Each works once.",
  };

  return (
    <AuthPage title="Confirm it is you" intro={email ? `One more step to sign in as ${email}.` : "One more step to sign in."}>
      {challenge.methods.length > 1 && (
        <fieldset className="choices">
          <legend>How do you want to confirm?</legend>
          {challenge.methods.map((m) => (
            <label key={m} className="choice">
              <input
                type="radio"
                name="method"
                value={m}
                checked={method === m}
                onChange={() => {
                  setMethod(m);
                  setCode("");
                }}
              />
              {METHOD_LABEL[m]}
            </label>
          ))}
        </fieldset>
      )}
      {method === "email" && (
        <div className="stack">
          <button type="button" className="st-btn2" onClick={() => sender.submit()} disabled={sender.busy}>
            {sender.busy ? "Sending…" : sent ? "Send another code" : "Email me a code"}
          </button>
          {sent && <Notice>We sent a code to {email || "the email on your account"}.</Notice>}
          <ErrorNote message={sender.error} />
        </div>
      )}
      <form className="st-form" onSubmit={submit} noValidate>
        <Box
          label={method === "recovery" ? "Recovery code" : "Code"}
          hint={hint[method]}
          inputMode={method === "recovery" ? "text" : "numeric"}
          autoComplete="one-time-code"
          value={code}
          onValue={setCode}
        />
        <ErrorNote message={error} />
        <button className="st-btn" type="submit" disabled={busy || !code.trim()}>
          {busy ? "Checking…" : "Continue"}
        </button>
      </form>
      <p className="st-p auth-other">
        <button type="button" className="link" onClick={onRestart}>
          Back to sign in
        </button>
      </p>
    </AuthPage>
  );
}

export function CreateAccountPage() {
  const { hub, brand } = useApp();
  const name = siteOf(brand).name;
  const [fullName, setFullName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const left = useLeft();
  const { busy, error, submit } = useSubmit(async () => {
    await hub.createAccount(fullName, email, password);
    takeReturn();
    navigate("/welcome", true);
  });

  if (brand.registration !== "open") {
    return (
      <AuthPage title="Create an account">
        <p>{name} gives out logins itself. Ask them for one, then sign in here or in the app.</p>
        <Link to="/sign-in" className="st-btn">
          Go to sign in
        </Link>
      </AuthPage>
    );
  }

  const send = (e: FormEvent) => {
    e.preventDefault();
    left.all("name", "email", "password");
    if (fullName.trim() && !emailProblem(email) && !passwordProblem(password)) submit();
  };
  return (
    <AuthPage title="Create your account" intro="Nothing trades until you say so." aside={<Steps now={0} />}>
      <form className="st-form" noValidate onSubmit={send}>
        <Box label="Your name" autoComplete="name" value={fullName} onValue={setFullName} problem={left.seen("name", fullName.trim() ? null : "Enter your name.")} />
        <Box
          label="Email"
          type="email"
          autoComplete="username"
          value={email}
          onValue={setEmail}
          onBlur={left.leave("email", email)}
          problem={left.seen("email", emailProblem(email))}
        />
        <Box
          label="Password"
          type="password"
          autoComplete="new-password"
          value={password}
          onValue={setPassword}
          onBlur={left.leave("password", password)}
          hint={newPasswordHint(password)}
          problem={left.seen("password", passwordProblem(password))}
        />
        <ErrorNote message={error} />
        {error && /already has an account/i.test(error) && (
          <p>
            <Link to="/sign-in">Sign in with that email</Link> or <Link to="/reset-password">reset its password</Link>.
          </p>
        )}
        <p className="auth-terms">
          By creating an account you agree to our <Link to="/terms">terms</Link>, including anonymous statistics. You can turn those off in Account.
        </p>
        <button className="st-btn" type="submit" disabled={busy}>
          {busy ? "Creating your account…" : "Create account"}
        </button>
      </form>
      <p className="st-p auth-other">
        Already have an account? <Link to="/sign-in">Sign in</Link>
      </p>
      <details className="auth-keep">
        <summary>What we keep about your broker account</summary>
        <p>Its number and server, so {name} can match it to its broker records. Your MT5 password is never sent to us in a form we can read, and we don’t keep it.</p>
      </details>
    </AuthPage>
  );
}

export function ResetPasswordPage() {
  const { hub } = useApp();
  const [step, setStep] = useState<"email" | "code" | "done">("email");
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const left = useLeft();
  const ask = useSubmit(async () => {
    await hub.forgotPassword(email);
    setStep("code");
  });
  const reset = useSubmit(async () => {
    await hub.resetPassword(email, code, password);
    setStep("done");
  });

  if (step === "done") {
    return (
      <AuthPage title="Password changed" intro="Every device was signed out. Sign in with your new password.">
        <Link to="/sign-in" className="st-btn">
          Sign in
        </Link>
      </AuthPage>
    );
  }

  if (step === "code") {
    return (
      <AuthPage title="Choose a new password" intro={`If ${email.trim()} has an account, we have emailed it an 8-digit code. It works for 20 minutes.`}>
        <form
        className="st-form"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            left.all("code", "password");
            if (code.trim() && !passwordProblem(password)) reset.submit();
          }}
        >
          <Box
            label="Code from the email"
            inputMode="numeric"
            autoComplete="one-time-code"
            value={code}
            onValue={setCode}
            problem={left.seen("code", code.trim() ? null : "Enter the code from the email.")}
          />
          <Box
            label="New password"
            type="password"
            autoComplete="new-password"
            value={password}
            onValue={setPassword}
            onBlur={left.leave("password", password)}
            hint={newPasswordHint(password)}
            problem={left.seen("password", passwordProblem(password))}
          />
          <ErrorNote message={reset.error} />
          <button className="st-btn" type="submit" disabled={reset.busy}>
            {reset.busy ? "Saving…" : "Save new password"}
          </button>
        </form>
        <p className="st-p auth-other">
          <button type="button" className="link" onClick={() => setStep("email")}>
            Use a different email or send a new code
          </button>
        </p>
      </AuthPage>
    );
  }

  return (
    <AuthPage title="Reset your password" intro="We will email you a code to choose a new one.">
      <form
        className="st-form"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          left.all("email");
          if (!emailProblem(email)) ask.submit();
        }}
      >
        <Box label="Email" type="email" autoComplete="username" value={email} onValue={setEmail} problem={left.seen("email", emailProblem(email))} />
        <ErrorNote message={ask.error} />
        <button className="st-btn" type="submit" disabled={ask.busy}>
          {ask.busy ? "Sending…" : "Email me a code"}
        </button>
      </form>
      <p className="st-p auth-other">
        <Link to="/sign-in">Back to sign in</Link>
      </p>
    </AuthPage>
  );
}
