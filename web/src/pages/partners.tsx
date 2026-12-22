// White label (/partners): try your name on it, see what hosting costs, and
// contact us. Every plan and price comes from the hub. The message goes to the
// owner's CRM once its email is confirmed; nothing is made or charged here.

import { useEffect, useRef, useState } from "react";
import { array, num, object, str, withDefault, type Infer } from "../api/decode";
import { request } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { brandId, money, partnerTermsDecoder, price, type PartnerPlan } from "../partners/plans";
import { MiniCandles } from "../site/candles";
import { CODE_URL, SitePage } from "../site/SitePage";
import { ErrorNote, Field, Loading, Notice, Page, useLoad, useSubmit } from "../ui/ui";

export const offerDecoder = object({
  plans: array(partnerTermsDecoder),
  tax_note: str,
  annual_months: num,
  referral_percent: num,
  referral_months: num,
  referral_override_percent: withDefault(num, 0),
});
type Offer = Infer<typeof offerDecoder>;

export type Billing = "monthly" | "annual";

const COLOURS = [
  ["Deep green", "#0C6B4F", "#FFFFFF"],
  ["Violet", "#6A3FC8", "#FFFFFF"],
  ["Sky", "#8CCBEF", "#10151B"],
  ["Navy", "#1B3A73", "#FFFFFF"],
  ["Pink", "#F2A7C8", "#10151B"],
  ["Gold", "#D9A441", "#0B0F14"],
] as const;

export function PartnersPage() {
  const { brand } = useApp();
  const site = siteOf(brand);
  const [offer] = useLoad(() => request("/v1/partners/plans", offerDecoder), []);
  if (!site.partners || offer.state !== "ready")
    return (
      <SitePage>
        <div className="st-wrap st-pad">
          <Page title="White label">
            {!site.partners ? (
              <>
                <p>{site.name} does not offer white-label brands here.</p>
                <Link to="/">Go to Home</Link>
              </>
            ) : offer.state === "failed" ? (
              <ErrorNote message={offer.message} />
            ) : (
              <Loading what="the plans" />
            )}
          </Page>
        </div>
      </SitePage>
    );
  return <Offered offer={offer.value} />;
}

