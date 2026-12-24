import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Admin, type PartnerApplication } from "../api/admin";
import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { AppProvider } from "../app/context";
import { PartnerApplications } from "./partner-applications";
import { AffiliatesPage } from "./affiliates";
import { PartnersPage } from "./partners";

const plan = {
  id: "pro",
  name: "Pro",
  summary: "Your own domain.",
  monthly: 39900,
  setup: 49900,
  members: 500,
  extra_member: 150,
  includes: ["Your own domain"],
};
const offer = { plans: [plan], tax_note: "Prices exclude VAT.", annual_months: 10, referral_percent: 15, referral_months: 12 };

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function stub() {
  const sent: Record<string, unknown> = {};
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (init?.body) sent[url] = JSON.parse(String(init.body));
      const reply = url.endsWith("/plans") ? offer : url.endsWith("/apply") ? { token: "tok" } : { ok: true };
      return new Response(JSON.stringify(reply), { status: 200 });
    }),
  );
  return sent;
}

function page(partners: boolean) {
  const brand = {
    id: "talyon",
    name: "Talyon",
    color: "#D9A441",
    site: { name: "Field Guide", landing: true, training: false, partners, package: null },
  } as unknown as Brand;
  return render(
    <AppProvider hub={new Hub(brand.id)} brand={brand}>
      <PartnersPage />
    </AppProvider>,
  );
}

it("shows the hub's plans and sends a message once the code is entered", async () => {
  const sent = stub();
  page(true);
  expect((await screen.findByRole("row", { name: /Pro/ })).textContent).toContain("£399 a month");
  expect(screen.getByText("£499 once")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Yearly" }));
  expect(screen.getByRole("row", { name: /Pro/ }).textContent).toContain("£3,990 a year");
  fireEvent.click(screen.getByRole("button", { name: "Contact us about Pro" }));
  const type = (label: RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
  // The example name in the preview is never what is sent.
  expect((screen.getByLabelText(/^Brand name/) as HTMLInputElement).value).toBe("");
  type(/^Brand name/, "Acme Gold");
  type(/Your name/, "Sam");
  type(/^Email/, "sam@example.com");
  fireEvent.click(screen.getByRole("button", { name: "Email me a code" }));
  type((await screen.findByLabelText(/Code/)) && /Code/, "12345678");
  fireEvent.click(screen.getByRole("button", { name: "Send message" }));
  expect(await screen.findByText(/We have your message/)).toBeTruthy();
  expect(sent["/v1/partners/apply"]).toMatchObject({ brand: "Acme Gold", plan: "pro", billing: "annual", company_fax: "" });
  expect(sent["/v1/partners/confirm"]).toEqual({ token: "tok", code: "12345678" });
});

it("offers nothing on a brand without partners", () => {
  stub();
  page(false);
  expect(screen.getByText("Field Guide does not offer white-label brands here.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Contact us/ })).toBeNull();
});

it("creates a brand only after the owner confirms the approval", async () => {
  const admin = new Admin(new Hub("talyon"));
  const waiting: PartnerApplication = {
    id: 7, brand: "Acme Gold", contact: "Sam", email: "sam@example.com", website: "", message: "", introduced_by: "",
    billing: "annual", terms: { plan, annual_months: 10 }, status: "waiting", tenant_id: null, address: null,
    created_ms: 1790000000000, decided_ms: null,
  };
  vi.spyOn(admin, "partnerApplications").mockResolvedValue([waiting]);
  vi.spyOn(admin, "affiliates").mockResolvedValue({ partners: [], payments: [] });
  const change = vi.spyOn(admin, "change").mockResolvedValue({});
  render(<PartnerApplications admin={admin} />);
  const approve = await screen.findByRole("button", { name: "Approve" });
  fireEvent.click(approve);
  expect(change).not.toHaveBeenCalled();
  fireEvent.click(await screen.findByRole("button", { name: "Confirm approve" }));
  await vi.waitFor(() => expect(change).toHaveBeenCalledWith("/v1/platform/partners/7/approve", { tenant: "acmegold" }));
});

it("a partner joins free, and pay is tied to white-label sales only", async () => {
  const sent = stub();
  const brand = { id: "talyon", name: "Talyon", color: "#D9A441", site: { name: "Field Guide", landing: true, training: false, partners: true, package: null } } as unknown as Brand;
  render(
    <AppProvider hub={new Hub(brand.id)} brand={brand}>
      <AffiliatesPage />
    </AppProvider>,
  );
  expect(await screen.findByText(/Commission only comes from white-label sales/)).toBeTruthy();
  expect(screen.getByText(/On the £399 plan that’s £59.85 a month/)).toBeTruthy();
  expect(screen.queryByLabelText(/partner who told you/)).toBeNull();
  fireEvent.change(screen.getByLabelText(/Your name/), { target: { value: "Ann" } });
  fireEvent.change(screen.getByLabelText(/^Email/), { target: { value: "ann@example.com" } });
  fireEvent.click(screen.getByRole("button", { name: "Email me a code" }));
  await vi.waitFor(() => expect(sent["/v1/affiliates/join"]).toMatchObject({ name: "Ann", introduced_by: "", company_fax: "" }));
});
