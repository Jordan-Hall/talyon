import { currentNavigationPath } from "./navigation-path";
import { rememberReturn, takeReturn } from "./return-to";
import { siteOf } from "../api/types";
import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";

import { AccountPage } from "../pages/account";
import { SecurityPage } from "../pages/security";
import { ProfilePage } from "../pages/profile";
import { LicencesPage } from "../pages/licences";
import { AffiliatesPage } from "../pages/affiliates";
import { PartnersPage } from "../pages/partners";
import { TermsPage } from "../pages/terms";
import { DisclaimerGate } from "../legal/DisclaimerGate";
import {
  CreateAccountPage,
  ResetPasswordPage,
  SignInPage,
  WelcomePage,
} from "../pages/auth";
import { GetAppPage } from "../pages/getApp";
import { EventPage, EventsPage, MyRsvpsPage, PlacePage } from "../pages/events";
import { HistoryPage } from "../pages/history";
import { HomePage } from "../pages/home";
import { LandingPage } from "../pages/landing";
import { PublicFrame } from "../site/PublicFrame";
import { TrainingLanding } from "../site/TrainingLanding";
import {
  JournalEntryPage,
  JournalSettingsPage,
  LogTradePage,
  SharedJournalPage,
} from "../pages/journal";
import { LiveCallPage, LiveCallsPage } from "../pages/liveCalls";
import { MyProfilePage, TraderPage, TradersPage } from "../pages/traders";
import { SettingsPage } from "../pages/settings";
import { ChannelPage, SignalsPage } from "../pages/signals";
import { Icon } from "../ui/sections";
import { Loading, Page } from "../ui/ui";
import { useApp } from "./context";
import { PRIMARY, destinationLabel, destinationOf, menuFor, type Destination } from "./navigation";
import { Link, navigate, parseRoute, usePath, type Route } from "./router";
import { applyRouteSeo } from "./seo";
import { DarkContext, useTheme, type ThemeChoice } from "./theme";
import { PALETTE_LABEL, applyPalette, usePalette, type PaletteChoice } from "./palette";
import { parsePopoutParams } from "../chart/popout";

// The chart library is most of the download; only the chart page loads it.
const ChartPage = lazy(() =>
  import("../pages/chart").then((m) => ({ default: m.ChartPage })),
);
const ChartPopoutPage = lazy(() =>
  import("../pages/chartPopout").then((m) => ({ default: m.ChartPopoutPage })),
);
const MarketsPage = lazy(() =>
  import("../pages/markets").then((m) => ({ default: m.MarketsPage })),
);
const TradingPage = lazy(() =>
  import("../pages/trading").then((m) => ({ default: m.TradingPage })),
);
const LocalTradingPage = lazy(() => import('../pages/trading-local').then(m => ({default: m.LocalTradingPage})));
const CrmPage = lazy(() =>
  import("../pages/crm").then((m) => ({ default: m.CrmPage })),
);
const MonitorPage = lazy(() =>
  import("../pages/monitor").then((m) => ({ default: m.MonitorPage })),
);
const SharedChartsPage = lazy(() =>
  import("../pages/markup").then((m) => ({ default: m.SharedChartsPage })),
);
const ScriptsPage = lazy(() =>
  import("../pages/markup").then((m) => ({ default: m.ScriptsPage })),
);
const TrainingPage = lazy(() =>
  import("../pages/training").then((m) => ({ default: m.TrainingPage })),
);
const AiDeskPage = lazy(() =>
  import("../pages/ai-desk").then((m) => ({ default: m.AiDeskPage })),
);
const PaperPage = lazy(() =>
  import("../pages/paper").then((m) => ({ default: m.PaperPage })),
);

