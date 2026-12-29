import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("../site/SitePage", () => ({ SitePage: ({ children }: { children: React.ReactNode }) => <div>{children}</div> }));
vi.mock("../app/context", () => ({ useApp: () => ({ brand: { id: "talyon", name: "Talyon", accent: "#000000", logo_url: null, registration: "open" } }) }));
import { BenchmarksPage } from "./benchmarks";

describe("Talyon-TradeBench v1.3 page", () => {
  it("renders the v1.3 interactive multi-track benchmark page", () => {
    render(<BenchmarksPage />);
    expect(screen.getByRole("heading", { name: /Talyon-TradeBench v1\.3/i })).toBeTruthy();
    expect(screen.getByText(/6 strictly separated tracks/i)).toBeTruthy();
  });
});
