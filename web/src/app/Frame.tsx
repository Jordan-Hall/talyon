// The frame around every signed-in page: the bar of places the member picked
// (down the side on a wide screen, along the bottom of a phone), the page's
// title, the account in use, search, and one menu for everything else.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { siteOf } from "../api/types";
import { BrandMark } from "../brand/house";
import { AccountChip, AccountsSheet, DeskStrip } from "../components/AccountsSheet";
import { FloatingAiDock } from "../components/FloatingAiDock";
import { DEFAULT_MARKETS } from "../trading/markets";
import { deskFor } from "../trading/desk";
import { Icon, type IconName } from "../ui/sections";
import { Sheet } from "../ui/Sheet";
import { useApp } from "./context";
import { DEFAULT_TABS, MOST_TABS, PLACES, canBeTab, placeOf, placesFor, readTabs, searchFor, viewOf, type Place, type PlaceKey } from "./navigation";
import { TitleSlot } from "./PageTitle";
import { takeReturn } from "./return-to";
import { Link, navigate, type Route } from "./router";
import { SettingsSearch } from "./SettingsSearch";
import { SETTING_SCREENS, showSetting } from "./settings-index";

/** What is on the bar, kept on this device. */
export function useTabs(): [PlaceKey[], (tabs: PlaceKey[]) => void] {
  const { hub } = useApp();
  const key = `gd.tabs.${hub.brand}`;
  const read = () => { try { return readTabs(window.localStorage.getItem(key)); } catch { return DEFAULT_TABS; } };
  const [tabs, setTabs] = useState(read);
  useEffect(() => {
    const again = () => setTabs(read());
    window.addEventListener("gd:tabs", again);
    return () => window.removeEventListener("gd:tabs", again);
  }, [key]);
  return [tabs, (next) => {
    try { window.localStorage.setItem(key, JSON.stringify(next)); } catch { /* Only for this visit. */ }
    setTabs(next);
    window.dispatchEvent(new Event("gd:tabs"));
  }];
}

/** Which places sit on the bar. Taking one off moves it to the menu. */
export function TabChoice() {
  const viewer = useApp();
  const [tabs, setTabs] = useTabs();
  return (
    <>
      <p className="muted small">Pick up to {MOST_TABS}. Anything you take off moves to the menu, so nothing disappears.</p>
      <ul className="sheet-list">
        {placesFor(viewer).filter((p) => canBeTab(p.key)).map((p) => {
          const on = tabs.includes(p.key);
          return (
            <li key={p.key}>
              <label className="switch-row">
                <span>{p.long ?? p.label}</span>
                <input type="checkbox" role="switch" checked={on} disabled={on ? tabs.length === 1 : tabs.length >= MOST_TABS}
                  onChange={() => setTabs(PLACES.map((x) => x.key).filter((k) => (k === p.key ? !on : tabs.includes(k))))} />
              </label>
            </li>
          );
        })}
      </ul>
    </>
  );
}

function PlaceLink({ place, here }: { place: Place; here: boolean }) {
  return (
    <Link to={place.to} aria-current={here ? "page" : undefined} className="nav-link">
      <Icon name={place.icon} />
      <span>{place.label}</span>
    </Link>
  );
}

function Search({ places, onClose }: { places: Place[]; onClose: () => void }) {
  const { hub } = useApp();
  const [query, setQuery] = useState("");
  const markets = useMemo(() => [...new Set([...Object.keys(deskFor(hub).getLive().state?.specs ?? {}), ...DEFAULT_MARKETS])], [hub]);
  const found = searchFor(query, places, markets);
  return (
    <Sheet title="Search" onClose={onClose}>
      <input data-first type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="A market, a page or what you want to do" aria-label="Search" autoComplete="off" spellCheck={false}
        onKeyDown={(e) => { if (e.key === "Enter" && found[0]) { navigate(found[0].to); if (found[0].setting) showSetting(found[0].setting); onClose(); } }} />
      {found.length === 0 && <p role="status" className="muted">Nothing found for “{query.trim()}”. Try a market such as XAUUSD, or a word such as alerts.</p>}
      <ul className="sheet-list" aria-label="Results">
        {found.map((f) => (
          <li key={`${f.to} ${f.label}`}>
            <Link to={f.to} className="sheet-row" onClick={() => { if (f.setting) showSetting(f.setting); onClose(); }}><span><strong>{f.label}</strong>{f.where && <span className="muted small">{f.where}</span>}</span><span className="chevron" aria-hidden="true">›</span></Link>
          </li>
        ))}
      </ul>
    </Sheet>
  );
}

function useSignOut(): [boolean, () => void] {
  const { hub } = useApp();
  const [busy, setBusy] = useState(false);
  return [busy, () => {
    if (busy) return;
    setBusy(true);
    void hub.signOut().catch(() => undefined).then(() => { takeReturn(); navigate("/sign-in", true); }).finally(() => setBusy(false));
  }];
}

