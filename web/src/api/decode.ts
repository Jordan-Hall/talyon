// Small decoders for what the hub sends. Every response is checked here, at
// the edge, so the rest of the site works with real types and never trusts a
// shape it has not seen.

export class DecodeError extends Error {
  constructor(path: string, expected: string) {
    super(`unexpected reply from the server at ${path || "top"}: expected ${expected}`);
    this.name = "DecodeError";
  }
}

export type Decoder<T> = (value: unknown, path: string) => T;

export type Infer<D> = D extends Decoder<infer T> ? T : never;

export const str: Decoder<string> = (v, path) => {
  if (typeof v !== "string") throw new DecodeError(path, "text");
  return v;
};

export const num: Decoder<number> = (v, path) => {
  if (typeof v !== "number" || !Number.isFinite(v)) throw new DecodeError(path, "a number");
  return v;
};

export const bool: Decoder<boolean> = (v, path) => {
  if (typeof v !== "boolean") throw new DecodeError(path, "true or false");
  return v;
};

/** Anything, kept as unknown: for parts the site only passes along. */
export const unknownValue: Decoder<unknown> = (v) => v;

export function nullable<T>(d: Decoder<T>): Decoder<T | null> {
  return (v, path) => (v === null || v === undefined ? null : d(v, path));
}

/** A field that may be missing: the fallback stands in for it. */
export function withDefault<T>(d: Decoder<T>, fallback: T): Decoder<T> {
  return (v, path) => (v === null || v === undefined ? fallback : d(v, path));
}

export function array<T>(d: Decoder<T>): Decoder<T[]> {
  return (v, path) => {
    if (!Array.isArray(v)) throw new DecodeError(path, "a list");
    return v.map((item, i) => d(item, `${path}[${i}]`));
  };
}

export function oneOf<const T extends string>(values: readonly T[]): Decoder<T> {
  return (v, path) => {
    if (typeof v !== "string" || !values.includes(v as T)) throw new DecodeError(path, values.join(" or "));
    return v as T;
  };
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

type Shape = Record<string, Decoder<unknown>>;
type FromShape<S extends Shape> = { [K in keyof S]: Infer<S[K]> };

/** An object with these fields; fields the hub adds later are ignored. */
export function object<S extends Shape>(shape: S): Decoder<FromShape<S>> {
  return (v, path) => {
    if (!isRecord(v)) throw new DecodeError(path, "an object");
    const out: Partial<FromShape<S>> = {};
    for (const key of Object.keys(shape) as (keyof S & string)[]) {
      const d = shape[key] as Decoder<Infer<S[typeof key]>>;
      out[key] = d(v[key], path ? `${path}.${key}` : key);
    }
    return out as FromShape<S>;
  };
}

/** Parse JSON text with a decoder. */
export function decodeJson<T>(d: Decoder<T>, text: string): T {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new DecodeError("", "JSON");
  }
  return d(value, "");
}
