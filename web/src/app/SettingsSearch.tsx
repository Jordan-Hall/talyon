// The search on every settings screen: type what you want to change, and it
// opens the page it is on with that setting in view.

import { useState } from "react";

import type { Found, Place } from "./navigation";
import { Link, navigate } from "./router";
import { findSettings, showSetting } from "./settings-index";

export function SettingsSearch({ places }: { places: Place[] }) {
  const [query, setQuery] = useState("");
  const found = findSettings(query, places);
  const asked = query.trim();
  const chosen = (f: Found) => { setQuery(""); if (f.setting) showSetting(f.setting); };
  return (
    <div className="settings-search" role="search" aria-label="Settings">
      <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search settings" aria-label="Search settings" autoComplete="off" spellCheck={false}
        onKeyDown={(e) => {
          if (e.key === "Escape") setQuery("");
          if (e.key === "Enter" && found[0]) { e.preventDefault(); navigate(found[0].to); chosen(found[0]); }
        }} />
      {asked && found.length === 0 && <p role="status" className="muted small">No setting found for “{asked}”. Try a word such as password, theme or breakeven.</p>}
      {found.length > 0 && (
        <ul className="sheet-list" aria-label="Settings found">
          {found.map((f) => (
            <li key={`${f.to} ${f.label}`}>
              <Link to={f.to} className="sheet-row" onClick={() => chosen(f)}><span><strong>{f.label}</strong><span className="muted small">{f.where}</span></span><span className="chevron" aria-hidden="true">›</span></Link>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
