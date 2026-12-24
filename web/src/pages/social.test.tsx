import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { AppProvider } from "../app/context";
import { rememberReturn } from "../app/return-to";
import { SignInPage } from "./auth";
import { ConnectedAccounts, leave } from "./social";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  sessionStorage.clear();
  window.history.replaceState(null, "", "/");
});

const brand = (social?: string[]) =>
  ({ id: "talyon", name: "Talyon", registration: "closed", site: { name: "Talyon", app: "talyon", package: null, package_files: null, social } }) as unknown as Brand;

function show(page: ReactNode, offered?: string[]) {
  const hub = new Hub("talyon");
  vi.spyOn(hub, "exchangeSso").mockResolvedValue(false);
  const open = () =>
    render(
      <StrictMode>
        <AppProvider hub={hub} brand={brand(offered)}>
          {page}
        </AppProvider>
      </StrictMode>,
    );
  return { hub, open };
}

it("shows only the providers the site offers", () => {
  show(<SignInPage />).open();
  expect(screen.queryByRole("button", { name: /Continue with/ })).toBeNull();
  cleanup();
  show(<SignInPage />, ["google", "x"]).open();
  expect(screen.getAllByRole("button", { name: /Continue with/ }).map((b) => b.textContent)).toEqual(["Continue with Google", "Continue with X"]);
});

it("goes to the provider, and says so when it cannot", async () => {
  const { hub, open } = show(<SignInPage />, ["google"]);
  const to = vi.spyOn(leave, "to").mockImplementation(() => {});
  const start = vi.spyOn(hub, "socialStart").mockRejectedValueOnce(new Error("too many attempts; wait and try again")).mockResolvedValue("https://accounts.google.com/x");
  open();
  fireEvent.click(screen.getByRole("button", { name: "Continue with Google" }));
  expect(await screen.findByText(/too many attempts/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Continue with Google" }));
  await vi.waitFor(() => expect(to).toHaveBeenCalledWith("https://accounts.google.com/x"));
  expect(start).toHaveBeenCalledTimes(2);
});

it("finishes once on the way back and opens the page first asked for", async () => {
  window.history.replaceState(null, "", "/sign-in?social=done");
  rememberReturn("/signals");
  const { hub, open } = show(<SignInPage />, ["google"]);
  const finish = vi.spyOn(hub, "socialFinish").mockResolvedValue({ kind: "signed-in" } as never);
  open();
  await vi.waitFor(() => expect(window.location.pathname).toBe("/signals"));
  expect(finish).toHaveBeenCalledTimes(1);
});

it("still asks for the second step", async () => {
  window.history.replaceState(null, "", "/sign-in?social=done");
  const { hub, open } = show(<SignInPage />, ["google"]);
  vi.spyOn(hub, "socialFinish").mockResolvedValue({ kind: "second-step", challenge: { mfa_token: "t", methods: ["totp"] } } as never);
  open();
  expect(await screen.findByRole("heading", { name: "Confirm it is you" })).toBeTruthy();
  expect(screen.getByText("One more step to sign in.")).toBeTruthy();
});

it("says when it did not go through, and leaves the password there", async () => {
  window.history.replaceState(null, "", "/sign-in?social=failed");
  show(<SignInPage />, ["google"]).open();
  expect(screen.getByText(/didn’t go through/)).toBeTruthy();
  expect(window.location.search).toBe("");
  expect(screen.getByLabelText("Password")).toBeTruthy();
});

it("connects and disconnects with the password", async () => {
  const { hub, open } = show(<ConnectedAccounts />);
  const to = vi.spyOn(leave, "to").mockImplementation(() => {});
  const call = vi.spyOn(hub, "call").mockImplementation(((path: string) =>
    Promise.resolve(
      path === "/v1/me/social"
        ? { offered: ["google"], connected: [{ provider: "x", label: "@ann", created_ms: 1, last_used_ms: null }] }
        : path.endsWith("/start")
          ? { url: "https://accounts.google.com/x" }
          : { capabilities: [] },
    )) as never);
  open();
  fireEvent.click(await screen.findByRole("button", { name: "Connect Google" }));
  fireEvent.change(screen.getByLabelText("Your password, to connect Google"), { target: { value: "three words here" } });
  fireEvent.click(screen.getByRole("button", { name: "Continue to Google" }));
  await vi.waitFor(() => expect(to).toHaveBeenCalledWith("https://accounts.google.com/x"));
  // One switched off since can still be taken off.
  expect(screen.getByText("@ann")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Disconnect X" }));
  fireEvent.change(screen.getByLabelText("Your password, to disconnect X"), { target: { value: "three words here" } });
  fireEvent.click(screen.getAllByRole("button", { name: "Disconnect X" }).at(-1)!);
  expect(await screen.findByText("X is disconnected.")).toBeTruthy();
  expect(call).toHaveBeenCalledWith("/v1/me/social/x/disconnect", expect.anything(), { method: "POST", body: { password: "three words here" } });
});
