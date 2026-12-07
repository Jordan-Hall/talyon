import type { Json } from "../api/trading";
import type { Me, User } from "../api/types";

function object(value: Json | undefined): Record<string, Json> {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value : {};
}

/** Filtering changes visibility only. Receipt rows and legacy attribution remain untouched. */
export function signalHistoryVisible(row: Record<string, Json>, user: User | null, access: Me | null): boolean {
  const message = object(row.message);
  if (message.source === undefined || message.source === null) return user !== null;
  const source = object(message.source);
  if (source.kind === "private_telegram") return true;
  if (source.kind !== "hub" || !user || !access) return false;
  return source.hub_id === "embedded_hub"
    && source.tenant_id === user.tenant_id && source.member_id === user.id
    && access.user.id === user.id && access.user.tenant_id === user.tenant_id
    && typeof message.channel_id === "number"
    && access.entitled_channels.includes(message.channel_id);
}
