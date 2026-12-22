// Partners: introduce white-label brands and earn commission on what they pay.
// Nothing is earned for joining or for bringing in other partners.

import { useState, type ReactNode } from "react";
import { array, bool, nullable, num, object, str, type Infer } from "../api/decode";
import { request } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { money } from "../partners/plans";
import { SitePage } from "../site/SitePage";
import { ErrorNote, Field, Loading, Notice, Page, useLoad, useSubmit } from "../ui/ui";
import { offerDecoder } from "./partners";

const statementDecoder = object({
  name: str,
  code: str,
  status: str,
  owed: num,
  entries: array(object({ amount: num, at_ms: num, paid_ms: nullable(num), brand: str, refund: bool, own_sale: bool })),
});
type Statement = Infer<typeof statementDecoder>;

export function AffiliatesPage() {
  const { brand } = useApp();
  const site = siteOf(brand);
  const [offer] = useLoad(() => request("/v1/partners/plans", offerDecoder), []);
  const [tab, setTab] = useState<"join" | "statement">("join");
  const [statement, setStatement] = useState<Statement | null>(null);
  if (!site.partners || offer.state !== "ready" || offer.value.referral_percent === 0)
    return (
      <Plain title="Partners">
        {!site.partners || offer.state === "ready" ? (
          <>
            <p>{site.name} does not have a partner programme here.</p>
            <Link to="/">Go to Home</Link>
          </>
        ) : offer.state === "failed" ? (
          <ErrorNote message={offer.message} />
        ) : (
          <Loading what="the partner programme" />
        )}
      </Plain>
    );
  const o = offer.value;
  if (statement) return <StatementView s={statement} />;
  const joining = tab === "join";
  // A real plan's own price, so the example is always one we charge.
  const example = o.plans[Math.floor(o.plans.length / 2)];
  return (
    <SitePage>
      <section className="st-wall">
        <div className="st-wrap st-top st-end st-split st-middle">
          <div className="st-stack">
            <h1 className="st-h1 st-h1-side">You know someone who should run this.</h1>
            <p className="st-lead st-w50">
              Introduce a trader or community that wants {site.name} under its own name. When they pay us for hosting, you get
              a share.
              {example &&
                ` On the ${money(example.monthly)} plan that’s ${money((example.monthly * o.referral_percent) / 100)} a month.`}
            </p>
          </div>
          <p className="st-note st-hand st-promise">
            <strong>{o.referral_percent}% of every payment</strong>
            <span>for {o.referral_months} months from their first one</span>
          </p>
        </div>
      </section>

      <section className="st-wrap st-pad st-stack-wide">
        <ol className="st-thirds st-plainlist st-ruled">
          <li>
            <span className="st-num">1</span>
            <h2 className="st-h3">Join for free</h2>
            <p className="st-p">We review every partner, then email you a code.</p>
          </li>
          <li>
            <span className="st-num">2</span>
            <h2 className="st-h3">They use your code</h2>
            <p className="st-p">Send your link, or have them type the code when they contact us.</p>
          </li>
          <li>
            <span className="st-num">3</span>
            <h2 className="st-h3">They pay, you earn</h2>
            <p className="st-p">
              Your share is worked out before tax. If we refund a payment, the commission on it goes back too.
            </p>
          </li>
        </ol>
        <p className="st-lead st-w64">
          <strong>Commission only comes from white-label sales.</strong> Nobody is paid for joining, or for signing up other
          partners.
          {o.referral_override_percent > 0 &&
            ` If a partner you introduced makes a sale, up to ${o.referral_override_percent} of their ${o.referral_percent} percentage points go to you, and it stops there.`}
        </p>
      </section>

      <section className="st-raised">
        <div className="st-wrap st-pad st-split">
          <div className="st-stack">
            <h2 className="st-h2">{joining ? "Join" : "See your sales"}</h2>
            <p className="st-p st-w44">
              {joining
                ? "It takes a minute. Your code starts working once we have approved you."
                : "Your code, your link, each sale, and what you are owed."}
            </p>
            <button type="button" className="st-btn2" onClick={() => setTab(joining ? "statement" : "join")}>
              {joining ? "Already a partner? See your sales" : "New here? Join instead"}
            </button>
            <p className="st-p">
              Want your own brand instead? <Link to="/partners">See what hosting costs</Link>.
            </p>
          </div>
          <SignIn key={tab} joining={joining} override={o.referral_override_percent > 0} done={setStatement} />
        </div>
      </section>
    </SitePage>
  );
}