function Offered({ offer }: { offer: Offer }) {
  const { brand } = useApp();
  const name = siteOf(brand).name;
  const [billing, setBilling] = useState<Billing>("monthly");
  const [chosen, setChosen] = useState(offer.plans[0]?.id ?? "");
  // What the visitor typed. The example name below never reaches the form.
  const [theirs, setTheirs] = useState("");
  const form = useRef<HTMLElement>(null);
  const contact = (id: string) => {
    setChosen(id);
    form.current?.scrollIntoView?.({ block: "start" });
    form.current?.querySelector<HTMLElement>("input, select")?.focus({ preventScroll: true });
  };
  const yearly = offer.annual_months > 0;
  return (
    <SitePage>
      <section className="st-raised">
        <div className="st-wrap st-top st-stack-wide st-end">
          <div className="st-intro">
            <h1 className="st-h1">Put your name over ours.</h1>
            <p className="st-lead">
              Give your trading community its own platform: your name, your logo and your colour. We host it and keep it up to
              date.
            </p>
          </div>
          <Preview typed={theirs} onType={setTheirs} />
        </div>
      </section>

      <section className="st-wrap st-pad st-split">
        <h2 className="st-h2">You run the community. We run the software.</h2>
        <div className="st-pair">
          <div>
            <h3 className="st-h3">You</h3>
            <ul className="st-dots">
              <li>Choose who gets in and what they can see</li>
              <li>Bring your own signal channels, if you have any</li>
              <li>Add your own courses, events and live calls</li>
              <li>See your members and their access in one place</li>
            </ul>
          </div>
          <div>
            <h3 className="st-h3">Us</h3>
            <ul className="st-dots">
              <li>Host it and watch it</li>
              <li>Ship updates to every brand</li>
              <li>Keep each brand’s data apart</li>
              <li>Build your branded app</li>
            </ul>
          </div>
        </div>
      </section>

      <section className="st-night">
        <div className="st-wrap st-pad st-stack-wide">
          <div className="st-intro">
            <div className="st-stack">
              <h2 className="st-h2">The software is free. Hosting isn’t.</h2>
              <p className="st-lead st-soft st-w50">
                Run it on your own server and pay us nothing. Or we run it for you, and you pay for that.
              </p>
            </div>
            {yearly && (
              <div className="st-tabs st-cta" role="group" aria-label="How you pay">
                {(["monthly", "annual"] as const).map((b) => (
                  <button key={b} type="button" aria-pressed={billing === b} onClick={() => setBilling(b)}>
                    {b === "monthly" ? "Monthly" : "Yearly"}
                  </button>
                ))}
              </div>
            )}
          </div>
          <div className="st-plans">
            <div className="st-plan">
              <div>
                <h3 className="st-h3">Run it yourself</h3>
                <p className="st-s st-soft">You have a server and like looking after it.</p>
              </div>
              <div>
                <p className="st-price">£0</p>
                <p className="st-s st-soft">No set-up fee</p>
              </div>
              <p className="st-s st-soft">As many members as your server can take. Updates and backups are your job.</p>
              <a className="st-btn is-line" href={CODE_URL}>
                Get the code
              </a>
            </div>
            {offer.plans.map((p) => (
              <div className="st-plan" key={p.id}>
                <div>
                  <h3 className="st-h3">{p.name}</h3>
                  <p className="st-s st-soft">{p.summary}</p>
                </div>
                <div>
                  <p className="st-price">{price(p, billing, offer.annual_months)}</p>
                  <p className="st-s st-soft">
                    {p.setup > 0 ? `${money(p.setup)} once to set up. ` : ""}
                    {p.members.toLocaleString("en-GB")} members, then {money(p.extra_member)} each a month
                  </p>
                </div>
                <p className="st-s st-soft">{p.includes.join(". ")}.</p>
                <button type="button" className="st-btn is-light" aria-label={`Contact us about ${p.name}`} onClick={() => contact(p.id)}>
                  Contact us
                </button>
              </div>
            ))}
          </div>
          <p className="st-s st-soft">
            {offer.tax_note}
            {yearly && offer.annual_months < 12 && ` Paying yearly costs the same as ${offer.annual_months} months.`}
          </p>
        </div>
      </section>

      <section className="st-wrap st-pad st-split" aria-labelledby="contact-title" ref={form}>
        <div className="st-stack">
          <h2 className="st-h2" id="contact-title">
            Tell us what you need.
          </h2>
          <p className="st-lead st-w44">
            There’s no checkout yet. Send us a message and a person will reply by email. You don’t pay anything, and nothing
            goes live, until we’ve agreed it with you.
          </p>
          {offer.referral_percent > 0 && (
            <p className="st-p">
              Don’t want your own brand? <Link to="/affiliates">Introduce one to {name} and earn commission</Link>.
            </p>
          )}
        </div>
        <Contact offer={offer} chosen={chosen} onChoose={setChosen} billing={billing} name={theirs} onName={setTheirs} />
      </section>
    </SitePage>
  );
}

/** The visitor's own name and colour on the product, as they type. */
function Preview({ typed, onType }: { typed: string; onType: (v: string) => void }) {
  const [at, setAt] = useState(0);
  const [colour, background, color] = COLOURS[at]!;
  const name = typed.trim() || "Northgate Traders";
  return (
    <div className="st-try">
      <div className="st-stack">
        <label className="st-big-label">
          Try your name on it
          <input value={typed} onChange={(e) => onType(e.target.value)} placeholder="Northgate Traders" maxLength={80} autoComplete="organization" />
        </label>
        <div role="group" aria-label="Your colour">
          <strong>Your colour: {colour}</strong>
          <div className="st-swatches">
            {COLOURS.map(([label, hex], i) => (
              <button key={label} type="button" aria-label={label} aria-pressed={i === at} style={{ background: hex }} onClick={() => setAt(i)} />
            ))}
          </div>
          <p className="st-s">
            You can bring your own shade. We turn down orange and red, because in here they mean a loss, and some of your
            members will be colour-blind.
          </p>
        </div>
      </div>
      <div className="st-browser" aria-hidden="true">
        <div className="st-address">https://{brandId(name) || "yourbrand"}.example</div>
        <div className="st-preview-top" style={{ background, color }}>
          <span style={{ background: color, color: background }}>{name.charAt(0).toUpperCase()}</span>
          <strong>{name}</strong>
        </div>
        <div className="st-night st-preview-body">
          <div className="st-row">
            <strong>XAUUSD</strong>
            <span className="st-soft">M15</span>
          </div>
          <MiniCandles />
          <span className="cta" style={{ background, color }}>
            Connect an account
          </span>
        </div>
      </div>
    </div>
  );
}

