// Platform Terms of Service, Risk Disclosure & Anonymised Statistics Policy (/terms).
// Explains how closed trade metrics are strictly anonymised, normalised by currency &
// lot size for transparent platform statistics, and how any member can opt out in 1 click.

import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { Page } from "../ui/ui";
import { DisclaimerText } from "../legal/DisclaimerGate";

export function TermsPage() {
  const { brand, user } = useApp();

  return (
    <Page title="Terms & Anonymised Statistics">
      <p className="muted">
        Effective for all {siteOf(brand).name} web, mobile, and desktop trading workspaces.
      </p>

      <DisclaimerText brand={siteOf(brand).name} />

      <h2>1. Risk Disclosure &amp; Platform Scope</h2>
      <p>
        {siteOf(brand).name} provides charting, risk calculators, trade execution routing,
        journalling, and monitoring tools. Nothing displayed in the platform
        constitutes regulated financial or investment advice. Leveraged trading
        in CFDs, forex, metals, indices, and crypto carries a high risk of losing
        money rapidly. Past results—whether individual or aggregated—do not
        guarantee future performance.
      </p>

      <h2>2. Anonymised Platform Performance Statistics (Opt-Out Anytime)</h2>
      <p>
        To monitor platform reliability and publish transparent, verified
        aggregate performance statistics for the community, {siteOf(brand).name}{" "}
        aggregates closed trade outcomes from opted-in accounts in strictly
        anonymised form:
      </p>
      <ul>
        <li>
          <strong>What is included:</strong> instrument symbol, trade direction,
          position lot size, account currency, and net closed P&amp;L (plus
          stop-loss R-multiple when set).
        </li>
        <li>
          <strong>What is NEVER included:</strong> your name, email address,
          user ID, broker account login number, device identifiers, IP address,
          or any individual trade attribution.
        </li>
        <li>
          <strong>Currency &amp; Lot-Size Normalisation:</strong> because
          traders operate in different currencies (such as USD, GBP, EUR, or
          cent accounts) and different position sizes, aggregates are reported
          both per raw currency and normalised to USD and standardised lot sizes
          (0.10 and 1.00 standard lots) so results cannot be distorted by a
          single large account.
        </li>
        <li>
          <strong>Your control — Turn Off Anytime:</strong> participation is
          completely optional. You can switch{" "}
          <strong>Share anonymised trade statistics</strong> off at any time in{" "}
          {user ? (
            <Link to="/account">Account &rarr; Your data</Link>
          ) : (
            <span>Account &rarr; Your data (or Settings in the mobile app)</span>
          )}
          . As soon as it is turned off, all of your closed trades are
          immediately excluded from platform totals and promotional summaries.
        </li>
      </ul>

      <h2>3. Privacy, Data Export &amp; Account Erasure (UK GDPR)</h2>
      <p>
        You retain full control over your personal data. At any time from{" "}
        {user ? <Link to="/account">Your account</Link> : <span>Your account</span>},
        you can download a complete JSON copy of everything held for your
        account or permanently erase your account and associated journal,
        charts, and linked account numbers.
      </p>
      <p id="connected-accounts">
        If you connect Google, Facebook or X to sign in, we keep that
        account&rsquo;s id and the email address, name or handle it shows us,
        and use them only to sign you in. We never post for you or read
        anything else. To delete them, open Sign-in and security and press
        Disconnect; erasing your account deletes them too.
      </p>

      <div className="row-actions">
        {user ? (
          <Link to="/account" className="button primary">
            Manage my privacy &amp; opt-out setting
          </Link>
        ) : (
          <Link to="/sign-in" className="button primary">
            Sign in to manage preferences
          </Link>
        )}
        <Link to="/licences" className="button">
          Licences
        </Link>
      </div>
    </Page>
  );
}
