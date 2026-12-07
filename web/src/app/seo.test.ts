import { describe, expect, it } from "vitest";
import { resolveRouteSeo } from "./seo";

describe("resolveRouteSeo", () => {
  it("marks apex public pages indexable with rich descriptions and canonical paths", () => {
    const home = resolveRouteSeo({ page: "home" }, "Talyon", "talyon.example");
    expect(home.indexable).toBe(true);
    expect(home.canonicalPath).toBe("/");
    expect(home.title).toContain("Talyon");
    expect(home.description).toContain("Talyon");
    expect(home.description).not.toContain("Pine Script");

    const app = resolveRouteSeo({ page: "app" }, "Talyon", "talyon.example");
    expect(app.indexable).toBe(true);
    expect(app.canonicalPath).toBe("/app");

    const terms = resolveRouteSeo({ page: "terms" }, "Talyon", "talyon.example");
    expect(terms.indexable).toBe(true);
    expect(terms.canonicalPath).toBe("/terms");
  });

  it("sets noindex on live trading app subdomain, monitoring subdomain, and private routes", () => {
    const liveHome = resolveRouteSeo({ page: "home" }, "Talyon", "live.talyon.example");
    expect(liveHome.indexable).toBe(false);

    const monitor = resolveRouteSeo({ page: "monitor" }, "Talyon", "monitoring.talyon.example");
    expect(monitor.indexable).toBe(false);

    const chart = resolveRouteSeo({ page: "chart" }, "Talyon", "talyon.example");
    expect(chart.indexable).toBe(false);
  });

  it("marks training subdomain and public /training/tools pages indexable", () => {
    const trainHome = resolveRouteSeo({ page: "home" }, "Talyon", "training.talyon.example");
    expect(trainHome.indexable).toBe(true);
    expect(trainHome.title).toContain("Training");

    const tools = resolveRouteSeo({ page: "training", tab: "tools" }, "Talyon", "talyon.example");
    expect(tools.indexable).toBe(true);
    expect(tools.canonicalPath).toBe("/training/tools");
  });
});
