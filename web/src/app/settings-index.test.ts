import { afterEach, expect, it, vi } from "vitest";

import { PLACES, placesFor, searchFor } from "./navigation";
import { SETTINGS, SETTING_SCREENS, findSettings, settingOnPage, showSetting } from "./settings-index";

const mine = placesFor({ switches: null, capabilities: [] });
afterEach(() => { document.body.innerHTML = ""; vi.useRealTimers(); });

it("finds a setting by its name or by another word for it", () => {
  expect(findSettings("trailing", mine)[0]).toMatchObject({ label: "Trailing stop", to: "/rules/management", where: "Trade management" });
  expect(findSettings("2fa", mine)[0]).toMatchObject({ label: "Two-step sign-in", to: "/account/security" });
  expect(findSettings("colour blind", mine)[0]!.to).toBe("/settings/appearance");
  expect(findSettings("  ", mine)).toEqual([]);
  expect(findSettings("zzz", mine)).toEqual([]);
});

it("lists only settings on pages that exist", () => {
  const pages = PLACES.flatMap((p) => p.views.map((v) => v.to));
  for (const s of SETTINGS) expect(pages, s.label).toContain(s.to);
  for (const to of SETTING_SCREENS) expect(pages).toContain(to);
});

it("offers settings in the main search too", () => {
  expect(searchFor("breakeven", mine, []).some((f) => f.label === "Auto breakeven" && f.setting === "Auto breakeven")).toBe(true);
});

it("finds the setting on its page and opens the part it is folded into", () => {
  vi.useFakeTimers();
  document.body.innerHTML = `<h2>Theme</h2><main id="main"><p>Theme words</p><details><summary>More</summary><label>Theme <select></select></label></details></main>`;
  expect(settingOnPage("Your computers’ AI")).toBeNull();
  showSetting("Theme");
  vi.advanceTimersByTime(100);
  expect(document.querySelector("details")!.open).toBe(true);
  expect(document.querySelector("label")!.className).toBe("setting-found");
  vi.advanceTimersByTime(3000);
  expect(document.querySelector("label")!.className).toBe("");
});
