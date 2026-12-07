// History, one page, as the Android app merged it: the journal (every trade
// with its notes, tags and how it went) and the connected account's own
// closed trades with their replay.

import type { ReactNode } from "react";

import { useApp } from "../app/context";
import { Loading, Page, SubTabs } from "../ui/ui";
import { JournalPage } from "./journal";

export type HistoryView = "journal" | "account";

/** `account` is the connected account's closed trades, handed in so this page stays light. */
export function HistoryPage({ view, account }: { view: HistoryView; account: ReactNode }) {
  const { switches, brand } = useApp();
  if (switches === null) return <Loading what="history" />;
  if (!switches.journal) {
    return (
      <Page title="History" intro="Closed trades on your connected MT5 account, with a replay of each.">
        <p className="muted">The journal is not open at {brand.name} yet. Your notes and tags appear here as soon as it is.</p>
        {account}
      </Page>
    );
  }
  const tabs = (
    <SubTabs
      label="History views"
      tabs={[
        { to: "/history", label: "Trades and notes", current: view === "journal" },
        { to: "/history/account", label: "Account history", current: view === "account" },
      ]}
    />
  );
  if (view === "journal") return <JournalPage title="History" above={tabs} />;
  return (
    <Page title="History" intro="Closed trades on your connected MT5 account, with a replay of each.">
      {tabs}
      {account}
    </Page>
  );
}