function summary(p: PartnerPlan, billing: Billing, months: number) {
  return `${p.name}, ${price(p, billing, months)}${p.setup > 0 ? `, and ${money(p.setup)} to set up` : ""}`;
}

function Contact({ offer, chosen, onChoose, billing, name, onName }: {
  offer: Offer;
  chosen: string;
  onChoose: (id: string) => void;
  billing: Billing;
  name: string;
  onName: (v: string) => void;
}) {
  const [contact, setContact] = useState("");
  const [email, setEmail] = useState("");
  const [website, setWebsite] = useState("");
  const [introducedBy, setIntroducedBy] = useState(() => new URLSearchParams(location.search).get("partner") ?? "");
  const [message, setMessage] = useState("");
  const [fax, setFax] = useState("");
  const [token, setToken] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [done, setDone] = useState(false);
  const codeForm = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (token) codeForm.current?.querySelector("input")?.focus();
  }, [token]);
  const send = useSubmit(async () => {
    const reply = await request("/v1/partners/apply", object({ token: str }), {
      method: "POST",
      body: { brand: name, contact, email, website, message, introduced_by: introducedBy, plan: chosen, billing, company_fax: fax },
    });
    setCode("");
    setToken(reply.token);
  });
  const confirm = useSubmit(async () => {
    await request("/v1/partners/confirm", object({}), { method: "POST", body: { token, code } });
    setDone(true);
  });
  if (done) return <Notice>We have your message. A person will reply to {email}.</Notice>;
  if (token)
    return (
      <form className="st-form" ref={codeForm} onSubmit={confirm.submit}>
        <p className="st-p">
          One last step, so we know the address is yours. We sent an 8-digit code to {email}. It works for an hour.
        </p>
        <Field label="Code" value={code} onValue={setCode} inputMode="numeric" autoComplete="one-time-code" required />
        <ErrorNote message={confirm.error} />
        <div className="st-row">
          <button className="st-btn" disabled={confirm.busy}>Send message</button>
          <button type="button" className="st-btn2" onClick={() => setToken(null)}>Change my details</button>
        </div>
      </form>
    );
  return (
    <form className="st-form" onSubmit={send.submit}>
      <Field label="Brand name" value={name} onValue={onName} maxLength={80} required />
      <div className="st-pair">
        <Field label="Your name" value={contact} onValue={setContact} maxLength={80} autoComplete="name" required />
        <Field label="Email" type="email" value={email} onValue={setEmail} autoComplete="email" hint="We reply here." required />
      </div>
      <div className="field">
        <label htmlFor="contact-plan">Which hosting?</label>
        <select id="contact-plan" value={chosen} onChange={(e) => onChoose(e.target.value)} aria-describedby="contact-plan-hint">
          {offer.plans.map((p) => (
            <option key={p.id} value={p.id}>
              {summary(p, billing, offer.annual_months)}
            </option>
          ))}
        </select>
        <p className="hint" id="contact-plan-hint">
          Not sure? Pick the closest. Nothing is fixed until we’ve talked.
        </p>
      </div>
      <div className="st-pair">
        <Field label="Website or social page (optional)" value={website} onValue={setWebsite} maxLength={200} />
        <Field label="Partner code (optional)" inputMode="numeric" value={introducedBy} onValue={setIntroducedBy} maxLength={120} />
      </div>
      <div className="field">
        <label htmlFor="contact-message">Anything we should know (optional)</label>
        <textarea id="contact-message" rows={4} maxLength={1000} value={message} onChange={(e) => setMessage(e.target.value)} />
      </div>
      <input className="st-trap" name="company_fax" aria-hidden="true" tabIndex={-1} autoComplete="off" value={fax} onChange={(e) => setFax(e.target.value)} />
      <ErrorNote message={send.error} />
      <button className="st-btn" disabled={send.busy}>Email me a code</button>
      <p className="st-s st-soft">We email you a code first, to check the address is yours. Then your message is sent.</p>
    </form>
  );
}
