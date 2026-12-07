#!/usr/bin/env python3
"""How much of gd-hub's SQL has a SurrealQL twin (storage::q), file by file.

A SQL statement is a Rust string literal that starts with SELECT, INSERT,
UPDATE, DELETE, WITH, CREATE, DROP or ALTER (after whitespace). It is
*ported* when it is the first argument of `q(` (directly or through
`format!(`); the second argument of `q(` is its twin and is not counted.
Everything else runs on SQLite only and fails on SurrealDB with NotPorted.

    python tools/storage_coverage.py            # summary per file
    python tools/storage_coverage.py --list     # every unported statement
    python tools/storage_coverage.py --max N    # exit 1 when more than N are unported

The SQLite schema itself (db.rs migrations, the *_schema.sql files) and the
SQLite-only migration tests are not statements the hub runs on SurrealDB and
are skipped.
"""
import os, re, sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'transports', 'rust', 'gd-hub')
SKIP = {os.path.join('src', 'db.rs'), os.path.join('src', 'storage', 'schema.rs'), os.path.join('src', 'storage', 'migrate.rs'),
        os.path.join('src', 'storage', 'sqlite.rs'), os.path.join('src', 'storage', 'probe_tests.rs'),
        # The migration command reads its SQLite snapshot directly.
        os.path.join('src', 'main.rs')}
KEYWORDS = re.compile(r'^\s*(SELECT|INSERT|UPDATE|DELETE|WITH|CREATE|DROP|ALTER|REPLACE)\s+\S')
ASSIGNED = re.compile(r'(?:let\s+(?:mut\s+)?|const\s+|static\s+)([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=]+)?=\s*(?:&?format!\(|String::from\()?\s*$')
# What only SurrealQL says: positional parameters, record helpers, NONE.
SURREAL = re.compile(r'\$p\d|type::record|RETURN BEFORE|RETURN VALUE|\bNONE\b|SELECT VALUE|record::id|\$id\b|\bIN \$[a-z]')
LITERAL = re.compile(r'r(#*)"(.*?)"\1|"((?:[^"\\]|\\.)*)"', re.S)


def literals(text):
    for m in LITERAL.finditer(text):
        body = m.group(2) if m.group(2) is not None else m.group(3)
        yield m.start(), m.end(), body


def classify(text):
    lits = list(literals(text))
    out = []
    first_arg_ends = set()
    for i, (start, end, body) in enumerate(lits):
        if SURREAL.search(body):
            # A twin: SurrealQL, not SQL the hub runs on SQLite.
            continue
        if KEYWORDS.match(body) and i + 1 < len(lits):
            # A pair passed to a helper: `("<sql>", "<twin>")` or `sql, twin` arguments.
            nxt = lits[i + 1]
            gap = text[end:nxt[0]].strip()
            if gap in (',', ', format!(', ',format!(') and SURREAL.search(nxt[2]):
                out.append(('ported', start, body))
                continue
        before = text[:start].rstrip()
        if before.endswith('format!('):
            before = before[: -len('format!(')].rstrip()
        if before.endswith('q('):
            first_arg_ends.add(end)
            if KEYWORDS.match(body):
                out.append(('ported', start, body))
            continue
        if before.endswith(','):
            # The twin: the argument after a first argument of q(.
            prev = before[:-1].rstrip()
            if prev.endswith(')'):
                # q(format!("..."), format!("...")): the first format! closes here.
                pass
            j = i - 1
            if j >= 0 and (lits[j][1] in first_arg_ends or text[lits[j][1]:start].strip().startswith(')')) and lits[j][1] in first_arg_ends:
                continue
        if KEYWORDS.match(body) and ('RETURN NONE' in body or '`' in body):
            # SurrealQL the one-way mirror (src/surreal.rs) writes, not a hub statement.
            continue
        if KEYWORDS.match(body):
            # A statement held in a name that a q( call uses is ported (or a twin).
            m = ASSIGNED.search(text[max(0, start - 200):start])
            if m:
                name = m.group(1)
                if re.search(r'\bq\((?:(?!\bq\().){0,400}?(\b' + re.escape(name) + r'\b|\{' + re.escape(name) + r'\})', text, re.S):
                    out.append(('ported', start, body))
                    continue
            out.append(('sqlite-only', start, body))
    return out


def main():
    listing = '--list' in sys.argv
    limit = None
    if '--max' in sys.argv:
        limit = int(sys.argv[sys.argv.index('--max') + 1])
    total = {'ported': 0, 'sqlite-only': 0}
    rows = []
    for base in ('src', 'tests', 'examples'):
        for d, _, files in os.walk(os.path.join(ROOT, base)):
            for f in sorted(files):
                if not f.endswith('.rs'):
                    continue
                path = os.path.join(d, f)
                rel = os.path.relpath(path, ROOT)
                # The storage layer itself: SurrealQL and the SQLite plumbing.
                if rel in SKIP or rel.startswith(os.path.join('src', 'storage')):
                    continue
                text = open(path, encoding='utf-8').read()
                found = classify(text)
                p = sum(1 for k, _, _ in found if k == 'ported')
                u = [(text.count('\n', 0, s) + 1, b) for k, s, b in found if k == 'sqlite-only']
                total['ported'] += p
                total['sqlite-only'] += len(u)
                if p or u:
                    rows.append((rel, p, u))
    for rel, p, u in sorted(rows, key=lambda r: -len(r[2])):
        print(f'{len(u):5d} unported {p:5d} ported  {rel}')
        if listing:
            for line, body in u:
                print(f'        {rel}:{line}: {" ".join(body.split())[:110]}')
    n = total['ported'] + total['sqlite-only']
    print(f'total: {total["ported"]} of {n} statements ported ({total["sqlite-only"]} SQLite-only)')
    if limit is not None and total['sqlite-only'] > limit:
        sys.exit(1)


if __name__ == '__main__':
    main()
