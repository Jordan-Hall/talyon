// A white-label plan as the hub sends it; money is in pence.

import { array, num, object, str, type Infer } from "../api/decode";

export const partnerTermsDecoder = object({
  id: str,
  name: str,
  summary: str,
  monthly: num,
  setup: num,
  members: num,
  extra_member: num,
  includes: array(str),
});
export type PartnerPlan = Infer<typeof partnerTermsDecoder>;

export function money(pence: number): string {
  const whole = pence % 100 === 0;
  return (pence / 100).toLocaleString("en-GB", {
    style: "currency",
    currency: "GBP",
    minimumFractionDigits: whole ? 0 : 2,
    maximumFractionDigits: whole ? 0 : 2,
  });
}

export function price(p: PartnerPlan, billing: string, annualMonths: number): string {
  return billing === "annual" ? `${money(p.monthly * annualMonths)} a year` : `${money(p.monthly)} a month`;
}

/** A brand id made from its name: lowercase letters and digits only. */
export function brandId(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 40);
}