function Plain({ title, children }: { title: string; children: ReactNode }) {
  return (
    <SitePage>
      <div className="st-wrap st-pad">
        <Page title={title}>{children}</Page>
      </div>
    </SitePage>
  );
}

function SignIn({ joining, override, done }: { joining: boolean; override: boolean; done: (s: Statement) => void }) {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [website, setWebsite] = useState("");
  const [introducedBy, setIntroducedBy] = useState("");
  const [fax, setFax] = useState("");
  const [token, setToken] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const send = useSubmit(async () => {
    const reply = await request(joining ? "/v1/affiliates/join" : "/v1/affiliates/code", object({ token: str }), {
      method: "POST",
      body: joining ? { name, email, website, introduced_by: introducedBy, company_fax: fax } : { email },
    });
    setCode("");
    setToken(reply.token);
  });
  const confirm = useSubmit(async () => {
    done(await request("/v1/affiliates/confirm", statementDecoder, { method: "POST", body: { token, code } }));
  });
  if (token)
    return (
      <form className="st-form" onSubmit={confirm.submit}>
        <p>Check {email} for an 8-digit code. It works for an hour.</p>
        <Field label="Code" value={code} onValue={setCode} inputMode="numeric" autoComplete="one-time-code" required />
        <ErrorNote message={confirm.error} />
        <button className="st-btn" disabled={confirm.busy}>Continue</button>
        <button type="button" className="st-btn2" onClick={() => setToken(null)}>Change my details</button>
      </form>
    );
  return (
    <form className="st-form" onSubmit={send.submit}>
      {joining && <Field label="Your name" value={name} onValue={setName} maxLength={80} autoComplete="name" required />}
      <Field label="Email" type="email" value={email} onValue={setEmail} autoComplete="email" required />
      {joining && (
        <>
          <Field label="Website or social page (optional)" value={website} onValue={setWebsite} maxLength={200} />
          {override && <Field label="Code of the partner who told you (optional)" value={introducedBy} onValue={setIntroducedBy} maxLength={12} inputMode="numeric" />}
          <input className="st-trap" name="company_fax" aria-hidden="true" tabIndex={-1} autoComplete="off" value={fax} onChange={(e) => setFax(e.target.value)} />
        </>
      )}
      <ErrorNote message={send.error} />
      <button className="st-btn" disabled={send.busy}>Email me a code</button>
      <p className="st-s st-soft">The code has 8 digits and lasts an hour. There’s no password to remember.</p>
    </form>
  );
}

function StatementView({ s }: { s: Statement }) {
  const link = `${location.origin}/partners?partner=${s.code}`;
  return (
    <Plain title={`Hello, ${s.name}`}>
      {s.status === "waiting" ? (
        <Notice>Your request is in. We will email you once it has been reviewed.</Notice>
      ) : (
        <>
          <p>
            Your code is <strong>{s.code}</strong>. Or send this link: <a href={link}>{link}</a>
          </p>
          <p className="st-sum">{money(s.owed)} to be paid to you</p>
          {s.entries.length === 0 ? (
            <p>No sales yet. A sale shows here when a brand you introduced pays.</p>
          ) : (
            <div className="st-table">
              <table>
                <thead>
                  <tr>
                    <th scope="col">Date</th>
                    <th scope="col">Sale</th>
                    <th scope="col">Commission</th>
                    <th scope="col">Paid to you</th>
                  </tr>
                </thead>
                <tbody>
                  {s.entries.map((e, i) => (
                    <tr key={i}>
                      <td>{new Date(e.at_ms).toLocaleDateString("en-GB")}</td>
                      <td>
                        {e.own_sale ? e.brand : "A sale by a partner you introduced"}
                        {e.refund && " (refunded)"}
                      </td>
                      <td>{money(e.amount)}</td>
                      <td>{e.paid_ms ? new Date(e.paid_ms).toLocaleDateString("en-GB") : "Not yet"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </Plain>
  );
}
