import type { CoreState } from "../api/trading";
export function displayPrice(
  value: number,
  symbol: string,
  state: CoreState | null,
) {
  const digits = state?.specs[symbol]?.digits;
  return value.toLocaleString(undefined, {
    minimumFractionDigits: digits ?? 0,
    maximumFractionDigits: digits ?? 8,
  });
}
export function displayVolume(
  value: number,
  symbol: string,
  state: CoreState | null,
) {
  const step = state?.specs[symbol]?.volume_step ?? 0.01;
  const digits =
    Array.from({ length: 9 }, (_, i) => i).find(
      (i) => Math.abs(step * 10 ** i - Math.round(step * 10 ** i)) < 1e-8,
    ) ?? 8;
  return value.toLocaleString(undefined, {
    minimumFractionDigits: digits,
    maximumFractionDigits: Math.max(digits, 4),
  });
}
/** "£" for GBP, "$" USD, "€" EUR; null for the rest. */
export function currencySign(currency: string): string | null {
  switch (currency.trim().toUpperCase()) {
    case "GBP": return "£";
    case "USD": return "$";
    case "EUR": return "€";
    default: return null;
  }
}

/**
 * Money in the account's own currency, never assumed to be dollars:
 * "£1,234.50", "−£2.13", with `signed` "+£5.00"; "4.10 CHF" for currencies
 * without a sign; a bare "4.10" when the currency is not known.
 */
export function formatMoney(value: number, currency = "", signed = false, decimals = 2): string {
  if (!Number.isFinite(value)) return "—";
  const body = Math.abs(value).toLocaleString("en-GB", { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
  const zero = !/[1-9]/.test(body);
  const lead = zero ? "" : value < 0 ? "−" : signed ? "+" : "";
  const code = currency.trim().toUpperCase();
  const sign = currencySign(code);
  if (sign) return `${lead}${sign}${body}`;
  return code ? `${lead}${body} ${code}` : `${lead}${body}`;
}
