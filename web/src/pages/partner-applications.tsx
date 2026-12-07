// The owner's queue of white-label applications and partners (Staff, White label and partners).

import { useState } from "react";
import type { Admin, Affiliates, PartnerApplication } from "../api/admin";
import { seg } from "../api/http";
import { brandId, money, price } from "../partners/plans";
import { ErrorNote, Field, Loading, useLoad } from "../ui/ui";
import { Action } from "./crm";

export function PartnerApplications({ admin }: { admin: Admin }) {
  const [data, reload] = useLoad(async () => {
    const [apps, money] = await Promise.all([admin.partnerApplications(), admin.affiliates()]);
    return { apps, ...money };
  }, [admin]);
  if (data.state === "failed") return <ErrorNote message={data.message} />;
  if (data.state !== "ready") return <Loading what="the applications" />;
  const { apps, partners, payments } = data.value;
  return (
    <>
      <h2>White-label brands</h2>
      {apps.length === 0 && <p>No one has applied yet. You are emailed about each application.</p>}
      {apps.map((a) => (
        <Application key={a.id} a={a} payments={payments.filter((p) => p.application === a.id)} admin={admin} reload={reload} />
      ))}
      <h2>Partners</h2>
      {partners.length === 0 && <p>No one has asked to be a partner yet.</p>}
      {partners.map((p) => (
        <Partner key={p.id} p={p} introducer={partners.find((x) => x.id === p.upline)} admin={admin} reload={reload} />
      ))}
    </>
  );
}

const STATUS: Record<string, string> = { waiting: "Waiting for you", approved: "Approved", rejected: "Turned down" };

type PartnerRow = Affiliates["partners"][number];

function Partner({ p, introducer, admin, reload }: { p: PartnerRow; introducer: PartnerRow | undefined; admin: Admin; reload: () => void }) {
  const path = `/v1/platform/affiliates/${seg(p.id)}`;
  const decide = (status: string) => async () => {
    await admin.change(`${path}/decide`, { status });
    reload();
  };
  return (
    <article>
      <h3>{p.name || `Partner ${p.code}`}</h3>
      <p>
        {p.status === "closed" ? "Closed" : (STATUS[p.status] ?? p.status)}. Code {p.code}. <a href={`mailto:${p.email}`}>{p.email}</a>
      </p>
      {p.website && <p>Website: {p.website}</p>}
      {introducer && <p>Introduced by partner {introducer.code}</p>}
      {p.status !== "waiting" && (
        <p>
          Earned {money(p.earned)}, {money(p.owed)} owed.
        </p>
      )}
      {p.status === "waiting" && (
        <>
          <Action label="Approve" confirm={`Let ${p.name} sell for commission? They are emailed their code.`} run={decide("approved")} />
          <Action label="Turn down" confirm={`Turn down ${p.name}? They are emailed straight away.`} run={decide("rejected")} />
        </>
      )}
      {p.owed > 0 && (
        <Action
          label="Mark as paid"
          confirm={`Have you paid ${p.name || p.code} ${money(p.owed)}? This only records it.`}
          run={async () => {
            await admin.change(`${path}/paid`, { amount: p.owed });
            reload();
          }}
        />
      )}
      {p.status === "approved" && p.owed <= 0 && (
        <Action label="Close" confirm={`Close ${p.name}'s partner account and remove their details?`} run={decide("closed")} />
      )}
    </article>
  );
}