/** Pages that need a signed-in member. */
const MEMBERS_ONLY = new Set<Route["page"]>([
  "welcome",
  "signals",
  "channel",
  "markets",
  "account",
  "security",
  "profile",
  "trading",
  "local-trading",
  "ai",
  "crm",
  "monitor",
  "shared-charts",
  "scripts",
  "history",
  "settings",
  "journal-new",
  "journal-settings",
  "journal-entry",
  "shared-journal",
  "live-calls",
  "live-call",
  "events",
  "my-rsvps",
  "event",
  "place",
  "traders",
  "trader",
  "my-profile",
]);
/** Pages a signed-in member has no use for. */
const SIGNED_OUT_ONLY = new Set<Route["page"]>([
  "sign-in",
  "create-account",
  "reset-password",
]);

function Redirect({ to, from }: { to: string; from?: string }) {
  useEffect(() => {
    if (from) rememberReturn(from);
    navigate(to, true);
  }, [to, from]);
  return null;
}

function Content({ route, appearance }: { route: Route; appearance: ReactNode }) {
  const { user, restoring } = useApp();
  if (restoring) return <Loading what="your account" />;
  // An address that moved (/channels, /journal, /positions, /settings): on to its new place.
  if (route.page === "redirect") return <Redirect to={route.to} />;
  // Home shows the member dashboard when signed in (or Monitor on monitoring.* subdomain),
  // or the public all-in-one platform & apps showcase when signed out.
  if (route.page === "home") {
    const host =
      typeof window !== "undefined" ? window.location.hostname.toLowerCase() : "";
    if (host.startsWith("training.")) {
      if (!user) return <TrainingLanding />;
      return (
        <Suspense fallback={<Loading what="training platform" />}>
          <TrainingPage initialTab="curriculum" />
        </Suspense>
      );
    }
    if (user && host.startsWith("monitoring.")) {
      return (
        <Suspense fallback={<Loading what="platform monitoring" />}>
          <MonitorPage />
        </Suspense>
      );
    }
    return user ? <HomePage /> : <LandingPage />;
  }
  if (route.page === "training" && route.tab === "curriculum" && !route.slug && !user) return <TrainingLanding />;
  if (MEMBERS_ONLY.has(route.page) && !user) return <Redirect to="/sign-in" from={currentNavigationPath(window.location)} />;
  if (SIGNED_OUT_ONLY.has(route.page) && user) return <Redirect to="/" />;
  // A one-time password from staff opens nothing until it is replaced.
  if (user?.must_change_password && route.page !== "security") return <Redirect to="/account/security" />;
  return <MemberContent route={route} appearance={appearance} />;
}

