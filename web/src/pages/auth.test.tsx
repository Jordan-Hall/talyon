import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { AppProvider } from "../app/context";
import { rememberReturn, takeReturn } from "../app/return-to";
import { CreateAccountPage, SignInPage } from "./auth";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  sessionStorage.clear();
});

const brand = {
  id: "talyon",
  name: "Talyon",
  color: "#D9A441",
  registration: "open",
  site: { name: "Field Guide", landing: true, training: false, partners: true, package: null },
} as unknown as Brand;

function show(page: ReactNode) {
  const hub = new Hub(brand.id);
  render(
    <AppProvider hub={hub} brand={brand}>
      {page}
    </AppProvider>,
  );
  return hub;
}
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

it("says what is wrong with each box and sends nothing until it is right", async () => {
  const hub = show(<CreateAccountPage />);
  const create = vi.spyOn(hub, "createAccount").mockResolvedValue();
  const button = screen.getByRole("button", { name: "Create account" });
  type("Email", "ann@");
  type("Password", "short");
  fireEvent.click(button);
  expect(screen.getByText("Enter your name.")).toBeTruthy();
  expect(screen.getByText(/full email address/)).toBeTruthy();
  expect(screen.getByText("5 more characters needed.")).toBeTruthy();
  expect(create).not.toHaveBeenCalled();
  type("Your name", "Ann");
  type("Email", "ann@example.com");
  type("Password", "three words here");
  fireEvent.click(button);
  await vi.waitFor(() => expect(create).toHaveBeenCalledWith("Ann", "ann@example.com", "three words here"));
  await vi.waitFor(() => expect(window.location.pathname).toBe("/welcome"));
});

it("shows the password on request, and returns to the page first asked for", async () => {
  rememberReturn("/signals");
  const hub = show(<SignInPage />);
  vi.spyOn(hub, "signIn").mockResolvedValue({ kind: "signed-in" } as never);
  type("Email", "ann@example.com");
  type("Password", "three words here");
  fireEvent.click(screen.getByRole("button", { name: "Show password" }));
  expect((screen.getByLabelText("Password") as HTMLInputElement).type).toBe("text");
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  await vi.waitFor(() => expect(window.location.pathname).toBe("/signals"));
});

it("never returns to another site", () => {
  rememberReturn("//evil.example");
  expect(takeReturn()).toBe("/");
});
