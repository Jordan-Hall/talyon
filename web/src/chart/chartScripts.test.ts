import { describe, expect, it } from "vitest";

import { hubScriptId, readShelf, shelve } from "./chartScripts";
import type { SavedPineChartScript } from "./workspace";

const sc = (id: string): SavedPineChartScript => ({ id, title: id, source: "plot(close)", inputs: {}, enabled: true, overlay: true });

describe("scripts taken off the chart", () => {
  it("keeps their code, newest first, and takes back one that goes on again", () => {
    let extra = shelve({ other: 1 }, [sc("a")], []);
    extra = shelve(extra, [sc("b")], []);
    expect(readShelf(extra).map((s) => s.id)).toEqual(["b", "a"]);
    expect(readShelf(shelve(extra, [], [sc("a")])).map((s) => s.id)).toEqual(["b"]);
    expect(extra.other).toBe(1);
  });
  it("changes nothing when nothing moved, and ignores what it cannot read", () => {
    const extra = { pine_off: [{ id: "x" }, 4, sc("a")] };
    expect(readShelf(extra).map((s) => s.id)).toEqual(["a"]);
    expect(shelve({ k: 1 }, [], [sc("z")])).toEqual({ k: 1 });
  });
  it("tells an installed script from the member's own", () => {
    expect([hubScriptId("hub-12"), hubScriptId("hub-x"), hubScriptId("pine-a")]).toEqual([12, null, null]);
  });
});
