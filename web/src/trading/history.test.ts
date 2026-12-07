import { describe, expect, it } from "vitest";
import { signalHistoryVisible } from "./history";
import type { Me, User } from "../api/types";
import type { Json } from "../api/trading";

const user: User = { id: 42, tenant_id: "brand", email: "member@test", name: "Member", role: "customer", provider: false, must_change_password: false };
const access: Me = { user, tenant: { switches: { journal: false, live_calls: false, hubs_and_events: false, trader_profiles: false, orderflow: false, orderflow_gold_hub: false } }, accounts: [], entitled_channels: [-1] };
const source = { kind: "hub", hub_id: "embedded_hub", tenant_id: "brand", member_id: 42 };
const row = (attribution: Json): Record<string, Json> => ({ message: { channel_id: -1, source: attribution, text: "Stored record" } });

describe("signal history visibility", () => {
  it("requires the current member, brand, embedded Hub and resolved grant", () => {
    expect(signalHistoryVisible(row(source), user, access)).toBe(true);
    expect(signalHistoryVisible(row(source), null, access)).toBe(false);
    expect(signalHistoryVisible(row(source), user, null)).toBe(false);
    expect(signalHistoryVisible(row(source), user, { ...access, entitled_channels: [] })).toBe(false);
    expect(signalHistoryVisible(row(source), user, { ...access, user: { ...user, id: 99 } })).toBe(false);
    expect(signalHistoryVisible(row({ ...source, tenant_id: "other" }), user, access)).toBe(false);
    expect(signalHistoryVisible(row({ ...source, member_id: 99 }), user, access)).toBe(false);
    expect(signalHistoryVisible(row({ ...source, hub_id: "https://another" }), user, access)).toBe(false);
    expect(signalHistoryVisible(row({ kind: "future_source" }), user, access)).toBe(false);
  });
  it("keeps private records visible and applies reversible legacy hiding", () => {
    const privateRow = row({ kind: "private_telegram" });
    expect(signalHistoryVisible(privateRow, null, null)).toBe(true);
    const legacy = row(null);
    expect(signalHistoryVisible(legacy, null, null)).toBe(false);
    expect(signalHistoryVisible(legacy, user, null)).toBe(true);
    expect(legacy.message).toEqual({ channel_id: -1, source: null, text: "Stored record" });
  });
});
