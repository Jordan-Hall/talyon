// What hosting costs, from the hub's own plans.

import type { ReactNode } from "react";
import { money, price, type PartnerPlan } from "../partners/plans";

export function PlanTable({ plans, billing, annualMonths, first, action }: {
  plans: readonly PartnerPlan[];
  billing: string;
  annualMonths: number;
  /** A row above the plans. */
  first?: ReactNode;
  /** With it, each row says what the plan includes and ends in this. */
  action?: (plan: PartnerPlan) => ReactNode;
}) {
  return (
    <div className="st-table is-rows" tabIndex={0} role="region" aria-label="Plans for communities">
      <table>
        <thead>
          <tr>
            <th scope="col">For communities</th>
            <th scope="col">Price</th>
            <th scope="col">Members</th>
            {action && <th scope="col">What you get</th>}
            <th scope="col">Set-up</th>
            {action && (
              <td>
                <span className="visually-hidden">Contact</span>
              </td>
            )}
          </tr>
        </thead>
        <tbody>
          {first}
          {plans.map((p) => {
            const [amount, every] = price(p, billing, annualMonths).split(/ (.*)/);
            return (
              <tr key={p.id}>
                <th scope="row">
                  <strong>{p.name}</strong>
                  <small>{p.summary}</small>
                </th>
                <td className="st-price">
                  <strong>{amount}</strong> <small>{every}</small>
                </td>
                <td data-label="Members">
                  <span>
                    Up to {p.members.toLocaleString("en-GB")}
                    {action && <small>then {money(p.extra_member)} each a month</small>}
                  </span>
                </td>
                {action && <td data-label="You get">{p.includes.join(". ")}.</td>}
                <td data-label="Set-up">{p.setup > 0 ? `${money(p.setup)} once` : "Free"}</td>
                {action && <td>{action(p)}</td>}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
