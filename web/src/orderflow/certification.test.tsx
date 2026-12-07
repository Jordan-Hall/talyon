import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CertificationForm } from "./Certification";
import { decodeMessage } from "./frames";
import { refusalWords } from "./words";

afterEach(cleanup);

const QUESTIONS = [
  { key: "registered", question: "Are you registered with a regulator?" },
  { key: "for_business", question: "Will you use this data for a business?" },
];

function hub(status: "non_professional" | "professional") {
  return vi.fn(async (path: string, _d: unknown, opts?: { method?: string; body?: unknown }) => {
    expect(path).toBe("/v1/me/orderflow/certification");
    if (opts?.method === "PUT") return { certification: { status, version: 1, certified_ms: 5 } };
    return { version: 1, questions: QUESTIONS, certification: null };
  });
}

it("reads the gold refusal and words it plainly", () => {
  expect(decodeMessage({ type: "orderflow_refused", sym: "XAUUSD", reason: "certify" })).toMatchObject({ reason: "certify" });
  expect(refusalWords("certify")).toBe("Your brand pays the exchange for this data for members who use it privately. Answer these to confirm that is you.");
});

it("asks each question and saves the answers; all no turns gold on", async () => {
  const call = hub("non_professional");
  const done = vi.fn();
  render(<CertificationForm call={call as never} onCertified={done} />);
  expect(await screen.findByText("Are you registered with a regulator?")).toBeTruthy();
  const save = screen.getByRole("button", { name: "Save my answers" }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  for (const no of screen.getAllByLabelText("No")) fireEvent.click(no);
  expect(save.disabled).toBe(false);
  fireEvent.click(save);
  await vi.waitFor(() => expect(done).toHaveBeenCalledOnce());
  expect(call.mock.calls[1]![2]).toEqual({ method: "PUT", body: { answers: { registered: false, for_business: false } } });
});

it("explains when the answers make the member professional", async () => {
  const done = vi.fn();
  render(<CertificationForm call={hub("professional") as never} onCertified={done} />);
  await screen.findByText("Will you use this data for a business?");
  const [noFirst, yesFirst] = [screen.getAllByLabelText("No")[0]!, screen.getAllByLabelText("Yes")[1]!];
  fireEvent.click(noFirst);
  fireEvent.click(yesFirst);
  fireEvent.click(screen.getByRole("button", { name: "Save my answers" }));
  expect((await screen.findByRole("alert")).textContent).toMatch(/professional user/);
  expect(done).not.toHaveBeenCalled();
});
