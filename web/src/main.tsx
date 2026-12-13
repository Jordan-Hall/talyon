import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { Hub } from "./api/hub";
import { HubError } from "./api/http";
import { App } from "./app/App";
import { AppProvider } from "./app/context";
import { applyBrand, loadBrand } from "./brand/brand";
import "./styles.css";
import "./app/workspace.css";

const root = createRoot(document.getElementById("root") as HTMLElement);

function Unavailable({ message }: { message: string }) {
  return (
    <main className="page unavailable">
      <h1>This site is not available</h1>
      <p>{message}</p>
    </main>
  );
}

async function start(): Promise<void> {
  try {
    const brand = await loadBrand();
    applyBrand(brand);
    // One hub, and so one session, for the life of the page.
    // On the shared platform domain (`brand.site?.shared_login === true`),
    // members of any active brand may sign in and dynamically adopt their brand's theme.
    const hub = new Hub(brand.id, undefined, { allowAnyBrand: brand.site?.shared_login === true });
    root.render(
      <StrictMode>
        <AppProvider hub={hub} brand={brand}>
          <App />
        </AppProvider>
      </StrictMode>,
    );
  } catch (e) {
    const message =
      e instanceof HubError && e.status === 404
        ? "No brand is set up for this address."
        : "We could not reach the server. Check your connection and reload the page.";
    root.render(<Unavailable message={message} />);
  }
}

void start();