function MemberContent({ route, appearance }: { route: Route; appearance: ReactNode }) {
  switch (route.page) {
    case "redirect":
      return <Redirect to={route.to} />;
    case "sign-in":
      return <SignInPage />;
    case "welcome":
      return <WelcomePage />;
    case "create-account":
      return <CreateAccountPage />;
    case "reset-password":
      return <ResetPasswordPage />;
    case "signals":
      return (
        <SignalsPage
          view={route.view}
          settings={
            <Suspense fallback={<Loading what="your channel settings" />}>
              <TradingPage initialTab="Signals" embedded />
            </Suspense>
          }
        />
      );
    case "history":
      return (
        <HistoryPage
          view={route.view}
          account={
            <Suspense fallback={<Loading what="your account history" />}>
              <TradingPage initialTab="History" embedded />
            </Suspense>
          }
        />
      );
    case "settings":
      return <SettingsPage appearance={appearance} />;
    case "channel":
      return <ChannelPage id={route.id} />;
    case "chart":
      return (
        <Suspense fallback={<Loading what="the chart" />}>
          <ChartPage />
        </Suspense>
      );
    case "markets":
      return (
        <Suspense fallback={<Loading what="markets" />}>
          <MarketsPage />
        </Suspense>
      );
    case "app":
      return <GetAppPage />;
    case "account":
      return <AccountPage />;
    case "security":
      return <SecurityPage />;
    case "profile":
      return <ProfilePage />;
    case "licences":
      return <LicencesPage />;
    case "terms":
      return <TermsPage />;
    case "partners":
      return <PartnersPage />;
    case "affiliates":
      return <AffiliatesPage />;
    case "training":
      return (
        <Suspense fallback={<Loading what="training platform" />}>
          <TrainingPage initialTab={route.tab ?? "curriculum"} initialSlug={route.slug} />
        </Suspense>
      );
    case "ai":
      return (
        <Suspense fallback={<Loading what="AI trading desk" />}>
          <AiDeskPage />
        </Suspense>
      );
    case "paper":
      return (
        <Suspense fallback={<Loading what="paper practice desk" />}>
          <PaperPage />
        </Suspense>
      );
    case "local-trading":
      return <Suspense fallback={<Loading what="your local broker workspace" />}><LocalTradingPage/></Suspense>;
    case "trading":
      return (
        <Suspense fallback={<Loading what="your trades" />}>
          <TradingPage initialTab={route.tab} />
        </Suspense>
      );
    case "crm":
      return (
        <Suspense fallback={<Loading what="the CRM" />}>
          <CrmPage />
        </Suspense>
      );
    case "monitor":
      return (
        <Suspense fallback={<Loading what="platform monitoring" />}>
          <MonitorPage />
        </Suspense>
      );
    case "shared-charts":
      return (
        <Suspense fallback={<Loading what="shared charts" />}>
          <SharedChartsPage />
        </Suspense>
      );
    case "scripts":
      return (
        <Suspense fallback={<Loading what="chart scripts" />}>
          <ScriptsPage />
        </Suspense>
      );
    case "journal-new":
      return <LogTradePage />;
    case "journal-settings":
      return <JournalSettingsPage />;
    case "journal-entry":
      return <JournalEntryPage id={route.id} />;
    case "shared-journal":
      return <SharedJournalPage id={route.id} />;
    case "live-calls":
      return <LiveCallsPage />;
    case "live-call":
      return <LiveCallPage id={route.id} />;
    case "events":
      return <EventsPage />;
    case "my-rsvps":
      return <MyRsvpsPage />;
    case "event":
      return <EventPage id={route.id} />;
    case "place":
      return <PlacePage id={route.id} />;
    case "traders":
      return <TradersPage />;
    case "trader":
      return <TraderPage id={route.id} />;
    case "my-profile":
      return <MyProfilePage />;
    case "not-found":
      return (
        <Page title="Page not found">
          <p>There is nothing at this address.</p>
          <p>
            <Link to="/">Go to the start</Link>
          </p>
        </Page>
      );
  }
}

/** The header's words for a page that is inside a destination, or outside all of them. */
const WORKSPACE_TITLES: Partial<Record<Route["page"], string>> = {
  "local-trading": "MT5 accounts",
  crm: "Brand administration",
  monitor: "Platform monitoring",
  "shared-charts": "Shared charts",
  scripts: "Chart scripts",
  security: "Sign-in and security",
  profile: "Your details",
  app: "Get the app",
};

/** The staff's own places, shown only to those who may open them. */
const STAFF: { crm: Destination; monitor: Destination } = {
  crm: { label: "CRM", to: "/crm", icon: "channels" },
  monitor: { label: "Monitoring", to: "/monitor", icon: "chart" },
};

/** One entry of the tabs or the menu; `here` is the destination the page belongs to. */
function NavLink({ item, here }: { item: Destination; here: string | null }) {
  return (
    <Link to={item.to} aria-current={item.to === here ? "page" : undefined} className="nav-link">
      <Icon name={item.icon} />
      <span>{item.label}</span>
    </Link>
  );
}

/** A signed-out visitor's header link. */
function PublicLink({ to, current, children }: { to: string; current: boolean; children: ReactNode }) {
  return (
    <Link to={to} aria-current={current ? "page" : undefined} className="nav-link">
      <span>{children}</span>
    </Link>
  );
}

