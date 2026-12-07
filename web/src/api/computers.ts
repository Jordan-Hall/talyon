import { array, bool, nullable, num, object, str, unknownValue, withDefault, type Infer } from "./decode";
import type { Hub } from "./hub";

const computer = object({
  id: num,
  name: str,
  online: bool,
  tools: array(object({
    id: str,
    name: str,
    state: str,
    models: withDefault(array(str), []),
    efforts: withDefault(array(str), []),
  })),
});
export type OwnComputer = Infer<typeof computer>;

const event = object({
  seq: num,
  kind: str,
  text: withDefault(str, ""),
  name: withDefault(str, ""),
  id: withDefault(str, ""),
  args: withDefault(unknownValue, {}),
  accepted: withDefault(bool, false),
});
export type ComputerEvent = Infer<typeof event>;

const thread = object({
  id: str,
  title: withDefault(str, ""),
  provider: withDefault(str, "claude"),
  model: nullable(str),
  running: withDefault(bool, false),
});
export type ComputerThread = Infer<typeof thread>;

/** All ready AI providers on this computer now (Claude Code, Codex, Gemini, Ollama, etc.). */
export const readyTools = (c: OwnComputer) => (c.online ? c.tools.filter((t) => t.state === "ready") : []);

/** The first ready AI tool on this computer now. */
export const readyTool = (c: OwnComputer) => readyTools(c)[0];

/** What a computer can do now, or what to do about it. */
export function computerWords(c: OwnComputer): string {
  const ready = readyTools(c);
  const t = c.tools[0];
  if (!c.online) return "Not connected. Turn it on and start the computer app.";
  if (ready.length > 0) return `Ready with ${ready.map((x) => x.name || x.id).join(", ")}.`;
  if (!t || c.tools.every((x) => x.state === "missing")) return "Connected. Install Claude Code, Codex, Gemini, or Ollama on it.";
  const signedOut = c.tools.find((x) => x.state === "signed_out");
  if (signedOut) return `Connected. Sign in to ${signedOut.name || signedOut.id} on it.`;
  return `Connected. It could not tell whether ${t.name} is signed in.`;
}

/** The member's own computers, whose AI answers on their other devices. */
export class Computers {
  constructor(private readonly hub: Hub) {}
  list() {
    return this.hub.call("/v1/me/computers", object({ computers: array(computer) }));
  }
  look(code: string) {
    return this.hub.call("/v1/me/computers/look", object({ name: str, os: str }), { method: "POST", body: { code } });
  }
  pair(code: string, password: string) {
    return this.hub.call("/v1/me/computers/pair", object({ id: num, name: str }), { method: "POST", body: { code, password } });
  }
  remove(id: number) {
    return this.hub.call(`/v1/me/computers/${id}`, unknownValue, { method: "DELETE" });
  }
  private ask<T>(id: number, op: string, args: Record<string, unknown>, decoder: (v: unknown, path: string) => T) {
    return this.hub.call(`/v1/me/computers/${id}/ask`, decoder, { method: "POST", body: { op, args } });
  }
  threads(id: number) {
    return this.ask(id, "threads", {}, object({ threads: array(thread) }));
  }
  create(id: number, model: string, provider?: string, effort?: string) {
    const args: Record<string, unknown> = {};
    if (provider) args.provider = provider;
    if (model) args.model = model;
    if (effort) args.effort = effort;
    return this.ask(id, "new", args, object({ id: str }));
  }
  send(id: number, t: string, text: string, context: unknown) {
    return this.ask(id, "send", { thread: t, text, context }, unknownValue);
  }
  events(id: number, t: string, after_seq: number, live_len: number, running: boolean, wait: number) {
    return this.ask(
      id, "events", { thread: t, after_seq, live_len, running, wait },
      object({ seq: num, events: array(event), live: withDefault(str, ""), live_len: withDefault(num, 0), running: bool }),
    );
  }
  stop(id: number, t: string) {
    return this.ask(id, "stop", { thread: t }, unknownValue);
  }
  forget(id: number, t: string) {
    return this.ask(id, "delete", { thread: t }, unknownValue);
  }
  /** Claims a suggestion: only the first device to answer it may carry it out. */
  decide(id: number, t: string, proposal: string, accepted: boolean) {
    return this.ask(id, "decide", { thread: t, proposal, accepted }, unknownValue);
  }
}
