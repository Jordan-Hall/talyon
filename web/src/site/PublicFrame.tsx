// The header and footer around every signed-out page except the chart and the
// practice desk, which are the app itself and keep the app's own frame.

import "./site.css";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link, type Route } from "../app/router";
import { DarkContext, useSiteTheme, type ThemeChoice } from "../app/theme";
import { isHouse, TalyonMark } from "../brand/house";
import { DisclaimerGate } from "../legal/DisclaimerGate";

/** Pages that lay themselves out edge to edge; the rest get a margin. */
const FULL = new Set<Route["page"]>(["home", "app", "benchmarks", "partners", "affiliates", "sign-in", "create-account", "reset-password"]);

export function PublicFrame({ route, children }: { route: Route; children: ReactNode }) {
  const { brand } = useApp();
  const site = siteOf(brand);
  const [theme, setTheme, dark] = useSiteTheme();
  const [logoBroken, setLogoBroken] = useState(false);
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLButtonElement>(null);
  useEffect(() => setOpen(false), [route.page]);
  useEffect(() => {
    if (!open) return;
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      menu.current?.focus();
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [open]);
  const full = FULL.has(route.page) || (route.page === "training" && route.tab === "curriculum" && !route.slug);
  const link = (to: string, page: Route["page"], label: string) => (
    <Link to={to} aria-current={route.page === page ? "page" : undefined} onClick={() => setOpen(false)}>
      {label}
    </Link>
  );
  return (
    <DarkContext.Provider value={dark}>
      {/* Outside the frame: it is fixed to the window, and the frame is a container. */}
      <div className="st-tokens" data-dark={dark}>{route.page !== "terms" && <DisclaimerGate brand={site.name} />}</div>
      <div className={site.partners ? "st st-frame" : "st st-frame st-branded"} data-dark={dark}>
        <a className="skip" href="#main">
          Skip to content
        </a>
        <header className="st-head">
          <div className="st-wrap">
            <Link to="/" className="st-brand">
              {isHouse(brand) ? (
                <TalyonMark />
              ) : brand.logo_url && !logoBroken ? (
                <img src={brand.logo_url} alt="" width={36} height={36} onError={() => setLogoBroken(true)} />
              ) : (
                <span className="st-mark" aria-hidden="true">
                  {site.name.charAt(0).toUpperCase()}
                </span>
              )}
              {site.name}
            </Link>
            <nav className="st-nav" id="site-nav" aria-label="Main" data-open={open}>
              {site.training && link("/training", "training", "Training")}
              {isHouse(brand) && link("/benchmarks", "benchmarks", "AI Benchmarks")}
              {link("/app", "app", "Download")}
              {site.partners && link("/partners", "partners", "For communities")}
              {link("/sign-in", "sign-in", "Sign in")}
            </nav>
            <Link to="/chart" className="st-btn2">
              Open a chart
            </Link>
            <button ref={menu} type="button" className="st-menu" aria-label="Menu" aria-expanded={open} aria-controls="site-nav" onClick={() => setOpen(!open)}>
              <svg width="24" height="24" viewBox="0 0 24 24" aria-hidden="true" stroke="currentColor" strokeWidth="2">
                <path d={open ? "M5 5l14 14M19 5L5 19" : "M3 7h18M3 17h18"} />
              </svg>
            </button>
          </div>
        </header>
        <main id="main" tabIndex={-1} className="st-main">
          {full ? children : <div className="st-plain">{children}</div>}
        </main>
        <footer className="st-foot">
          <div className="st-wrap">
            <nav aria-label="Footer">
              {isHouse(brand) && <TalyonMark />}
              <div>
                <h2>Product</h2>
                <Link to="/chart">Charts</Link>
                <Link to="/paper">Practice account</Link>
                {isHouse(brand) && <Link to="/benchmarks">AI Benchmarks</Link>}
                <Link to="/app">Download</Link>
              </div>
              {site.training && (
                <div>
                  <h2>Learn</h2>
                  <Link to="/training">Training</Link>
                  <Link to="/training/tools">Free tools</Link>
                </div>
              )}
              {site.partners && (
                <div>
                  <h2>Business</h2>
                  <Link to="/partners">Plans for communities</Link>
                  <Link to="/affiliates">Earn commission</Link>
                </div>
              )}
              <div>
                <h2>Legal</h2>
                <Link to="/terms">Terms and privacy</Link>
                <Link to="/licences">Licences</Link>
              </div>
            </nav>
            <div className="st-foot-end">
              <p>
                <strong>Trading is risky. You can lose all the money in your account.</strong> Only use money you can afford to
                lose. {site.name} is software, not financial advice. Rules check orders placed through {site.name}, not trades
                you place in another app, and they can’t promise a profit or cap a loss.{" "}
                <Link to="/terms">Read the full disclaimer</Link>.
              </p>
              <label className="st-theme">
                Theme
                <select value={theme} onChange={(e) => setTheme(e.target.value as ThemeChoice)}>
                  <option value="system">Same as my device</option>
                  <option value="light">Light</option>
                  <option value="dark">Dark</option>
                </select>
              </label>
            </div>
          </div>
        </footer>
      </div>
    </DarkContext.Provider>
  );
}
