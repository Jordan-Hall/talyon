// The risk and liability disclaimer, word for word the same on web, Android
// (RiskDisclaimer.kt) and iOS (RiskDisclaimer.swift). Change all three together
// and bump DISCLAIMER_VERSION so every member is asked to accept it again.

export const DISCLAIMER_VERSION = 1;

export const DISCLAIMER_TITLE = "Use at your own risk";

export function disclaimerParagraphs(brand: string): string[] {
  return [
    `${brand} is software provided "as is" and "as available", without any warranty of any kind, express or implied, including that it is accurate, reliable, available, fit for any purpose or free of errors.`,
    "Trading leveraged products such as CFDs, forex, metals, indices and crypto carries a high risk of losing money quickly. You can lose all of the money in your account. Only trade with money you can afford to lose.",
    "The software can contain bugs, faults and delays, including in automatic trading, signal copying, strategies, protections (stop loss, take profit, breakeven, trailing, close in profit, loss limits), prices, charts and the connection to your broker. Orders can be placed, changed, closed or missed in ways you did not intend, and protections can fail to act.",
    "Signals, strategies, backtests, statistics and everything else shown are not financial advice or a recommendation. Signals come from third-party providers. Past and simulated results do not guarantee future results.",
    "You alone are responsible for every trade on your account, whether you placed it or a signal, strategy or the software placed it, and for checking your positions with your broker.",
    `To the fullest extent permitted by law, ${brand}, its owners, white-label partners, signal providers and developers accept no liability for any loss or damage of any kind, including trading losses and lost profits, and including losses caused by bugs, errors, outages, delays, wrong data, or the software acting or failing to act, however caused and even if told it could happen. Nothing here limits liability that cannot be limited by law.`,
    `By using ${brand} you confirm that you have read, understood and accept this.`,
  ];
}

const KEY = "gd.disclaimer.accepted";

export function disclaimerAccepted(store: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): boolean {
  try {
    return Number(store?.getItem(KEY) ?? 0) >= DISCLAIMER_VERSION;
  } catch {
    return false;
  }
}

export function acceptDisclaimer(store: Pick<Storage, "setItem"> | undefined = globalThis.localStorage): void {
  try {
    store?.setItem(KEY, String(DISCLAIMER_VERSION));
  } catch {
    // Private mode: asked again next visit.
  }
}
