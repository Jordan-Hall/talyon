// UK GDPR: the member's copy of their data, and deleting their account
// (docs/DATA_RETENTION.md). The hub never sends secrets in the copy.

import { bool, object, unknownValue } from "./decode";
import type { Hub } from "./hub";

/** The word the hub needs to delete an account. */
export const DELETE_WORD = "DELETE";

const consentDecoder = object({ share_anonymized_stats: bool });

export class Privacy {
  constructor(private readonly hub: Hub) {}

  /** Whether closed trades are included in anonymised platform aggregates. */
  async statsConsent(): Promise<boolean> {
    const r = await this.hub.call("/v1/me/stats-consent", consentDecoder);
    return r.share_anonymized_stats;
  }

  /** Opt in or opt out of anonymised platform performance statistics. */
  async setStatsConsent(shareAnonymizedStats: boolean): Promise<boolean> {
    const r = await this.hub.call("/v1/me/stats-consent", consentDecoder, {
      method: "PUT",
      body: { share_anonymized_stats: shareAnonymizedStats },
    });
    return r.share_anonymized_stats;
  }

  /** Everything the hub holds about the member, as one JSON document. */
  myData(): Promise<unknown> {
    return this.hub.call("/v1/me/data", unknownValue);
  }

  /** Erases the account; the browser then forgets the session. */
  async deleteAccount(password: string, confirm: string): Promise<void> {
    await this.hub.call("/v1/me/delete", unknownValue, {
      method: "POST",
      body: { password, confirm: confirm.trim() },
    });
    await this.hub.signOut();
  }
}

/** The download's file name: my-data-<brand>-<yyyy-mm-dd>.json. */
export function dataFileName(brand: string, now: Date): string {
  return `my-data-${brand}-${now.toISOString().slice(0, 10)}.json`;
}