const THEME_LABEL: Record<ThemeChoice, string> = {
  system: "Match device",
  light: "Light",
  dark: "Dark",
};
const MONITOR_CAPABILITIES = new Set([
  "channels.manage",
  "tenants.manage",
  "audit.view_all",
]);
const CRM_CAPABILITIES = new Set([
  "profiles.manage",
  "channels.manage",
  "channels.label",
  "channels.trailing",
  "audit.view_all",
  "users.view",
  "roles.manage",
  "accounts.view",
  "channels.grant",
  "branding.manage",
  "audit.view",
  "tenants.manage",
  "live.manage",
  "events.manage",
  "traders.manage",
]);

function ThemePicker({
  choice,
  onChoice,
}: {
  choice: ThemeChoice;
  onChoice: (c: ThemeChoice) => void;
}) {
  return (
    <label className="inline-field">
      <span>Theme</span>
      <select
        value={choice}
        onChange={(e) =>
          onChoice(
            e.target.value === "light" || e.target.value === "dark"
              ? e.target.value
              : "system",
          )
        }
      >
        {(Object.keys(THEME_LABEL) as ThemeChoice[]).map((c) => (
          <option key={c} value={c}>
            {THEME_LABEL[c]}
          </option>
        ))}
      </select>
    </label>
  );
}

function PalettePicker({
  choice,
  onChoice,
}: {
  choice: PaletteChoice;
  onChoice: (c: PaletteChoice) => void;
}) {
  return (
    <label className="inline-field">
      <span>Colours for profit and loss</span>
      <select
        value={choice}
        onChange={(e) => onChoice(e.target.value === "colourBlind" ? "colourBlind" : "standard")}
      >
        {(Object.keys(PALETTE_LABEL) as PaletteChoice[]).map((c) => (
          <option key={c} value={c}>
            {PALETTE_LABEL[c]}
          </option>
        ))}
      </select>
    </label>
  );
}

