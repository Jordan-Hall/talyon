import { describe, expect, it } from "vitest";
import { apexDomain, brandUrls } from "./urls";

describe("white-label brandUrls", () => {
  it("resolves root and subdomains dynamically for any brand domain", () => {
    expect(apexDomain("talyon.example")).toBe("talyon.example");
    expect(apexDomain("live.talyon.example")).toBe("talyon.example");
    expect(apexDomain("monitoring.talyon.example")).toBe("talyon.example");
    expect(apexDomain("www.acmetrading.com")).toBe("acmetrading.com");
    expect(apexDomain("live.acmetrading.com")).toBe("acmetrading.com");

    const acme = brandUrls("live.acmetrading.com");
    expect(acme.root).toBe("https://acmetrading.com/");
    expect(acme.trading).toBe("https://live.acmetrading.com/");
    expect(acme.training).toBe("https://training.acmetrading.com/");
    expect(acme.monitoring).toBe("https://monitoring.acmetrading.com/");
    expect(acme.telemetry).toBe("https://monitoring.acmetrading.com/telemetry/");
    expect(acme.api).toBe("https://api.acmetrading.com");
  });
});
