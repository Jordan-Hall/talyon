// Test helper: the recorded frames in __fixtures__/btc-frames.jsonl (a copy of
// crates/talyon-orderflow/fixtures/btc-frames.jsonl). Only tests import it.

import text from "./__fixtures__/btc-frames.jsonl?raw";
import { decodeFrame, type Frame } from "./frames";

export function fixtureLines(): unknown[] {
  return text.split("\n").filter((l) => l.trim()).map((l) => JSON.parse(l) as unknown);
}

export function fixtureFrames(): Frame[] {
  return fixtureLines().map((v) => decodeFrame(v)).filter((f): f is Frame => f !== null);
}
