import {
  array,
  bool,
  nullable,
  num,
  object,
  str,
  unknownValue,
  type Infer,
} from "./decode";
import type { Hub } from "./hub";

export const securityDecoder = object({
  totp: bool,
  email_codes: bool,
  recovery_left: num,
  email_ready: bool,
});
export type SecurityStatus = Infer<typeof securityDecoder>;
const recoveryDecoder = object({ recovery_codes: nullable(array(str)) });

const accessTokens = object({
  tokens: array(
    object({
      id: num,
      name: str,
      scopes: array(str),
      created_ms: num,
      expires_ms: num,
      last_used_ms: nullable(num),
    }),
  ),
});
export type AccessToken = Infer<typeof accessTokens>["tokens"][number];

export const socialDecoder = object({
  offered: array(str),
  connected: array(object({ provider: str, label: str, created_ms: num, last_used_ms: nullable(num) })),
});
export type SocialStatus = Infer<typeof socialDecoder>;

export class Security {
  constructor(private readonly hub: Hub) {}
  social() {
    return this.hub.call("/v1/me/social", socialDecoder);
  }
  /** The provider's own page to go to. */
  async socialStart(provider: string, password: string) {
    return (await this.hub.call(`/v1/me/social/${encodeURIComponent(provider)}/start`, object({ url: str }), { method: "POST", body: { password } })).url;
  }
  socialFinish() {
    return this.hub.call("/v1/me/social/finish", object({ provider: str, label: str }), { method: "POST" });
  }
  socialDisconnect(provider: string, password: string) {
    return this.hub.call(`/v1/me/social/${encodeURIComponent(provider)}/disconnect`, unknownValue, { method: "POST", body: { password } });
  }
  status() {
    return this.hub.call("/v1/me/security", securityDecoder);
  }
  changePassword(current: string, next: string) {
    return this.hub.call("/v1/me/password", unknownValue, {
      method: "POST",
      body: { current, new: next },
    });
  }
  accessTokens() {
    return this.hub.call("/v1/me/access-tokens", accessTokens);
  }
  createAccessToken(body: { password: string; name: string; scopes: string[]; days: number }) {
    return this.hub.call("/v1/me/access-tokens", object({ token: str, id: num }), { method: "POST", body });
  }
  deleteAccessToken(id: number) {
    return this.hub.call(`/v1/me/access-tokens/${id}`, unknownValue, { method: "DELETE" });
  }
  startAuthenticator(password: string) {
    return this.hub.call(
      "/v1/me/security/totp/start",
      object({ secret: str, uri: str }),
      { method: "POST", body: { password } },
    );
  }
  confirmAuthenticator(code: string) {
    return this.hub.call("/v1/me/security/totp/confirm", recoveryDecoder, {
      method: "POST",
      body: { code },
    });
  }
  startEmail(password: string) {
    return this.hub.call("/v1/me/security/email/start", unknownValue, {
      method: "POST",
      body: { password },
    });
  }
  confirmEmail(code: string) {
    return this.hub.call("/v1/me/security/email/confirm", recoveryDecoder, {
      method: "POST",
      body: { code },
    });
  }
  turnOff(password: string, method: "totp" | "email") {
    return this.hub.call("/v1/me/security/off", unknownValue, {
      method: "POST",
      body: { password, method },
    });
  }
  recovery(password: string) {
    return this.hub.call(
      "/v1/me/security/recovery-codes",
      object({ recovery_codes: array(str) }),
      { method: "POST", body: { password } },
    );
  }
}
