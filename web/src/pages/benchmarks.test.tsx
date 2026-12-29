import fs from "node:fs";
import path from "node:path";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("../site/SitePage", () => ({ SitePage: ({ children }: { children: React.ReactNode }) => <div>{children}</div> }));
vi.mock("../app/context", () => ({ useApp: () => ({ brand: { id: "talyon", name: "Talyon", accent: "#000000", logo_url: null, registration: "open" } }) }));
import { BenchmarksPage } from "./benchmarks";
import { classifyFamily } from "./benchmarksCharts";

const PUBLIC_JSON = JSON.parse(
  fs.readFileSync(path.resolve(__dirname, "../../public/benchmarks/tradebench_public.json"), "utf8"),
);

describe("Talyon-TradeBench v1.4 page", () => {
  it("renders the v1.4 interactive multi-track benchmark page with live JSON data, regimes, and Hansen SPA", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, json: async () => PUBLIC_JSON })));
    render(<BenchmarksPage />);
    expect(screen.getByRole("heading", { level: 1, name: /Talyon-TradeBench v1\.4/i })).toBeTruthy();
    expect(screen.getByText(/Hansen SPA p/i)).toBeTruthy();

    // Switch to Track 3D tab and verify live Avg R:R + Causal 4-Regime card render from JSON
    const t3dTab = screen.getByRole("tab", { name: /600 Blind \(T3D\)/i });
    fireEvent.click(t3dTab);
    await waitFor(() => {
      expect(screen.getByText(/Track 3D — 600 Blind Entries/i)).toBeTruthy();
      expect(screen.getByText(/Causal 4-Regime Performance Breakdown/i)).toBeTruthy();
      expect(screen.getAllByText(/1\.57:1/).length).toBeGreaterThanOrEqual(2);
    });
    vi.unstubAllGlobals();
  });

  it("classifies Anthropic Claude, Google Gemini, Talyon, Open Local, and Baselines accurately", () => {
    expect(classifyFamily("Anthropic Claude Opus 5.6 (6-Yr Blind)", "cloud_llm")).toBe("claude");
    expect(classifyFamily("Google Gemini Helium", "cloud_llm")).toBe("gemini");
    expect(classifyFamily("Talyon Edge v9.2 (pre-2024 weights)", "talyon_edge")).toBe("talyon");
    expect(classifyFamily("Qwen3 4B (Local Open-Weight)", "local_llm")).toBe("open");
    expect(classifyFamily("Baseline: Always BUY (Buy & Hold)", "baseline")).toBe("baseline");
  });
});
