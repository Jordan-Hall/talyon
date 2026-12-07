// Global Cmd/Ctrl+K Command Palette for the Chart Terminal.
// Fuzzy-searches symbols, timeframes, saved cloud views, ATM strategy presets,
// multi-chart layouts, and quick execution/workspace actions. Zero inline styles.

import { useEffect, useMemo, useRef, useState } from "react";

export type PaletteCategory = "Symbol" | "Timeframe" | "Saved View" | "ATM Preset" | "Layout" | "Action";

export interface PaletteItem {
  id: string;
  category: PaletteCategory;
  title: string;
  subtitle?: string;
  keywords?: string;
  shortcut?: string;
  onSelect: () => void;
}

/** Deterministic case-insensitive fuzzy/substring scorer (higher = better match, -1 = no match). */
export function scorePaletteQuery(query: string, item: Pick<PaletteItem, "title" | "subtitle" | "keywords" | "category">): number {
  const q = query.trim().toLowerCase();
  if (!q) return 1;
  const title = item.title.toLowerCase();
  const hay = `${item.title} ${item.subtitle ?? ""} ${item.keywords ?? ""} ${item.category}`.toLowerCase();
  if (title === q) return 1000;
  if (title.startsWith(q)) return 600 - (title.length - q.length);
  const idx = hay.indexOf(q);
  if (idx >= 0) return 300 - idx;

  // Ordered subsequence fuzzy match
  let qi = 0;
  let score = 0;
  let streak = 0;
  for (let i = 0; i < hay.length && qi < q.length; i++) {
    if (hay[i] === q[qi]) {
      qi++;
      streak++;
      score += 10 + streak * 4;
    } else {
      streak = 0;
    }
  }
  return qi === q.length ? score : -1;
}

export function filterPaletteItems<T extends Pick<PaletteItem, "title" | "subtitle" | "keywords" | "category">>(
  items: T[],
  query: string,
  limit = 28,
): T[] {
  const q = query.trim();
  if (!q) return items.slice(0, limit);
  const scored: { item: T; score: number }[] = [];
  for (const item of items) {
    const score = scorePaletteQuery(q, item);
    if (score > 0) scored.push({ item, score });
  }
  scored.sort((a, b) => b.score - a.score);
  return scored.slice(0, limit).map((s) => s.item);
}

interface CommandPaletteProps {
  open: boolean;
  items: PaletteItem[];
  onClose: () => void;
}

export function CommandPalette({ open, items, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const visible = useMemo(() => filterPaletteItems(items, query, 30), [items, query]);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveIdx(0);
    const id = window.setTimeout(() => inputRef.current?.focus(), 10);
    return () => window.clearTimeout(id);
  }, [open]);

  useEffect(() => {
    setActiveIdx((i) => Math.max(0, Math.min(i, Math.max(0, visible.length - 1))));
  }, [visible.length]);

  if (!open) return null;

  return (
    <div
      className="uc-palette-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Chart command palette"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="uc-palette-card">
        <div className="uc-palette-head">
          <span className="uc-palette-kbd" aria-hidden="true">
            ⌘K
          </span>
          <input
            ref={inputRef}
            type="search"
            className="uc-palette-input"
            placeholder="Jump to symbol, timeframe, saved view, ATM preset, layout, or action…"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActiveIdx(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIdx((i) => (visible.length ? (i + 1) % visible.length : 0));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActiveIdx((i) => (visible.length ? (i - 1 + visible.length) % visible.length : 0));
              } else if (e.key === "Enter") {
                e.preventDefault();
                const picked = visible[activeIdx];
                if (picked) {
                  picked.onSelect();
                  onClose();
                }
              }
            }}
          />
          <button type="button" className="uc-btn" onClick={onClose}>
            Esc
          </button>
        </div>

        <div className="uc-palette-list" role="listbox" aria-label="Matching commands">
          {visible.length === 0 ? (
            <div className="uc-palette-empty">No matching symbols, views, or actions.</div>
          ) : (
            visible.map((item, idx) => (
              <button
                key={item.id}
                type="button"
                role="option"
                aria-selected={idx === activeIdx}
                className={`uc-palette-item${idx === activeIdx ? " is-active" : ""}`}
                onMouseEnter={() => setActiveIdx(idx)}
                onClick={() => {
                  item.onSelect();
                  onClose();
                }}
              >
                <span className="uc-palette-cat">{item.category}</span>
                <span className="uc-palette-main">
                  <span className="uc-palette-title">{item.title}</span>
                  {item.subtitle && <span className="uc-palette-sub">{item.subtitle}</span>}
                </span>
                {item.shortcut && <span className="uc-palette-kbd">{item.shortcut}</span>}
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