function Menu({ places, tabs, here, onClose, onSearch }: { places: Place[]; tabs: PlaceKey[]; here: Place | null; onClose: () => void; onSearch: () => void }) {
  const { user, brand } = useApp();
  const [choosing, setChoosing] = useState(false);
  const [signingOut, signOut] = useSignOut();
  if (choosing) return <Sheet title="What is on the bar" onClose={onClose} onBack={() => setChoosing(false)}><TabChoice /></Sheet>;
  // Places on the bar are listed only for the views inside them, which a phone has no room to show.
  const inside = (p: Place) => p.views.filter((v) => v.to !== p.to);
  return (
    <Sheet title={siteOf(brand).name} onClose={onClose}>
      <button type="button" className="menu-search" onClick={onSearch}><Icon name="search" /> Search markets, pages and features</button>
      <nav aria-label="Menu">
        <ul className="sheet-list">
          {places.filter((p) => !tabs.includes(p.key) || inside(p).length > 0).map((p) => (
            <li key={p.key} className="menu-place">
              <Link to={p.to} className="sheet-row" aria-current={here?.key === p.key ? "page" : undefined} onClick={onClose}><Icon name={p.icon} /><strong>{p.long ?? p.label}</strong><span className="chevron" aria-hidden="true">›</span></Link>
              {p.key !== "settings" && inside(p).length > 0 && (
                <div className="menu-views">{inside(p).map((v) => <Link key={v.to} to={v.to} onClick={onClose}>{v.label}</Link>)}</div>
              )}
            </li>
          ))}
        </ul>
      </nav>
      <button type="button" onClick={() => setChoosing(true)}>Choose what is on the bar</button>
      <div className="sheet-split">
        <span className="muted small">Signed in as {user?.name || user?.email}</span>
        <button type="button" disabled={signingOut} onClick={signOut}>{signingOut ? "Signing out…" : "Sign out"}</button>
      </div>
    </Sheet>
  );
}

/** The views inside the place on screen. One view needs no choice. */
function Views({ place, at }: { place: Place; at: string | null }) {
  if (place.views.length < 2 || place.key === "settings") return null;
  return (
    <nav className="subtabs" aria-label={`${place.label} views`}>
      {place.views.map((v) => <Link key={v.to} to={v.to} aria-current={v.to === at ? "page" : undefined}>{v.label}</Link>)}
    </nav>
  );
}

const SettingsNav = ({ place, at }: { place: Place; at: string | null }) => (
  <nav className="settings-nav" aria-label="Settings pages" data-index={at === "/settings"}>
    {place.views.map((v) => <Link key={v.to} to={v.to} aria-current={v.to === at ? "page" : undefined}>{v.label}<span className="chevron" aria-hidden="true">›</span></Link>)}
  </nav>
);

/** Pages that carry no heading of their own. */
const TITLES: Partial<Record<Route["page"], string>> = { chart: "Chart" };

export function MemberFrame({ route, footer, children }: { route: Route; footer: ReactNode; children: ReactNode }) {
  const { user, brand, switches, capabilities } = useApp();
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [open, setOpen] = useState<"menu" | "search" | null>(null);
  const [logoBroken, setLogoBroken] = useState(false);
  const [tabs] = useTabs();
  const places = useMemo(() => placesFor({ switches, capabilities }), [switches, capabilities]);
  const at = viewOf(route), known = placeOf(route);
  const here = known ? (places.find((p) => p.key === known.key) ?? null) : null;
  const chart = route.page === "chart";
  // Following a link inside a sheet closes it; so does the browser's Back.
  const from = useRef(route);
  useEffect(() => { if (from.current !== route) { from.current = route; setOpen(null); } }, [route]);
  useEffect(() => {
    // The chart answers Ctrl+K itself, with its own commands as well.
    if (chart) return;
    const find = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setOpen("search"); }
    };
    document.addEventListener("keydown", find);
    return () => document.removeEventListener("keydown", find);
  }, [chart]);
  const bar = tabs.map((k) => places.find((p) => p.key === k)).filter((p): p is Place => p !== undefined);
  const rest = places.filter((p) => !tabs.includes(p.key));
  const name = siteOf(brand).name;
  const icon = (label: string, i: IconName, onClick: () => void, extra = "") => <button type="button" className={`icon-button ${extra}`} aria-label={label} title={label} onClick={onClick}><Icon name={i} /></button>;
  const settled = <TitleSlot.Provider value={slot}>{children}</TitleSlot.Provider>;
  return (
    <>
      <div className="side">
        <Link to="/" className="brand" aria-label={`${name}, home`}>
          {brand.logo_url && !logoBroken
            ? <img src={brand.logo_url} alt="" width={32} height={32} onError={() => setLogoBroken(true)} />
            : <BrandMark brand={brand} />}
        </Link>
        <nav className="primary-nav" aria-label="Main" data-count={bar.length}>
          {bar.map((p) => <PlaceLink key={p.key} place={p} here={here?.key === p.key} />)}
        </nav>
        <nav className="more-nav" aria-label="More">
          {rest.map((p) => <PlaceLink key={p.key} place={p} here={here?.key === p.key} />)}
        </nav>
      </div>
      <div className="stage">
        <header className="top">
          {icon("Open menu", "menu", () => setOpen("menu"), "menu-toggle")}
          <div className="page-name">{TITLES[route.page] && <h1 id="page-title">{TITLES[route.page]}</h1>}<div ref={setSlot} /></div>
          {chart && here && <Views place={here} at={at} />}
          <span className="top-space" />
          {icon("Search", "search", () => setOpen("search"))}
          {user && <AccountChip />}
        </header>
        <DeskStrip />
        {here && !chart && <Views place={here} at={at} />}
        {here?.key === "settings" ? (
          <div className="settings-layout" data-index={at === "/settings"}>
            <div className="settings-side"><SettingsSearch places={places} /><SettingsNav place={here} at={at} /></div>
            <div>{settled}</div>
          </div>
        ) : (
          <>{at !== null && SETTING_SCREENS.includes(at) && <div className="settings-over"><SettingsSearch places={places} /></div>}{settled}</>
        )}
        {footer}
      </div>
      <AccountsSheet />
      <FloatingAiDock route={route} />
      {open === "menu" && <Menu places={places} tabs={tabs} here={here} onClose={() => setOpen(null)} onSearch={() => setOpen("search")} />}
      {open === "search" && <Search places={places} onClose={() => setOpen(null)} />}
    </>
  );
}
