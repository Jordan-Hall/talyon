import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CrmPage, positiveId, dateTimeMs, localDateTime } from "./crm";
import {
  EditRole,
  LiveForm,
  EventForm,
  ChannelImportOutcome,
  Action,
  CrmWorkspace,
  BotForm,
  TrailingSwitch,
} from "./crm";
import { Admin, capabilitiesDecoder } from "../api/admin";
import { Problem, HubError } from "../api/http";
import { AppProvider } from "../app/context";
import { parseRoute, usePath } from "../app/router";
import { Hub } from "../api/hub";
import { Session } from "../api/session";
import type { Tokens } from "../api/types";

const user = {
  id: 1,
  tenant_id: "tmt",
  email: "staff@example.com",
  name: "Staff",
  role: "custom",
  must_change_password: false,
  provider: false,
};
it("turns trailing off on a brand channel through the trailing endpoint", async () => {
  const admin = new Admin(new Hub("tmt"));
  const change = vi.spyOn(admin, "change").mockResolvedValue({ channel_id: -100, trailing_allowed: false });
  const reload = vi.fn();
  render(<TrailingSwitch admin={admin} id={-100} name="Gold VIP" allowed={true} reload={reload} />);
  expect(screen.getByText("Off: members' phones will not trail stops on trades from this channel.")).toBeTruthy();
  const save = screen.getByRole("button", { name: "Save trailing" }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  fireEvent.click(screen.getByLabelText("Allow trailing stops"));
  expect(save.disabled).toBe(false);
  fireEvent.click(save);
  expect(screen.getByRole("dialog").textContent).toContain("Stop members' phones trailing stops on trades from Gold VIP?");
  fireEvent.click(screen.getByRole("button", { name: "Confirm save trailing" }));
  await screen.findByText("Saved.");
  expect(change).toHaveBeenCalledWith("/v1/admin/channels/-100/trailing", { trailing_allowed: false }, "PUT");
  expect(reload).toHaveBeenCalledOnce();
});
it('reviews exact Telegram group IDs and preserves the captured token action', async () => {
  const admin = new Admin(new Hub('tmt'));
  const groups = [{ chat_id: '-1001234567890123456', title: 'Gold', invite_link: 'https://t.me/gold' }];
  const save = vi.spyOn(admin, 'saveBot').mockResolvedValue({ username: 'gold_bot', groups, version: '15' });
  const reload = vi.fn();
  render(<BotForm admin={admin} username="gold_bot" original={groups} version="14" reload={reload} />);
  fireEvent.click(screen.getByRole('button', { name: 'Save bot' }));
  expect(screen.getByRole('dialog').textContent).toContain('-1001234567890123456');
  fireEvent.change(screen.getByLabelText('Bot token action'), { target: { value: 'clear' } });
  fireEvent.click(screen.getByRole('button', { name: 'Confirm save bot' }));
  await screen.findByText('Saved.');
  expect(save).toHaveBeenCalledWith(groups, { token_action: 'preserve' }, '14');
  expect(reload).toHaveBeenCalledOnce();
});
it('makes clearing explicit and blocks stale Telegram retries until a new catalogue review', async () => {
  const admin = new Admin(new Hub('tmt'));
  const save = vi.spyOn(admin, 'saveBot').mockRejectedValue(new HubError(409, 'Bot settings changed.'));
  const reload = vi.fn();
  render(<BotForm admin={admin} username="gold_bot" original={[{ chat_id: '-1', title: 'Gold', invite_link: '' }]} version="14" reload={reload} />);
  fireEvent.change(screen.getByLabelText('Bot token action'), { target: { value: 'clear' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save bot' }));
  expect(screen.getByRole('dialog').textContent).toContain('Token action: clear. Groups: none.');
  fireEvent.click(screen.getByRole('button', { name: 'Confirm save bot' }));
  await screen.findByText('Refresh bot settings and review them again before saving.');
  expect(save).toHaveBeenCalledWith([], { token_action: 'clear' }, '14');
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save bot' }).disabled).toBe(true);
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Confirm save bot' }).disabled).toBe(true);
  expect(reload).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole('button', { name: 'Refresh bot settings' }));
  expect(reload).toHaveBeenCalledOnce();
  expect(save).toHaveBeenCalledOnce();
});
it("offers only backend-supported statuses for live calls and events", () => {
  const admin = new Admin(new Hub("tmt"));
  const live = {
    id: 1,
    title: "Call",
    description: "",
    starts_ms: Date.now(),
    duration_min: 60,
    educator: null,
    join_url: "",
    recording_url: "",
    members_only: true,
    status: "scheduled",
  };
  const view = render(
    <LiveForm admin={admin} original={live} reload={() => undefined} />,
  );
  expect(screen.queryByRole("option", { name: "finished" })).toBeNull();
  expect(screen.getByRole("option", { name: "cancelled" })).toBeTruthy();
  view.unmount();
  render(
    <EventForm
      admin={admin}
      venues={[]}
      original={{
        id: 1,
        title: "Event",
        description: "",
        location: "",
        hub: null,
        starts_ms: Date.now(),
        ends_ms: Date.now() + 60000,
        capacity: null,
        going: 0,
        members_only: true,
        status: "scheduled",
        kind: "in_person",
        join_url: "",
        cutoff_min: null,
        series_id: null,
        repeat_every: null,
        waiting: 0,
      }}
      reload={() => undefined}
    />,
  );
  expect(screen.queryByRole("option", { name: "finished" })).toBeNull();
  expect(screen.getByRole("option", { name: "scheduled" })).toBeTruthy();
});
it("does not offer platform permissions while editing a foreign brand role", () => {
  const powers = capabilitiesDecoder(
    {
      owner: true,
      capabilities: [
        "users.view",
        "roles.manage",
        "tenants.manage",
        "channels.manage",
        "channels.offer",
        "audit.view_all",
      ],
      tenant: {
        id: "otherbrand",
        name: "Other",
        accent: "",
        status: "active",
        registration: "closed",
        switches: {},
        platform: false,
      },
    },
    "",
  );
  render(
    <EditRole
      admin={new Admin(new Hub("tmt"), "otherbrand")}
      role={{
        key: "staff",
        name: "Staff",
        capabilities: ["users.view"],
        builtin: false,
        users: 1,
        editable_by_you: true,
      }}
      powers={powers}
      reload={() => undefined}
    />,
  );
  expect(screen.getByRole("checkbox", { name: "See members and users" })).toBeTruthy();
  expect(screen.queryByRole("checkbox", { name: "tenants.manage" })).toBeNull();
  expect(
    screen.queryByRole("checkbox", { name: "channels.manage" }),
  ).toBeNull();
});
it("reports a zero-channel import as a no-op", () => {
  render(<ChannelImportOutcome imported={0} />);
  expect(screen.getByRole("status").textContent).toContain(
    "No channels were imported",
  );
  expect(screen.queryByText("Saved.")).toBeNull();
});
it("clears an earlier action success when its next attempt fails", async () => {
  const run = vi
    .fn()
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce(new Problem("Change failed"));
  render(<Action label="Save test" run={run} />);
  fireEvent.click(screen.getByRole("button", { name: "Save test" }));
  expect(await screen.findByText("Saved.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save test" }));
  expect(await screen.findByText("Change failed")).toBeTruthy();
  expect(screen.queryByText("Saved.")).toBeNull();
});
it('runs the exact reviewed action even if its parent edits the proposed change', async () => {
  const original = vi.fn().mockResolvedValue(undefined);
  const changed = vi.fn().mockResolvedValue(undefined);
  const view = render(<Action label="Change role" confirm="Change role to viewer?" run={original} />);
  fireEvent.click(screen.getByRole('button', {name: 'Change role'}));
  view.rerender(<Action label="Change role" confirm="Change role to owner?" run={changed} />);
  expect(screen.getByText('Change role to viewer?')).toBeTruthy();
  expect(screen.queryByText('Change role to owner?')).toBeNull();
  fireEvent.click(screen.getByRole('button', {name: 'Confirm change role'}));
  await screen.findByText('Saved.');
  expect(original).toHaveBeenCalledOnce(); expect(changed).not.toHaveBeenCalled();
});
it('discards an unsubmitted CRM confirmation when the browser is backgrounded', () => {
  const run = vi.fn().mockResolvedValue(undefined);
  render(<Action label="Remove member" confirm="Remove this member?" run={run} />);
  fireEvent.click(screen.getByRole('button', {name: 'Remove member'}));
  expect(screen.getByRole('dialog')).toBeTruthy();
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  fireEvent(document, new Event('visibilitychange'));
  expect(screen.queryByRole('dialog')).toBeNull(); expect(run).not.toHaveBeenCalled();
  visibility.mockRestore();
});
const tokens: Tokens = {
  access_token: "access",
  access_expires_in: 900,
  refresh_token: "refresh",
  refresh_expires_in: 1000,
  user,
};
const tenant = {
  id: "tmt",
  name: "Brand",
  accent: "#d9a441",
  status: "active",
  registration: "closed",
  switches: {},
};
function show(caps: string[]) {
  const session = new Session({
    brand: "tmt",
    store: { get: () => null, set: () => undefined, clear: () => undefined },
    lock: (_name, run) => run(),
    refresh: async () => tokens,
    logout: async () => undefined,
  });
  session.accept(tokens);
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: RequestInfo | URL) => {
      const path = String(url);
      const value =
        path === "/v1/me/capabilities"
          ? { owner: false, capabilities: caps, tenant }
          : path === "/v1/me"
            ? { user, tenant }
            : path.startsWith("/v1/admin/members")
              ? { members: [] }
              : path.startsWith("/v1/admin/users?")
                ? {
                    users: [
                      { ...user, status: "active", role_name: "Read only" },
                    ],
                  }
                : path.endsWith("/grants")
                  ? { grants: [], entitled_channels: [] }
                  : path === "/v1/admin/roles"
                    ? { roles: [] }
                    : {};
      return new Response(JSON.stringify(value), { status: 200 });
    }),
  );
  render(
    <AppProvider
      hub={new Hub("tmt", session)}
      brand={{
        id: "tmt",
        name: "Brand",
        accent: "#d9a441",
        logo_url: null,
        registration: "closed",
      }}
    >
      <AtAddress />
    </AppProvider>,
  );
}
/** The section comes from the address, as the site gives it. */
function AtAddress() {
  const route = parseRoute(usePath());
  return <CrmPage section={route.page === "crm" ? route.section : undefined} />;
}
afterEach(() => {
  window.history.replaceState(null, "", "/");
  cleanup();
  vi.unstubAllGlobals();
});
it("shows no management tools for an account without capabilities", async () => {
  show([]);
  expect(
    await screen.findByText("Your role has nothing to manage here."),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Create brand" })).toBeNull();
  expect(screen.queryByText("Add member")).toBeNull();
});
it('refreshes current permissions on focus and removes management forms after demotion', async () => {
  show(['users.view']);
  await screen.findByText('No members match.');
  const original = globalThis.fetch;
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, options?: RequestInit) => String(input) === '/v1/me/capabilities'
    ? new Response(JSON.stringify({owner: false, capabilities: [], tenant}), {status: 200}) : original(input, options)));
  fireEvent(window, new Event('focus'));
  await screen.findByText('Your role has nothing to manage here.');
  expect(screen.queryByRole('navigation', {name: 'Brand admin sections'})).toBeNull();
});
it("groups only permitted admin sections and preserves one button per section", async () => {
  show(["users.view"]);
  expect(await screen.findByText("No members match.")).toBeTruthy();
  expect(screen.getByText("Managing Brand")).toBeTruthy();
  const nav = screen.getByRole("navigation", { name: "Brand admin sections" });
  expect(within(nav).getByText("People")).toBeTruthy();
  expect(within(nav).queryByText("Platform")).toBeNull();
  expect(within(nav).getAllByRole("button", { name: "Users" })).toHaveLength(1);
  expect(within(nav).getAllByRole("button", { name: "Members" })).toHaveLength(
    1,
  );
  const toggle = within(nav).getByRole("button", {
    name: "Browse admin sections",
  });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(within(nav).getByRole("button", { name: "Users" }));
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(
    within(nav)
      .getByRole("button", { name: "Users" })
      .getAttribute("aria-current"),
  ).toBe("page");
  expect(window.location.pathname).toBe("/admin/users");
  expect(
    screen.getByText(
      "Manage sign-in access, roles, channel grants and registered devices.",
    ),
  ).toBeTruthy();
});
it("allows users.view staff to read members without editing or resetting them", async () => {
  show(["users.view"]);
  expect(await screen.findByText("No members match.")).toBeTruthy();
  expect(screen.queryByText("Add member")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Users" }));
  fireEvent.click(await screen.findByText("Staff · Read only"));
  expect(
    await screen.findByText("staff@example.com · Read only · active"),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Email password reset" }),
  ).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Reset two-step sign-in" }),
  ).toBeNull();
});
it("rejects unsafe IDs and invalid scheduling values before mutation", () => {
  expect(positiveId("123456")).toBe(123456);
  for (const value of ["0", "-1", "1.2", "", "9007199254740993"])
    expect(() => positiveId(value)).toThrow();
  expect(() => dateTimeMs("invalid")).toThrow();
  const timestamp = new Date(2026, 8, 30, 15, 30).getTime();
  expect(dateTimeMs(localDateTime(timestamp))).toBe(timestamp);
});
it("does not display a late member response from a previously selected brand", async () => {
  let completeOld: ((response: Response) => void) | undefined;
  const response = (body: unknown) =>
    new Response(JSON.stringify(body), { status: 200 });
  const session = new Session({
    brand: "tmt",
    store: { get: () => null, set: () => undefined, clear: () => undefined },
    lock: (_name, run) => run(),
    refresh: async () => tokens,
    logout: async () => undefined,
  });
  session.accept(tokens);
  const powers = capabilitiesDecoder(
    {
      owner: true,
      acts_on_other_brands: true,
      capabilities: ["users.view", "tenants.manage"],
      tenant: { ...tenant, platform: true },
    },
    "",
  );
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/v1/platform/tenants")
        return response({
          tenants: ["first", "second"].map((id) => ({
            tenant: { ...tenant, id, name: id, platform: false },
            channels: [],
          })),
        });
      const acting = new Headers(init?.headers).get("X-Tenant");
      if (acting === "first")
        return new Promise<Response>((resolve) => {
          completeOld = resolve;
        });
      if (acting === "second")
        return response({
          members: [
            { id: 2, name: "Current brand member", email: "new@example.com" },
          ],
        });
      return response({ members: [] });
    }),
  );
  render(
    <CrmWorkspace
      powers={powers}
      hub={new Hub("tmt", session)}
      reload={() => undefined}
    />,
  );
  const selector = await screen.findByRole("combobox", {
    name: "Acting brand",
  });
  fireEvent.change(selector, { target: { value: "first" } });
  await act(async () => {
    await Promise.resolve();
  });
  expect(completeOld).toBeTypeOf("function");
  fireEvent.change(selector, { target: { value: "second" } });
  expect(
    await screen.findByRole("heading", { name: "Current brand member" }),
  ).toBeTruthy();
  await act(async () => {
    completeOld?.(
      response({
        members: [
          { id: 1, name: "Old brand member", email: "old@example.com" },
        ],
      }),
    );
    await Promise.resolve();
  });
  expect(
    screen.queryByRole("heading", { name: "Old brand member" }),
  ).toBeNull();
  expect(
    screen.getByRole("heading", { name: "Current brand member" }),
  ).toBeTruthy();
});

