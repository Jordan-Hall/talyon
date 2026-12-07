// White-label plans and the application for one (/partners). Every plan and
// price comes from the hub; nothing is created until the owner approves.

import { useState } from "react";
import "./partners.css";
import { array, num, object, str, withDefault } from "../api/decode";
import { request } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { ErrorNote, Field, Loading, Notice, Page, useLoad, useSubmit } from "../ui/ui";
import { money, partnerTermsDecoder, price, type PartnerPlan } from "../partners/plans";

export const offerDecoder = object({
  plans: array(partnerTermsDecoder),
  tax_note: str,
  annual_months: num,
  referral_percent: num,
  referral_months: num,
  referral_override_percent: withDefault(num, 0),
});

export type Billing = "monthly" | "annual";

export function PartnersPage() {
  const { brand } = useApp();
  const name = siteOf(brand).name;
  const [offer] = useLoad(() => request("/v1/partners/plans", offerDecoder), []);
  const [billing, setBilling] = useState<Billing>("monthly");
  const [chosen, setChosen] = useState<string | null>(null);

  if (!siteOf(brand).partners)
    return (
      <Page title="White label">
        <p>{name} does not offer white-label brands here.</p>
        <Link to="/">Go to Home</Link>
      </Page>
    );
  if (offer.state === "failed")
    return (
      <Page title="White label">
        <ErrorNote message={offer.message} />
      </Page>
    );
  if (offer.state !== "ready")
    return (
      <Page title="White label">
        <Loading what="the plans" />
      </Page>
    );
  const o = offer.value;
  const plan = o.plans.find((p) => p.id === chosen) ?? null;
  const choose = (id: string) => {
    setChosen(id);
    document.getElementById("apply")?.scrollIntoView?.({ block: "start" });
  };
  return (
    <Page
      title="Run it under your own brand"
      intro={`Give your community the ${name} platform with your name, logo and colour. We host it and keep it up to date; your members and staff are yours.`}
    >
      {o.annual_months > 0 && (
        <fieldset className="pt-billing">
          <legend>How you pay</legend>
          {(["monthly", "annual"] as const).map((b) => (
            <label key={b}>
              <input type="radio" name="billing" checked={billing === b} onChange={() => setBilling(b)} />
              {b === "monthly" ? "Monthly" : "Yearly"}
              {b === "annual" && o.annual_months < 12 && ` (pay for ${o.annual_months} months of 12)`}
            </label>
          ))}
        </fieldset>
      )}
      <div className="pt-plans">
        {o.plans.map((p) => (
          <section key={p.id} className={p.id === chosen ? "pt-plan is-chosen" : "pt-plan"} aria-labelledby={`plan-${p.id}`}>
            <h2 id={`plan-${p.id}`}>{p.name}</h2>
            <p className="muted">{p.summary}</p>
            <p className="pt-price">{price(p, billing, o.annual_months)}</p>
            <p className="pt-terms">
              {p.setup > 0 ? `${money(p.setup)} once to set up. ` : "No set-up fee. "}
              {p.members.toLocaleString("en-GB")} members included, then {money(p.extra_member)} each a month.
            </p>
            <ul>
              {p.includes.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
            <button type="button" className="button primary" aria-pressed={p.id === chosen} onClick={() => choose(p.id)}>
              {p.id === chosen ? `${p.name} chosen` : `Choose ${p.name}`}
            </button>
          </section>
        ))}
      </div>
      {o.tax_note && <p className="muted">{o.tax_note}</p>}

      <section className="pt-steps" aria-labelledby="how-title">
        <h2 id="how-title">How it works</h2>
        <ol>
          <li>Apply below and confirm your email with the code we send.</li>
          <li>We review every application ourselves. No payment is taken and nothing goes live until it is approved.</li>
          <li>Once approved, your brand and owner login are made and you get an email. Your web address, and any apps in your plan, follow when they are ready.</li>
        </ol>
        {o.referral_percent > 0 && (
          <>
            <h2>Earn commission instead</h2>
            <p>
              You do not need your own brand to work with us. Partners introduce brands and earn commission on what
              those brands pay. <Link to="/affiliates">Become a partner</Link>
            </p>
          </>
        )}
      </section>

      <section id="apply" className="pt-apply" aria-labelledby="apply-title">
        <h2 id="apply-title">Apply</h2>
        {plan ? (
          <Apply plan={plan} billing={billing} months={o.annual_months} />
        ) : (
          <p>Choose a plan above to start.</p>
        )}
      </section>
    </Page>
  );
}

function Apply({ plan, billing, months }: { plan: PartnerPlan; billing: Billing; months: number }) {
  const [brand, setBrand] = useState("");
  const [contact, setContact] = useState("");
  const [email, setEmail] = useState("");
  const [website, setWebsite] = useState("");
  const [introducedBy, setIntroducedBy] = useState(() => new URLSearchParams(location.search).get("partner") ?? "");
  const [message, setMessage] = useState("");
  const [fax, setFax] = useState("");
  const [token, setToken] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [done, setDone] = useState(false);
  const send = useSubmit(async () => {
    const reply = await request("/v1/partners/apply", object({ token: str }), {
      method: "POST",
      body: { brand, contact, email, website, message, introduced_by: introducedBy, plan: plan.id, billing, company_fax: fax },
    });
    setCode("");
    setToken(reply.token);
  });
  const confirm = useSubmit(async () => {
    await request("/v1/partners/confirm", object({}), { method: "POST", body: { token, code } });
    setDone(true);
  });
  if (done)
    return <Notice>Your application is in. We will email {email} once it has been reviewed.</Notice>;
  if (token)
    return (
      <form onSubmit={confirm.submit}>
        <p>We sent an 8-digit code to {email}. It works for an hour.</p>
        <Field label="Code" value={code} onValue={setCode} inputMode="numeric" autoComplete="one-time-code" required />
        <ErrorNote message={confirm.error} />
        <button className="button primary" disabled={confirm.busy}>Send application</button>
        <button type="button" className="button" onClick={() => setToken(null)}>Change my details</button>
      </form>
    );
  return (
    <form onSubmit={send.submit}>
      <p>
        {plan.name}, {price(plan, billing, months)}
        {plan.setup > 0 && `, and ${money(plan.setup)} to set up`}.
      </p>
      <Field label="Brand name" value={brand} onValue={setBrand} maxLength={80} required />
      <Field label="Your name" value={contact} onValue={setContact} maxLength={80} autoComplete="name" required />
      <Field label="Email" type="email" value={email} onValue={setEmail} autoComplete="email" hint="Becomes the owner's login if you are approved." required />
      <Field label="Website or social page (optional)" value={website} onValue={setWebsite} maxLength={200} />
      <Field label="Partner code (optional)" inputMode="numeric" value={introducedBy} onValue={setIntroducedBy} maxLength={120} />
      <Field label="Anything we should know (optional)" value={message} onValue={setMessage} maxLength={1000} />
      <input className="pt-fax" name="company_fax" aria-hidden="true" tabIndex={-1} autoComplete="off" value={fax} onChange={(e) => setFax(e.target.value)} />
      <ErrorNote message={send.error} />
      <button className="button primary" disabled={send.busy}>Email me a code</button>
    </form>
  );
}
