// Pieces shared by the journal, live calls, events and traders pages.

import { siteOf } from "../api/types";
import { useEffect, useState, type ReactNode } from "react";

import type { Switches } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { Loading, Page } from "../ui/ui";

const WHEN = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
const DAY = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });

/** "Sat 18 Oct 2026, 18:30". */
export function when(ms: number): string {
  return WHEN.format(new Date(ms));
}

/** "18 Oct 2026". */
export function day(ms: number): string {
  return DAY.format(new Date(ms));
}

const SECTION_NAME: Record<keyof Switches, string> = {
  journal: "The journal",
  live_calls: "Live calls",
  hubs_and_events: "Hubs & events",
  trader_profiles: "Traders",
  orderflow: "Order flow",
  orderflow_gold_hub: "Gold order flow",
};

/**
 * A section's page, shown only while the brand has it switched on. Off, the
 * page says so plainly (the hub answers 404 for every route of it anyway).
 */
export function Gated({ name, title, children }: { name: keyof Switches; title: string; children: ReactNode }) {
  const { switches, brand } = useApp();
  if (switches === null) return <Loading what={title.toLowerCase()} />;
  if (!switches[name]) {
    return (
      <Page title={title}>
        <p>
          {SECTION_NAME[name]} is not open at {siteOf(brand).name} yet. It appears here and on Home as soon as it is.
        </p>
        <p>
          <Link to="/">Back to Home</Link>
        </p>
      </Page>
    );
  }
  return <>{children}</>;
}

/**
 * A picture the hub serves only to a signed-in member, fetched with the
 * sign-in and shown as a `data:` URL (the site's policy allows no other).
 */
export function SignedImage({ path, alt, className }: { path: string; alt: string; className?: string }) {
  const { community } = useApp();
  const [src, setSrc] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    setSrc(null);
    setFailed(false);
    community
      .image(path)
      .then((url) => live && setSrc(url))
      .catch(() => live && setFailed(true));
    return () => {
      live = false;
    };
  }, [community, path]);
  if (failed) return <span className="muted small">This picture could not be loaded.</span>;
  if (!src) return <span className="muted small">Loading the picture…</span>;
  return <img className={className} src={src} alt={alt} />;
}

/** A lock and "Members only": never colour alone. */
export function MembersOnly() {
  return <span className="members-only">🔒 Members only</span>;
}