it('focuses cancellation and returns focus after Escape without sending a CRM mutation', () => {
  const run = vi.fn().mockResolvedValue(undefined);
  render(<Action label="Remove member" confirm="Remove this member?" run={run} />);
  const trigger = screen.getByRole('button', {name: 'Remove member'});
  fireEvent.click(trigger);
  expect(document.activeElement).toBe(screen.getByRole('button', {name:'Cancel'}));
  fireEvent.keyDown(document.activeElement!, {key:'Escape'});
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(trigger);
  expect(run).not.toHaveBeenCalled();
});

it("finds an admin section by what it is for, and lists only sections this role may open", async () => {
  show(["profiles.manage", "users.view"]);
  const search = await screen.findByRole("searchbox", { name: "Search admin settings" });
  const sections = within(screen.getByRole("navigation", { name: "Brand admin sections" }));
  fireEvent.change(search, { target: { value: "sign-in devices" } });
  expect(sections.queryByRole("button", { name: /^Members/ })).toBeNull();
  fireEvent.click(sections.getByRole("button", { name: /^Users/ }));
  expect((search as HTMLInputElement).value).toBe("");
  fireEvent.change(search, { target: { value: "telegram bot" } });
  expect(sections.getByRole("status").textContent).toContain("Nothing found");
});