function Payments({ a, payments, admin, reload }: { a: PartnerApplication; payments: Affiliates["payments"]; admin: Admin; reload: () => void }) {
  const [reference, setReference] = useState("");
  const [amount, setAmount] = useState("");
  const [date, setDate] = useState(() => new Date().toISOString().slice(0, 10));
  const pence = /^\d+(\.\d{1,2})?$/.test(amount) ? Math.round(Number(amount) * 100) : 0;
  return (
    <>
      <h4>Payments</h4>
      {payments.map((p) => (
        <div key={p.id}>
          <p>
            {new Date(p.paid_ms).toLocaleDateString("en-GB")}: {money(p.amount)}, {p.reference}
            {p.refunded_ms && " (refunded)"}
          </p>
          {!p.refunded_ms && (
            <Action
              label="Refunded"
              confirm={`Was ${p.reference} (${money(p.amount)}) given back? Any commission on it is taken back too.`}
              run={async () => {
                await admin.change(`/v1/platform/payments/${seg(p.id)}/refund`);
                reload();
              }}
            />
          )}
        </div>
      ))}
      <Field label="Invoice or bank reference" value={reference} onValue={setReference} maxLength={80} />
      <Field label="Amount without tax (£)" value={amount} onValue={setAmount} inputMode="decimal" />
      <Field label="Date paid" type="date" value={date} onValue={setDate} />
      <Action
        label="Record payment"
        disabled={!reference.trim() || pence <= 0 || !date}
        confirm={`Has ${a.brand} really paid ${money(pence)}? Commission is worked out from this.`}
        run={async () => {
          await admin.change(`/v1/platform/partners/${seg(a.id)}/payments`, { reference: reference.trim(), amount: pence, paid_ms: Date.parse(date) });
          setReference("");
          setAmount("");
          reload();
        }}
      />
    </>
  );
}

function Application({ a, payments, admin, reload }: { a: PartnerApplication; payments: Affiliates["payments"]; admin: Admin; reload: () => void }) {
  const [id, setId] = useState(brandId(a.brand));
  const [host, setHost] = useState(a.address ?? "");
  const path = `/v1/platform/partners/${seg(a.id)}`;
  const { plan, annual_months } = a.terms;
  const agreed = `${price(plan, a.billing, annual_months)}${plan.setup > 0 ? ` and ${money(plan.setup)} to set up` : ""}`;
  return (
    <article>
      <h3>{a.brand}</h3>
      <p>
        {STATUS[a.status] ?? a.status}, {new Date(a.decided_ms ?? a.created_ms).toLocaleDateString("en-GB")}
      </p>
      <p>
        {plan.name}: {agreed}. {plan.members.toLocaleString("en-GB")} members, then {money(plan.extra_member)} each a month.
      </p>
      <p>
        {a.contact} <a href={`mailto:${a.email}`}>{a.email}</a>
      </p>
      {a.website && <p>Website: {a.website}</p>}
      {a.introduced_by && <p>Partner code: {a.introduced_by}</p>}
      {a.message && <p>{a.message}</p>}
      {a.status === "waiting" && (
        <>
          <Field label="Brand ID" value={id} onValue={setId} hint="Lowercase letters and digits. It cannot be changed later." />
          <Action
            label="Approve"
            confirm={`Create the brand ${a.brand} (${id}) and an owner login for ${a.email}? They are emailed straight away.`}
            run={async () => {
              await admin.change(`${path}/approve`, { tenant: id });
              reload();
            }}
          />
          <Action
            label="Turn down"
            confirm={`Turn down ${a.brand}? They are emailed straight away.`}
            run={async () => {
              await admin.change(`${path}/reject`);
              reload();
            }}
          />
        </>
      )}
      {a.status === "approved" && (
        <>
          <p>Brand ID: {a.tenant_id}. Collect payment outside the platform. Apps in the plan are built by us.</p>
          <Field
            label="Web address"
            value={host}
            onValue={setHost}
            hint="Point its DNS and the server's route here first. Saving opens the brand there and emails the owner."
          />
          <Action
            label="Save web address"
            confirm={host.trim() ? `Open ${a.brand} at ${host.trim()} and email ${a.email}?` : `Take the web address away from ${a.brand}?`}
            run={async () => {
              await admin.change(`${path}/address`, { address: host.trim() || null }, "PUT");
              reload();
            }}
          />
          <Payments a={a} payments={payments} admin={admin} reload={reload} />
        </>
      )}
    </article>
  );
}
