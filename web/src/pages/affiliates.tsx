// Partners: introduce white-label brands and earn commission on what they pay.
// Nothing is earned for joining or for bringing in other partners.

import { useState } from "react";
import "./partners.css";
import { array, bool, nullable, num, object, str, type Infer } from "../api/decode";
import { request } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { money } from "../partners/plans";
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
  if (!site.partners || (offer.state === "ready" && offer.value.referral_percent === 0))
    return (
      <Page title="Partners">
        <p>{site.name} does not have a partner programme here.</p>
        <Link to="/">Go to Home</Link>
      </Page>
    );
  if (offer.state === "failed")
    return (
      <Page title="Partners">
        <ErrorNote message={offer.message} />
      </Page>
    );
  if (offer.state !== "ready")
    return (
      <Page title="Partners">
        <Loading what="the partner programme" />
      </Page>
    );
  const o = offer.value;
  if (statement) return <StatementView s={statement} />;
  return (
    <Page
      title="Introduce a brand, earn commission"
      intro={`Know a trader or community who should run ${site.name} under their own name? Become a partner and earn a share of what they pay us.`}
    >
      <section className="pt-steps" aria-labelledby="earn-title">
        <h2 id="earn-title">How it works</h2>
        <ol>
          <li>Join free. We review every partner, then email you a code.</li>
          <li>Your brand enters that code when it applies for white label.</li>
          <li>
            When we approve the brand and it pays, you earn {o.referral_percent}% of each payment, before tax, for{" "}
            {o.referral_months} months from its first one. A refund takes back the commission on that payment.
          </li>
        </ol>
        <p>
          Commission comes only from white-label sales. Nothing is paid for joining, and nothing for signing up other
          partners.
          {o.referral_override_percent > 0 &&
            ` If a partner you introduced makes a sale, up to ${o.referral_override_percent} of their ${o.referral_percent} percentage points go to you. It goes no further than that one step.`}
        </p>
        <p>
          Want your own brand instead? <Link to="/partners">See the white-label plans</Link>
        </p>
      </section>
      <section className="pt-apply" aria-labelledby="partner-title">
        <h2 id="partner-title">{tab === "join" ? "Join" : "See my sales"}</h2>
        <SignIn key={tab} joining={tab === "join"} override={o.referral_override_percent > 0} done={setStatement} />
        <p>
          <button type="button" className="button" onClick={() => setTab(tab === "join" ? "statement" : "join")}>
            {tab === "join" ? "Already a partner? See my sales" : "Not a partner yet? Join"}
          </button>
        </p>
      </section>
    </Page>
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
      <form onSubmit={confirm.submit}>
        <p>Check {email} for an 8-digit code. It works for an hour.</p>
        <Field label="Code" value={code} onValue={setCode} inputMode="numeric" autoComplete="one-time-code" required />
        <ErrorNote message={confirm.error} />
        <button className="button primary" disabled={confirm.busy}>Continue</button>
        <button type="button" className="button" onClick={() => setToken(null)}>Change my details</button>
      </form>
    );
  return (
    <form onSubmit={send.submit}>
      {joining && <Field label="Your name" value={name} onValue={setName} maxLength={80} autoComplete="name" required />}
      <Field label="Email" type="email" value={email} onValue={setEmail} autoComplete="email" required />
      {joining && (
        <>
          <Field label="Website or social page (optional)" value={website} onValue={setWebsite} maxLength={200} />
          {override && <Field label="Code of the partner who introduced you (optional)" value={introducedBy} onValue={setIntroducedBy} maxLength={12} inputMode="numeric" />}
          <input className="pt-fax" name="company_fax" aria-hidden="true" tabIndex={-1} autoComplete="off" value={fax} onChange={(e) => setFax(e.target.value)} />
        </>
      )}
      <ErrorNote message={send.error} />
      <button className="button primary" disabled={send.busy}>Email me a code</button>
    </form>
  );
}

function StatementView({ s }: { s: Statement }) {
  const link = `${location.origin}/partners?partner=${s.code}`;
  return (
    <Page title={`Hello, ${s.name}`}>
      {s.status === "waiting" ? (
        <Notice>Your request is in. We will email you once it has been reviewed.</Notice>
      ) : (
        <>
          <p>
            Your code is <strong>{s.code}</strong>. Or send this link: <a href={link}>{link}</a>
          </p>
          <p className="pt-price">{money(s.owed)} to be paid to you</p>
          {s.entries.length === 0 ? (
            <p>No sales yet. A sale shows here when a brand you introduced pays.</p>
          ) : (
            <div className="table-wrap">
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
    </Page>
  );
}
