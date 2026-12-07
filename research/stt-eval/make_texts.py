"""Build texts.jsonl: spoken-style trading commands and rule sentences for the speech eval.

Run locally (plain Python, no packages):  python make_texts.py <gd-core/src dir> <out dir> [max commands]

Commands come from assistant_cases.json (cases with an action). Numbers are turned into the
words a person says, in rotating styles ("three nine four zero", "three thousand nine hundred
and forty", "thirty nine hundred"). Rule sentences come from rules_english_cases.json and are
scored on word error rate only (they go to the rules reader, not the assistant reader).
Whether the reader accepts the spoken text at all is decided later, on the server, by feeding
the text itself to read_request (the "oracle"): only commands the reader accepts as text are
counted in the action-match rate.
"""
import json
import re
import sys

ONES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"]
TENS = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"]
SPELL = {"rsi": "r s i", "macd": "m a c d", "ema": "e m a", "sma": "s m a", "atr": "a t r", "vwap": "v wap"}
# Written codes nobody says aloud: a command holding one is left out.
UNSPOKEN = {"sl", "tp", "xauusd", "xagusd", "btcusd", "eurusd", "gbpusd", "nas100", "ger40", "sp500", "us30",
            "m1", "m5", "m15", "m30", "h1", "h4", "d1", "w1", "mn1", "bb", "pips"}


def below_100(n):
    return ONES[n] if n < 20 else TENS[n // 10] + ("" if n % 10 == 0 else " " + ONES[n % 10])


def below_1000(n):
    if n < 100:
        return below_100(n)
    rest = n % 100
    return ONES[n // 100] + " hundred" + ("" if rest == 0 else " and " + below_100(rest))


def cardinal(n):
    if n < 1000:
        return below_1000(n)
    th, rest = divmod(n, 1000)
    head = below_1000(th) + " thousand"
    if rest == 0:
        return head
    return head + (" and " + below_100(rest) if rest < 100 else " " + below_1000(rest))


def digits(s):
    return " ".join(ONES[int(c)] for c in s)


def say_int(s, style):
    n = int(s)
    if n >= 1000000:
        return digits(s)
    if 1000 <= n <= 9999 and n % 100 == 0 and style % 3 == 2:
        return below_100(n // 100) + " hundred"
    return cardinal(n)


def number_words(tok, style):
    tok = tok.replace(",", "")
    suffix = ""
    if tok.endswith("%"):
        tok, suffix = tok[:-1], " percent"
    if tok.endswith("k") and tok[:-1].replace(".", "").isdigit():
        return cardinal(int(float(tok[:-1]) * 1000)) + suffix
    m = re.fullmatch(r"(\d+)lots?", tok)
    if m:
        return number_words(m.group(1), style) + " lots"
    if not re.fullmatch(r"\d+(\.\d+)?", tok):
        return None
    if "." in tok:
        a, b = tok.split(".")
        zero = "nought" if style % 2 == 0 else "zero"
        whole = zero if int(a) == 0 else say_int(a, style)
        return whole + " point " + digits(b).replace("zero", zero) + suffix
    return say_int(tok, style) + suffix


def speak(text, style):
    out = []
    for tok in text.lower().replace("-", " ").split():
        tok = tok.strip(",;:!?\"")
        if tok.endswith(".") and not re.search(r"\d\.$", tok[:-1] + "x"):
            tok = tok[:-1]
        if tok.endswith("."):
            tok = tok[:-1]
        if not tok:
            continue
        if re.search(r"\d", tok):
            w = number_words(tok, style)
            if w is None:
                return None
            out.append(w)
        else:
            out.append(SPELL.get(tok, tok))
    s = " ".join(out)
    s = s.replace("'", "")
    toks = s.split()
    if any(t in UNSPOKEN or not re.fullmatch(r"[a-z]+", t) for t in toks):
        return None
    return s


def main():
    src, out = sys.argv[1], sys.argv[2]
    cases = json.load(open(f"{src}/assistant_cases.json", encoding="utf8"))
    rules = json.load(open(f"{src}/rules_english_cases.json", encoding="utf8"))
    by_action, style, seen = {}, 0, set()
    for c in cases:
        e = c.get("expect")
        if not e or "action" not in e:
            continue
        s = speak(c["say"], style)
        if s is None or s in seen:
            continue
        seen.add(s)
        style += 1
        by_action.setdefault(e["action"], []).append({"kind": "cmd", "text": s, "written": c["say"], "expected": e})
    # Round-robin over the actions, so a cut to N commands keeps every kind (the order of the file
    # alone would drop the trade orders, which come last).
    # trade orders count double: they are what the assistant most needs to get right
    rows, queues = [], []
    for k, v in by_action.items():
        q = list(v)
        queues += [q, q] if k == "prepare_order" else [q]  # the same list twice: two pops a round
    limit = int(sys.argv[3]) if len(sys.argv) > 3 else 10 ** 6
    while any(queues) and len(rows) < limit:
        for q in queues:
            if q and len(rows) < limit:
                r = q.pop(0)
                r["id"] = f"c{len(rows):03d}"
                rows.append(r)
    ncmd = len(rows)
    n = 0
    for r in rules:
        s = speak(r["say"], n)
        if s is None or s in seen or len(s.split()) < 4 or len(s.split()) > 16:
            continue
        # every third usable sentence, so the 30 cover the file
        n += 1
        if n % 3 != 1:
            continue
        seen.add(s)
        rows.append({"id": f"r{len(rows) - ncmd:03d}", "kind": "rule", "text": s, "written": r["say"], "expected": r.get("expect")})
        if len(rows) - ncmd >= 30:
            break
    with open(f"{out}/texts.jsonl", "w", encoding="utf8") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")
    print(ncmd, "commands,", len(rows) - ncmd, "rule sentences")


if __name__ == "__main__":
    main()
