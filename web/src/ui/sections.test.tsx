import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { greeting } from "../pages/home";
import { away, countdownWords, currencies, moneyWords, NewsCard, upcomingHigh, type NewsEvent } from "./sections";

afterEach(cleanup);

describe("section words", () => {
  it("counts down in days, then a clock, then live", () => {
    const hour = 3_600_000;
    expect(countdownWords(52 * hour + 5_000, hour)).toBe("Starts in 2 d 4 h");
    expect(countdownWords((3 * 3600 + 12 * 60 + 9) * 1000, hour)).toBe("Starts in 03:12:09");
    expect(countdownWords(-10 * 60_000, hour)).toBe("Live now");
    expect(countdownWords(-2 * hour, hour)).toBe("Ended");
  });

  it("writes money with a sign and an arrow, a true minus, and nothing on zero", () => {
    expect(moneyWords(24.5, "GBP")).toBe("▲ +£24.50");
    expect(moneyWords(-2.13, "CHF")).toBe("▼ −2.13 CHF");
    expect(moneyWords(0, "USD")).toBe("$0.00");
    expect(moneyWords(-2.13)).toBe("▼ −2.13");
    expect(moneyWords(0)).toBe("0.00");
  });

  it("greets by the hour", () => {
    expect(greeting(6)).toBe("Good morning");
    expect(greeting(13)).toBe("Good afternoon");
    expect(greeting(23)).toBe("Good evening");
  });

  it("says how far away a release is", () => {
    expect(away(30_000)).toBe("in 1m");
    expect(away(3 * 3_600_000)).toBe("in 3h");
    expect(away(50 * 3_600_000)).toBe("in 2d");
  });
});

const now = Date.now();
const events: NewsEvent[] = [
  { name: "CPI", currency: "USD", importance: "High", startsAtMs: now + 7_200_000 },
  { name: "PMI", currency: "EUR", importance: "Medium", startsAtMs: now + 60_000 },
  { name: "GDP", currency: "gbp", importance: "high", startsAtMs: now + 600_000 },
  { name: "NFP", currency: "USD", importance: "High", startsAtMs: now - 60_000 },
];

describe("market news", () => {
  it("keeps high-impact releases still to come, nearest first, per currency", () => {
    const high = upcomingHigh(events, "All", now, 10);
    expect(high.map((e) => e.name)).toEqual(["GDP", "CPI"]);
    expect(currencies(high)).toEqual(["All", "GBP", "USD"]);
    expect(upcomingHigh(events, "USD", now, 10).map((e) => e.name)).toEqual(["CPI"]);
  });

  it("filters by the currency chip", () => {
    render(<NewsCard events={events} />);
    expect(screen.getByText("GDP")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "USD" }));
    expect(screen.queryByText("GDP")).toBeNull();
    expect(screen.getByText("CPI")).toBeTruthy();
    expect(screen.getByRole("button", { name: "USD" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("says what will be there when the hub has no calendar yet, and shows no sample data", () => {
    render(<NewsCard events={null} />);
    expect(screen.getByText("Unavailable")).toBeTruthy();
    expect(screen.queryByRole("listitem")).toBeNull();
  });
});
