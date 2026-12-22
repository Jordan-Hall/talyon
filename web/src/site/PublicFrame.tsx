// The header and footer around every signed-out page except the chart and the
// practice desk, which are the app itself and keep the app's own frame.

import "./site.css";
import { useState, type ReactNode } from "react";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link, type Route } from "../app/router";
import { DarkContext, useSiteTheme, type ThemeChoice } from "../app/theme";
import { DisclaimerGate } from "../legal/DisclaimerGate";

const TONE: Partial<Record<Route["page"], string>> = { app: "note", partners: "raised", affiliates: "wall" };
/** Pages that lay themselves out edge to edge; the rest get a margin. */
const FULL = new Set<Route["page"]>(["home", "app", "partners", "affiliates", "sign-in", "create-account", "reset-password"]);

export function PublicFrame({ route, children }: { route: Route; children: ReactNode }) {
  const { brand } = useApp();
  const site = siteOf(brand);
  const [theme, setTheme, dark] = useSiteTheme();
  const [logoBroken, setLogoBroken] = useState(false);
  const trainingHost = window.location.hostname.toLowerCase().startsWith("training.");
  const tone = route.page === "home" && !trainingHost ? "wall" : TONE[route.page];
  const full = FULL.has(route.page) || (route.page === "training" && route.tab === "curriculum" && !route.slug);
  const link = (to: string, page: Route["page"], label: string) => (
    <Link to={to} aria-current={route.page === page ? "page" : undefined}>
      {label}
    </Link>
  );
  return (
    <DarkContext.Provider value={dark}>
      {/* Outside the frame: it is fixed to the window, and the frame is a container. */}
      <div className="st-tokens" data-dark={dark}>{route.page !== "terms" && <DisclaimerGate brand={brand.name} />}</div>
      <div className="st st-frame" data-dark={dark}>
        <a className="skip" href="#main">
          Skip to content
        </a>
        <header className="st-head" data-tone={tone}>
          <div className="st-wrap">
            <Link to="/" className="st-brand">
              {brand.logo_url && !logoBroken ? (
                <img src={brand.logo_url} alt="" width={38} height={38} onError={() => setLogoBroken(true)} />
              ) : (
                <span className="st-mark" aria-hidden="true">
                  {site.name.charAt(0).toUpperCase()}
                </span>
              )}
              {site.name}
            </Link>
            <nav className="st-nav" aria-label="Main">
              {site.training && link("/training", "training", "Training")}
              {link("/app", "app", "Apps")}
              {site.partners && link("/partners", "partners", "White label")}
              {link("/sign-in", "sign-in", "Sign in")}
            </nav>
          </div>
        </header>
        <main id="main" tabIndex={-1} className="st-main">
          {full ? children : <div className="st-plain">{children}</div>}
        </main>
        <footer className="st-foot">
          <div className="st-wrap">
            <p>
              <strong>Trading can lose you money, quickly.</strong> With CFDs, forex, metals, indices and crypto you can
              lose everything in the account. Only use money you can afford to lose. {site.name} is software. It does not
              give financial advice, and your rules cannot promise a profit or cap a loss. They only check orders placed
              through {site.name}. <Link to="/terms">Read the full disclaimer</Link>.
            </p>
            <nav aria-label="Footer">
              {site.training && <Link to="/training">Training</Link>}
              <Link to="/app">Apps</Link>
              {site.partners && <Link to="/partners">White label</Link>}
              {site.partners && <Link to="/affiliates">Earn commission</Link>}
              <Link to="/terms">Terms and privacy</Link>
              <Link to="/licences">Licences</Link>
              <label className="st-theme">
                Theme
                <select value={theme} onChange={(e) => setTheme(e.target.value as ThemeChoice)}>
                  <option value="system">Same as my device</option>
                  <option value="light">Light</option>
                  <option value="dark">Dark</option>
                </select>
              </label>
            </nav>
          </div>
        </footer>
      </div>
    </DarkContext.Provider>
  );
}
