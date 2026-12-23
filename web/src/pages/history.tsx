// History, one page, as the Android app merged it: the journal (every trade
// with its notes, tags and how it went) and the connected account's own
// closed trades with their replay.

import { siteOf } from "../api/types";
import type { ReactNode } from "react";

import { useApp } from "../app/context";
import { Loading, Page } from "../ui/ui";
import { JournalPage } from "./journal";

export type HistoryView = "journal" | "account";

/** `account` is the connected account's closed trades, handed in so this page stays light. */
export function HistoryPage({ view, account }: { view: HistoryView; account: ReactNode }) {
  const { switches, brand } = useApp();
  if (switches === null) return <Loading what="history" />;
  if (!switches.journal) {
    return (
      <Page title="History">
        {account}
        <p className="muted small">The journal is not open at {siteOf(brand).name} yet. Your notes and tags appear here as soon as it is.</p>
      </Page>
    );
  }
  if (view === "journal") return <JournalPage title="History" />;
  return (
    <Page title="History">
      {account}
    </Page>
  );
}
