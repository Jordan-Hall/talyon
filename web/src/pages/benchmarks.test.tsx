import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("../site/SitePage", () => ({ SitePage: ({ children }: { children: React.ReactNode }) => <div>{children}</div> }));
vi.mock("../app/context", () => ({ useApp: () => ({ brand: { id: "talyon", name: "Talyon", accent: "#000000", logo_url: null, registration: "open" } }) }));
import { BenchmarksPage } from "./benchmarks";

describe("benchmarks correction", () => {
  it("says no model has a proven edge and claims no first place", () => {
    const { container } = render(<BenchmarksPage />);
    expect(screen.getByText(/has a proven trading edge/)).toBeTruthy();
    expect(screen.getAllByRole("table")).toHaveLength(2);
    expect(container.textContent).not.toMatch(/#1|14\.62|zero.leakage|beats/i);
  });
});