export function App() {
  const { hub, brand, user, switches, capabilities, restoring } = useApp();
  const path = usePath();
  const route = parseRoute(path);
  const [choice, setChoice, dark] = useTheme();
  const [palette, setPalette] = usePalette();
  // The chart's colours (and, in the colour-blind palette, the site's profit
  // and loss colours) follow the theme and the member's palette.
  useEffect(() => applyPalette(palette, dark), [palette, dark]);
  // A chart popped out into its own window: the chart alone, no site header.
  const popout =
    route.page === "chart" && !user?.must_change_password
      ? parsePopoutParams(path.includes("?") ? path.slice(path.indexOf("?")) : "")
      : { popout: false };
  const [logoBroken, setLogoBroken] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const handleSignOut = async () => {
    if (signingOut) return;
    setSigningOut(true);
    try {
      await hub.signOut();
      takeReturn();
      navigate("/sign-in", true);
    } finally {
      setSigningOut(false);
      setMenuOpen(false);
    }
  };
  useEffect(() => {
    setMenuOpen(false);
    // A popped-out chart names its own window after what it shows.
    if (!popout.popout) applyRouteSeo(route, siteOf(brand).name);
  }, [path, route, brand, popout.popout]);
  useEffect(() => {
    if (!menuOpen) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setMenuOpen(false);
        document.getElementById("menu-toggle")?.focus();
      }
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [menuOpen]);
  const page = route.page;
  const is = (...pages: Route["page"][]) => pages.includes(page);
  const here = destinationOf(route);
  const menu = menuFor(switches);
  const staff = [
    ...(capabilities.some((c) => CRM_CAPABILITIES.has(c)) ? [STAFF.crm] : []),
    ...(capabilities.some((c) => MONITOR_CAPABILITIES.has(c)) ? [STAFF.monitor] : []),
  ];
  const appearance = (
    <>
      <ThemePicker choice={choice} onChoice={setChoice} />
      <PalettePicker choice={palette} onChoice={setPalette} />
    </>
  );

  // A visitor's pages have their own frame and theme. The chart and the practice desk are the app, and keep its frame.
  if (!user && !restoring && page !== "chart" && page !== "paper") {
    return (
      <PublicFrame route={route}>
        <Content route={route} appearance={null} />
      </PublicFrame>
    );
  }

  if (popout.popout) {
    return (
      <DarkContext.Provider value={dark}>
        <div className="app-shell is-chart-page is-popout">
          <main id="main" tabIndex={-1} className="workspace-wide workspace-trading">
            {restoring ? (
              <Loading what="the chart" />
            ) : (
              <Suspense fallback={<Loading what="the chart" />}>
                <ChartPopoutPage initial={popout} />
              </Suspense>
            )}
          </main>
        </div>
      </DarkContext.Provider>
    );
  }

  return (
    <DarkContext.Provider value={dark}>
      <div
        className={`app-shell ${user ? "is-member" : "is-public"}${page === "chart" ? " is-chart-page" : ""}`}
      >
        <a className="skip" href="#main">
          Skip to content
        </a>
        {!user && (
          <div className="risk-banner" role="note">
            <span>TRADING PLATFORM · CAPITAL AT RISK · NOT FINANCIAL ADVICE</span>
          </div>
        )}
        <header className="top">
          <Link to="/" className="brand">
            {brand.logo_url && !logoBroken ? (
              <img
                src={brand.logo_url}
                alt=""
                width={32}
                height={32}
                onError={() => setLogoBroken(true)}
              />
            ) : (
              <span className="brand-mark" aria-hidden="true">
                {siteOf(brand).name.charAt(0).toUpperCase()}
              </span>
            )}
            <span className="brand-name">{siteOf(brand).name}</span>
          </Link>
          {user && (
            <>
              <button
                id="menu-toggle"
                className="menu-toggle"
                aria-label={menuOpen ? "Close menu" : "Open menu"}
                aria-expanded={menuOpen}
                aria-controls="workspace-navigation"
                onClick={() => setMenuOpen(!menuOpen)}
              >
                <span aria-hidden="true">{menuOpen ? "×" : "☰"}</span>
              </button>
              <div className="workspace-heading">
                <strong>
                  {WORKSPACE_TITLES[page] ?? destinationLabel(route) ?? page.replaceAll("-", " ")}
                </strong>
              </div>
              {/* The one account button, on every screen. */}
              <Link
                className="member-chip"
                to="/account"
                aria-label="Your profile"
              >
                <span className="member-avatar" aria-hidden="true">
                  {(user.name || user.email).charAt(0).toUpperCase()}
                </span>
                <span>{user.name || "Your account"}</span>
              </Link>
            </>
          )}
          {!user && (
            <nav aria-label="Main">
              <PublicLink to="/" current={is("home")}>
                Overview
              </PublicLink>
              <PublicLink to="/chart" current={is("chart")}>
                Live Terminal
              </PublicLink>
              <PublicLink to="/paper" current={is("paper")}>
                Paper Demo
              </PublicLink>
              {siteOf(brand).training && (
                <PublicLink to="/training" current={is("training")}>
                  Training
                </PublicLink>
              )}
              <PublicLink to="/app" current={is("app")}>
                Apps
              </PublicLink>
              <Link
                to="/sign-in"
                aria-current={is("sign-in") ? "page" : undefined}
                className="button primary nav-cta"
              >
                Sign in
              </Link>
            </nav>
          )}
        </header>
        {user && (
          <>
            {/* The five tabs, as on the Android app: a bar along the bottom of a
                narrow screen, the top of the side rail on a wide one. */}
            <nav className="primary-nav" aria-label="Main">
              {PRIMARY.map((item) => (
                <NavLink key={item.to} item={item} here={here} />
              ))}
            </nav>
            {/* Everything else, in one menu of three groups that never repeats a tab. */}
            <aside
              id="workspace-navigation"
              className="app-navigation"
              data-open={menuOpen}
            >
              <nav aria-label="Menu">
                {menu.map(
                  (group) =>
                    group.items.length > 0 && (
                      <div key={group.title} className="nav-section" role="group" aria-label={group.title}>
                        <span className="nav-group" aria-hidden="true">
                          {group.title}
                        </span>
                        {group.items.map((item) => (
                          <NavLink key={item.to} item={item} here={here} />
                        ))}
                      </div>
                    ),
                )}
                {staff.length > 0 && (
                  <div className="nav-section" role="group" aria-label="Staff">
                    <span className="nav-group" aria-hidden="true">
                      Staff
                    </span>
                    {staff.map((item) => (
                      <NavLink key={item.to} item={item} here={here} />
                    ))}
                  </div>
                )}
              </nav>
              <div className="sidebar-bottom">
                <button
                  type="button"
                  className="sidebar-signout"
                  disabled={signingOut}
                  onClick={() => void handleSignOut()}
                >
                  {signingOut ? "Signing out…" : "Sign out"}
                </button>
              </div>
            </aside>
            {menuOpen && (
              <button
                className="nav-backdrop"
                aria-label="Close navigation"
                onClick={() => setMenuOpen(false)}
              />
            )}
          </>
        )}

        {page !== "terms" && <DisclaimerGate brand={siteOf(brand).name} />}
        <main
          id="main"
          tabIndex={-1}
          className={
            (page === "trading" && (route.tab === "Trades" || route.tab === "New order")) || page === "chart"
              ? "workspace-wide workspace-trading"
              : page === "trading" ||
                  page === "local-trading" ||
                  page === "crm" ||
                  page === "monitor" ||
                  page === "home" ||
                  page === "app"
                ? "workspace-wide"
                : "workspace-standard"
          }
        >
          <Content route={route} appearance={appearance} />
        </main>
        {page !== "chart" && (
          <footer className="foot">
            <Link to="/licences">Licences</Link>
            <Link to="/terms">Terms &amp; Privacy</Link>
            {siteOf(brand).partners && <Link to="/partners">White label</Link>}
            {siteOf(brand).partners && <Link to="/affiliates">Partners</Link>}
            {page !== "settings" && appearance}
            <p className="muted small">
              Trading carries a high risk of loss. The software is provided as is, may contain bugs, and is used entirely at your own risk; we accept no liability for any losses. Signals are not financial advice. <Link to="/terms">Read the full disclaimer</Link>.
            </p>
          </footer>
        )}

        {/* A signed-out visitor's bottom bar on a phone (< 780px); a member has the five tabs above. */}
        {!user && (
          <nav className="mobile-tabbar" aria-label="App navigation">
            <Link to="/" className={is("home") ? "mobile-tab is-active" : "mobile-tab"}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5.5v-6.5h-5V21H4a1 1 0 0 1-1-1z" />
              </svg>
              <span>Home</span>
            </Link>
            <Link to="/chart" className={is("chart") ? "mobile-tab is-active" : "mobile-tab"}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M4 19V5M4 19h16M8 15l3-4 3 2 5-6" />
              </svg>
              <span>Chart</span>
            </Link>
            <Link to="/paper" className={is("paper") ? "mobile-tab is-active" : "mobile-tab"}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <rect x="3" y="4" width="18" height="16" rx="2.5" />
                <path d="M7 9h10M7 13h6M7 17h4" />
              </svg>
              <span>Paper</span>
            </Link>
            {siteOf(brand).training && (
            <Link to="/training" className={is("training") ? "mobile-tab is-active" : "mobile-tab"}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M2 9l10-5 10 5-10 5-10-5z" />
                <path d="M6 11v5c0 1.7 2.7 3 6 3s6-1.3 6-3v-5" />
              </svg>
              <span>Learn</span>
            </Link>
            )}
            <Link to="/app" className={is("app") ? "mobile-tab is-active" : "mobile-tab"}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <rect x="6" y="2.5" width="12" height="19" rx="2.5" />
                <path d="M10 18h4" />
              </svg>
              <span>App</span>
            </Link>
          </nav>
        )}
      </div>
    </DarkContext.Provider>
  );
}
