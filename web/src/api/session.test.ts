import { describe, expect, it, vi } from "vitest";

import { HubError } from "./http";
import { Session, SignedOutError, type Lock, type TokenStore } from "./session";
import type { Tokens } from "./types";

function memoryStore(initial: string | null = null): TokenStore & { value: string | null } {
  const s = {
    value: initial,
    get: () => s.value,
    set: (t: string) => {
      s.value = t;
    },
    clear: () => {
      s.value = null;
    },
  };
  return s;
}

/** A real mutual-exclusion lock, as the Web Locks API gives across tabs. */
function mutex(): Lock {
  let tail: Promise<unknown> = Promise.resolve();
  return <T>(_name: string, run: () => Promise<T>) => {
    const next = tail.then(run, run);
    tail = next.catch(() => undefined);
    return next;
  };
}

let n = 0;
function tokens(brand = "talyon"): Tokens {
  n += 1;
  return {
    access_token: `access-${n}`,
    access_expires_in: 900,
    refresh_token: `refresh-${n}`,
    refresh_expires_in: 86400,
    user: { id: 7, tenant_id: brand, email: "a@b.co", name: "A", role: "customer", provider: false, must_change_password: false },
  };
}

/** A hub that rotates refresh tokens and ends the session on reuse, as gd-hub does. */
function rotatingHub(first: string) {
  let live = first;
  const spent = new Set<string>();
  const refresh = vi.fn(async (rt: string): Promise<Tokens> => {
    await new Promise((r) => setTimeout(r, 5));
    if (spent.has(rt) || rt !== live) {
      live = "";
      throw new HubError(401, "unauthorized");
    }
    spent.add(rt);
    const t = tokens();
    live = t.refresh_token;
    return t;
  });
  return { refresh };
}

function session(store: TokenStore, refresh: (rt: string) => Promise<Tokens>, lock: Lock = mutex(), now = () => 1_000_000) {
  return new Session({ brand: "talyon", store, lock, refresh, logout: vi.fn(async () => undefined), now });
}

describe("Session", () => {
  it('keeps reviewed context through refresh but rejects retries under a different login', async () => {
    const initial = tokens();
    const s = session(memoryStore(), async () => tokens());
    s.accept(initial); const context = s.reviewContext;
    await s.refresh(); expect(s.reviewContext).toBe(context);
    const call = vi.fn(async () => {s.accept(tokens()); throw new HubError(401, 'unauthorized');});
    await expect(s.authed(call)).rejects.toThrow('Your sign-in changed');
    expect(call).toHaveBeenCalledOnce(); expect(s.reviewContext).not.toBe(context);
  });
  it('does not let an obsolete refresh replace a newer explicit login', async () => {
    let finish: (value: Tokens) => void = () => {};
    const s = session(memoryStore(), async () => new Promise<Tokens>(resolve => {finish = resolve;}), (_name, run) => run());
    s.accept(tokens()); const pending = s.refresh();
    const newer = tokens(); s.accept(newer); const context = s.reviewContext;
    finish(tokens());
    await expect(pending).rejects.toThrow('Your sign-in changed');
    expect(s.reviewContext).toBe(context); expect(await s.accessToken()).toBe(newer.access_token);
  });
  it("refreshes once however many callers ask at the same time", async () => {
    const store = memoryStore("refresh-start");
    const hub = rotatingHub("refresh-start");
    const s = session(store, hub.refresh);
    const [a, b, c] = await Promise.all([s.accessToken(), s.accessToken(), s.accessToken()]);
    expect(hub.refresh).toHaveBeenCalledTimes(1);
    expect(a).toBe(b);
    expect(b).toBe(c);
    expect(store.value).not.toBe("refresh-start");
  });

  it("never sends a refresh token another tab already spent", async () => {
    // Two tabs: same browser storage, same lock, separate memory.
    const store = memoryStore("refresh-start");
    const hub = rotatingHub("refresh-start");
    const lock = mutex();
    const tabA = session(store, hub.refresh, lock);
    const tabB = session(store, hub.refresh, lock);
    await Promise.all([tabA.accessToken(), tabB.accessToken()]);
    expect(hub.refresh).toHaveBeenCalledTimes(2);
    const sent = hub.refresh.mock.calls.map((c) => c[0]);
    expect(new Set(sent).size).toBe(2);
    expect(tabA.currentUser).not.toBeNull();
    expect(tabB.currentUser).not.toBeNull();
  });

  it("keeps using the access token until shortly before it expires", async () => {
    let now = 0;
    const hub = rotatingHub("r0");
    const s = session(memoryStore("r0"), hub.refresh, mutex(), () => now);
    const first = await s.accessToken();
    now = 800_000;
    expect(await s.accessToken()).toBe(first);
    now = 880_000;
    expect(await s.accessToken()).not.toBe(first);
    expect(hub.refresh).toHaveBeenCalledTimes(2);
  });

  it("forgets the session when the hub refuses the refresh token", async () => {
    const store = memoryStore("stolen-and-spent");
    const s = session(store, async () => {
      throw new HubError(401, "unauthorized");
    });
    await expect(s.accessToken()).rejects.toBeInstanceOf(SignedOutError);
    expect(store.value).toBeNull();
    expect(s.remembered).toBe(false);
  });

  it("keeps the session through a network failure", async () => {
    const store = memoryStore("r1");
    const s = session(store, async () => {
      throw new TypeError("offline");
    });
    await expect(s.accessToken()).rejects.toBeInstanceOf(TypeError);
    expect(store.value).toBe("r1");
  });

  it("refreshes and retries once when a call answers 401", async () => {
    const hub = rotatingHub("r0");
    const s = session(memoryStore("r0"), hub.refresh);
    const seen: string[] = [];
    const result = await s.authed(async (token) => {
      seen.push(token);
      if (seen.length === 1) throw new HubError(401, "unauthorized");
      return "ok";
    });
    expect(result).toBe("ok");
    expect(seen).toHaveLength(2);
    expect(seen[0]).not.toBe(seen[1]);
  });

  it("refuses tokens for another brand and stores nothing", () => {
    const store = memoryStore();
    const s = session(store, rotatingHub("x").refresh);
    expect(() => s.accept(tokens("tmt"))).toThrow(HubError);
    expect(store.value).toBeNull();
    expect(s.currentUser).toBeNull();
  });

  it("accepts tokens for another brand on a shared platform domain and resets reviewContext", () => {
    const store = memoryStore();
    const s = new Session({
      brand: "talyon",
      allowAnyBrand: true,
      store,
      lock: mutex(),
      refresh: rotatingHub("x").refresh,
      logout: vi.fn(async () => undefined),
    });
    const t1 = tokens("talyon");
    s.accept(t1);
    const ctx1 = s.reviewContext;
    const t2 = tokens("brandb");
    s.accept(t2);
    expect(s.currentUser?.tenant_id).toBe("brandb");
    expect(s.reviewContext).not.toBe(ctx1);
    expect(store.value).toBe(t2.refresh_token);
  });

  it("signs out on the hub with the stored refresh token and forgets it", async () => {
    const store = memoryStore();
    const logout = vi.fn(async () => undefined);
    const s = new Session({ brand: "talyon", store, lock: mutex(), refresh: rotatingHub("x").refresh, logout });
    const t = tokens();
    s.accept(t);
    const seen: (unknown | null)[] = [];
    s.subscribe((u) => seen.push(u));
    await s.signOut();
    expect(logout).toHaveBeenCalledWith(t.refresh_token);
    expect(store.value).toBeNull();
    expect(seen).toEqual([null]);
  });
});
