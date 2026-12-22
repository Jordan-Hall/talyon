import { afterEach, describe, expect, it, vi } from "vitest";

import { loadBrand, pageBrand } from "./brand";

const SITE = { id: "tmt", name: `T<M> & "T"`, accent: "#112233", has_logo: false };

function page(content: string | null): void {
  document.head.innerHTML = "";
  if (content === null) return;
  const m = document.createElement("meta");
  m.name = "hub-site";
  m.content = content;
  document.head.append(m);
}

afterEach(() => { page(null); vi.unstubAllGlobals(); });

describe("the brand in the page", () => {
  it("starts without asking the hub", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    page(JSON.stringify(SITE));
    expect(await loadBrand()).toMatchObject({ id: "tmt", name: `T<M> & "T"` });
    expect(fetch).not.toHaveBeenCalled();
  });

  it("asks when the page has none, or one that does not read", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify(SITE)));
    vi.stubGlobal("fetch", fetch);
    for (const c of [null, "", "{", "{}"]) {
      page(c);
      expect(pageBrand()).toBeNull();
      expect((await loadBrand()).id).toBe("tmt");
    }
    expect(fetch).toHaveBeenCalledTimes(4);
  });
});
