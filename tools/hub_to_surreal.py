"""Copy the hub's brands, people and MT5 accounts from its SQLite store into SurrealDB.

    python tools/hub_to_surreal.py --sqlite hub.db --env secrets/surrealdb.env [--apply-schema]
        [--only talyon,tmt] [--slug-prefix test-] [--dry-run]
    python tools/hub_to_surreal.py --make-fixture scratch/hub-fixture.db
    python tools/hub_to_surreal.py --env secrets/surrealdb.env --delete-prefix test-

What is copied (stage 1 of docs/superpowers/specs/2026-09-30-trader-platform-design.md):

* tenants -> brand:<id>, each non-platform tenant a child of its parent (the platform unless it names one)
  brand (brand->parent_of->brand, fee_share 0: nothing is charged);
* users -> user, matched on (brand, email); the hub role is mapped to
  member / staff / owner and kept as hub_role;
* mt5_accounts -> mt5_account, matched on (server, login), with
  user->uses->mt5_account. Login, server, broker and mode only.

Never copied: password hashes, two-factor secrets, recovery codes, tokens,
native profiles, bot tokens. Sign-in stays on the hub's SQLite store.

Every write is an UPSERT on the natural key, so a second run changes
nothing. The SQLite file is opened read-only. Credentials come from the env
file (or SURREAL_* in the environment) and are never printed.

--slug-prefix writes every brand as <prefix><tenant id> with "TEST " before
its name, for trial runs against a real database; --delete-prefix removes
those brands and everything hanging off them again.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import sqlite3
import sys
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
HUB = REPO / "transports" / "rust" / "gd-hub"
SCHEMA_DIR = HUB / "surreal"
SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{1,59}$")
ENV_KEYS = ("SURREAL_HTTP", "SURREAL_HUB_USER", "SURREAL_HUB_PASS", "SURREAL_NS", "SURREAL_DB")

# ---- SurrealDB ---------------------------------------------------------------


class Surreal:
    """POSTs SurrealQL to /sql as the hub's system user."""

    def __init__(self, env: dict[str, str]):
        missing = [k for k in ENV_KEYS if not env.get(k)]
        if missing:
            sys.exit(f"missing {', '.join(missing)}")
        self.url = env["SURREAL_HTTP"].rstrip("/") + "/sql"
        token = base64.b64encode(f"{env['SURREAL_HUB_USER']}:{env['SURREAL_HUB_PASS']}".encode()).decode()
        self.headers = {
            "Authorization": "Basic " + token,
            "Accept": "application/json",
            "Surreal-Auth-NS": env["SURREAL_NS"],
            "Surreal-NS": env["SURREAL_NS"],
            "Surreal-DB": env["SURREAL_DB"],
        }

    def run(self, sql: str) -> list:
        """Every statement's result; raises if any statement failed."""
        req = urllib.request.Request(self.url, data=sql.encode(), method="POST", headers=self.headers)
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                out = json.load(r)
        except urllib.error.HTTPError as e:
            # The body names the query problem; it never echoes the credentials.
            raise RuntimeError(f"HTTP {e.code}: {e.read().decode(errors='replace')[:500]}") from None
        bad = [(i, r["result"]) for i, r in enumerate(out) if r.get("status") != "OK"]
        if bad:
            raise RuntimeError("; ".join(f"statement {i + 1}: {msg}" for i, msg in bad))
        return [r["result"] for r in out]


def load_env(path: str | None) -> dict[str, str]:
    env = {k: os.environ[k] for k in ENV_KEYS if k in os.environ}
    if path:
        for line in Path(path).read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                env.setdefault(k.strip(), v.strip().strip('"').strip("'"))
    return env


def lit(v) -> str:
    """A SurrealQL literal. JSON strings, numbers, bools and null parse as SurrealQL."""
    return "NONE" if v is None else json.dumps(v, ensure_ascii=False)


def when(ms: int | None) -> str:
    ms = ms or 0
    iso = datetime.fromtimestamp(ms / 1000, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%fZ")
    return f"<datetime>{lit(iso)}"


def brand_id(slug: str) -> str:
    if not SLUG.match(slug):
        raise ValueError(f"not a brand slug: {slug!r}")
    return f"brand:`{slug}`"


# ---- reading the hub -----------------------------------------------------------


def role_of(hub_role: str, has_caps: bool) -> str:
    """The platform role for a hub role key. A custom role with capabilities is staff."""
    if hub_role == "owner":
        return "owner"
    if hub_role in ("admin", "staff"):
        return "staff"
    if hub_role == "customer":
        return "member"
    return "staff" if has_caps else "member"


def read_hub(path: str) -> dict:
    """Tenants, users and accounts, read-only. No secret column is selected."""
    c = sqlite3.connect(Path(path).resolve().as_uri() + "?mode=ro", uri=True)
    c.row_factory = sqlite3.Row
    # A reseller's sub-brand names its parent (hub migration 33); older hubs have no column.
    has_parent = any(r[1] == "parent_id" for r in c.execute("PRAGMA table_info(tenants)"))
    parent = "parent_id" if has_parent else "NULL AS parent_id"
    tenants = [dict(r) for r in c.execute(
        f"SELECT id, name, accent, status, registration, platform, created_ms, {parent} FROM tenants ORDER BY platform DESC, id")]
    users = [dict(r) for r in c.execute(
        """SELECT u.id, u.tenant_id, u.email, u.name, u.status, u.member_status, u.created_ms,
                  r.key AS hub_role,
                  EXISTS (SELECT 1 FROM role_caps rc WHERE rc.role_id = r.id) AS has_caps
           FROM users u JOIN roles r ON r.id = u.role_id ORDER BY u.id""")]
    accounts = [dict(r) for r in c.execute(
        "SELECT user_id, login, server, broker, mode, created_ms FROM mt5_accounts ORDER BY id")]
    c.close()
    return {"tenants": tenants, "users": users, "accounts": accounts}


# ---- writing SurrealDB ---------------------------------------------------------


def brand_sql(t: dict, slug: str, name: str) -> str:
    b = brand_id(slug)
    # Switches and domain are the brand owner's: never overwritten here.
    return (
        f"UPSERT {b} MERGE {{ name: {lit(name)}, slug: {lit(slug)}, "
        f"colours: {{ primary: {lit(t['accent'])} }}, status: {lit(t['status'])}, "
        f"registration: {lit(t['registration'])}, platform: {lit(bool(t['platform']))}, "
        f"created: {when(t['created_ms'])} }} RETURN NONE;"
    )


def parent_sql(parent_slug: str, child_slug: str) -> str:
    p, ch = brand_id(parent_slug), brand_id(child_slug)
    return (
        f"IF count(SELECT id FROM parent_of WHERE out = {ch}) = 0 {{ "
        f"RELATE {p}->parent_of->{ch} SET fee_share = 0dec RETURN NONE; }};"
    )


def user_sql(u: dict, slug: str, accounts: list[dict]) -> str:
    """One user and their accounts, as one transaction."""
    b = brand_id(slug)
    email = u["email"].strip().lower()
    status = "disabled" if u["status"] == "disabled" or u["member_status"] == "removed" else "active"
    fields = (
        f"brand = {b}, email = {lit(email)}, name = {lit(u['name'])}, "
        f"role = {lit(role_of(u['hub_role'], bool(u['has_caps'])))}, hub_role = {lit(u['hub_role'])}, "
        f"hub_id = {lit(u['id'])}, status = {lit(status)}, created = {when(u['created_ms'])}"
    )
    out = [
        "BEGIN;",
        f"LET $u = (UPSERT user SET {fields} WHERE brand = {b} AND email = {lit(email)} RETURN id)[0].id;",
    ]
    # An old account row added by login alone has no server yet; the
    # schema needs both halves of the key, so it waits (as the hub's mirror does).
    for a in (a for a in accounts if a["server"] and a["login"] > 0):
        t = when(a["created_ms"])
        key = f"server = {lit(a['server'])} AND login = {lit(a['login'])}"
        out += [
            f"LET $a = (UPSERT mt5_account SET login = {lit(a['login'])}, server = {lit(a['server'])}, "
            f"broker = {lit(a['broker'])}, mode = {lit(a['mode'])}, "
            f"first_seen = IF first_seen = NONE OR first_seen > {t} THEN {t} ELSE first_seen END, "
            f"last_seen = IF last_seen = NONE OR last_seen < {t} THEN {t} ELSE last_seen END "
            f"WHERE {key} RETURN id)[0].id;",
            f"IF count(SELECT id FROM uses WHERE in = $u AND out = $a) = 0 {{ "
            f"RELATE $u->uses->$a SET first_seen = {t}, last_seen = {t} RETURN NONE; }};",
        ]
    out.append("COMMIT;")
    return "\n".join(out)


def migrate(hub: dict, only: set[str] | None, prefix: str) -> list[str]:
    """The SurrealQL requests, in order: brands, the tree, then each user."""
    platform = next((t["id"] for t in hub["tenants"] if t["platform"]), None)
    tenants = [t for t in hub["tenants"] if only is None or t["id"] in only]
    chosen = {t["id"] for t in tenants}
    slug = {t["id"]: prefix + t["id"] for t in tenants}
    name = {t["id"]: ("TEST " if prefix else "") + t["name"] for t in tenants}

    reqs = ["\n".join(brand_sql(t, slug[t["id"]], name[t["id"]]) for t in tenants)]
    # Each brand under its own parent; the platform when it names none.
    tree = []
    for t in tenants:
        parent = t.get("parent_id") or platform
        if t["id"] != platform and parent in chosen:
            tree.append(parent_sql(slug[parent], slug[t["id"]]))
    if tree:
        reqs.append("\n".join(tree))
    by_user: dict[int, list[dict]] = {}
    for a in hub["accounts"]:
        by_user.setdefault(a["user_id"], []).append(a)
    for u in hub["users"]:
        if u["tenant_id"] in chosen:
            reqs.append(user_sql(u, slug[u["tenant_id"]], by_user.get(u["id"], [])))
    return reqs


def delete_prefix_sql(prefix: str) -> str:
    """Brands whose slug starts with prefix, their users and edges, and accounts left unused."""
    p = lit(prefix)
    return "\n".join([
        f"LET $b = SELECT VALUE id FROM brand WHERE string::starts_with(slug, {p});",
        "LET $u = SELECT VALUE id FROM user WHERE brand IN $b;",
        "LET $a = array::distinct(SELECT VALUE out FROM uses WHERE in IN $u);",
        # Accounts someone outside these brands also uses are kept.
        "LET $kept = SELECT VALUE out FROM uses WHERE out IN $a AND in NOT IN $u;",
        "LET $gone = array::complement($a, $kept);",
        "DELETE markup WHERE chart.brand IN $b RETURN NONE;",
        "DELETE chart WHERE brand IN $b RETURN NONE;",
        "DELETE offers WHERE in IN $b RETURN NONE;",
        "DELETE provides WHERE in IN $u RETURN NONE;",
        "DELETE uses WHERE in IN $u RETURN NONE;",
        "DELETE follows WHERE in IN $u OR out IN $u RETURN NONE;",
        "DELETE mt5_account WHERE id IN $gone RETURN NONE;",
        "DELETE user WHERE id IN $u RETURN NONE;",
        "DELETE parent_of WHERE in IN $b OR out IN $b RETURN NONE;",
        "DELETE brand WHERE id IN $b RETURN NONE;",
        "RETURN { brands: count($b), users: count($u), accounts: count($gone) };",
    ])


def counts_sql() -> str:
    tables = ["brand", "parent_of", "user", "follows", "mt5_account", "uses", "channel", "offers", "provides",
              "signal", "chart", "markup"]
    return "RETURN { " + ", ".join(f"{t}: count(SELECT id FROM {t})" for t in tables) + " };"


# ---- synthetic hub for trial runs -----------------------------------------------


def hub_migrations() -> list[str]:
    """gd-hub's own SQLite migrations, verbatim from db.rs."""
    src = (HUB / "src" / "db.rs").read_text(encoding="utf-8")
    body = src[src.index("const MIGRATIONS"):src.index("];", src.index("const MIGRATIONS"))]
    # Inline r#"…"# blocks and include_str!("….sql") files, in their order.
    out = []
    for inline, included in re.findall(r'r#"(.*?)"#|include_str!\("([^"]+)"\)', body, re.S):
        out.append(inline if not included else (HUB / "src" / included).read_text(encoding="utf-8"))
    return out


def make_fixture(path: str) -> None:
    """A hub.db built from gd-hub's migrations, with synthetic tenants, users and accounts."""
    p = Path(path)
    if p.exists():
        p.unlink()
    c = sqlite3.connect(p)
    for i, sql in enumerate(hub_migrations(), 1):
        c.executescript(sql)
        c.execute(f"PRAGMA user_version = {i}")
    now = 1_790_000_000_000
    c.execute("INSERT INTO tenants (id, name, accent, created_ms) VALUES ('zzalpha', 'Alpha Signals', '#3366CC', ?)", (now,))
    c.execute("INSERT INTO tenants (id, name, registration, created_ms) VALUES ('zzbeta', 'Beta Desk', 'closed', ?)", (now,))
    roles = {}
    for tenant in ("talyon", "zzalpha", "zzbeta"):
        for key, caps in (("owner", ["users.manage"]), ("admin", ["users.manage"]), ("staff", ["users.view"]),
                          ("customer", []), ("analyst", ["accounts.view"])):
            cur = c.execute("INSERT INTO roles (tenant_id, key, name, builtin, created_ms) VALUES (?, ?, ?, 1, ?)",
                            (tenant, key, key.title(), now))
            roles[tenant, key] = cur.lastrowid
            for cap in caps:
                c.execute("INSERT INTO role_caps (role_id, cap) VALUES (?, ?)", (cur.lastrowid, cap))
    users = [
        ("talyon", "owner@example.test", "Platform Owner", "owner", "active"),
        ("zzalpha", "Boss@Example.Test", "Alpha Owner", "owner", "active"),
        ("zzalpha", "helper@example.test", "Alpha Admin", "admin", "active"),
        ("zzalpha", "analyst@example.test", "Alpha Analyst", "analyst", "active"),
        ("zzalpha", "member@example.test", "Alpha Member", "customer", "active"),
        ("zzalpha", "gone@example.test", "Removed Member", "customer", "removed"),
        # Same email as in zzalpha: a different person in a different brand.
        ("zzbeta", "member@example.test", "Beta Member", "customer", "active"),
    ]
    ids = {}
    for tenant, email, name, role, member_status in users:
        cur = c.execute(
            """INSERT INTO users (tenant_id, email, name, password_hash, role_id, member_status, created_ms,
                                  totp_secret, totp_enabled)
               VALUES (?, ?, ?, 'fixture-hash-must-not-be-copied', ?, ?, ?, x'00', 1)""",
            (tenant, email, name, roles[tenant, role], member_status, now))
        ids[tenant, email.lower()] = cur.lastrowid
    accounts = [
        ("zzalpha", "member@example.test", 900000101, "TEST-Demo", "TestBroker", "demo", now),
        ("zzalpha", "member@example.test", 900000102, "TEST-Live", "TestBroker", "real", now + 86_400_000),
        # One broker account claimed in two brands: one mt5_account, two uses edges.
        ("zzbeta", "member@example.test", 900000101, "TEST-Demo", "TestBroker", "demo", now + 3_600_000),
        ("zzalpha", "boss@example.test", 900000201, "TEST-Live", "", "real", now),
    ]
    for tenant, email, login, server, broker, mode, at in accounts:
        c.execute("INSERT INTO mt5_accounts (tenant_id, user_id, login, server, broker, mode, created_ms) VALUES (?,?,?,?,?,?,?)",
                  (tenant, ids[tenant, email], login, server, broker, mode, at))
    c.commit()
    c.close()


# ---- CLI -------------------------------------------------------------------------


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--sqlite", help="the hub's SQLite file (opened read-only)")
    ap.add_argument("--env", help="env file with SURREAL_HTTP, SURREAL_HUB_USER/PASS, SURREAL_NS, SURREAL_DB")
    ap.add_argument("--apply-schema", action="store_true", help="apply gd-hub/surreal/*.surql first")
    ap.add_argument("--only", help="comma-separated tenant ids to copy (default all)")
    ap.add_argument("--slug-prefix", default="", help="write brands as <prefix><tenant>, named 'TEST ...'")
    ap.add_argument("--dry-run", action="store_true", help="print the SurrealQL instead of running it")
    ap.add_argument("--make-fixture", metavar="PATH", help="build a synthetic hub.db and exit")
    ap.add_argument("--delete-prefix", metavar="PREFIX", help="delete brands with this slug prefix and exit")
    ap.add_argument("--counts", action="store_true", help="print row counts per table and exit")
    a = ap.parse_args(argv)

    if a.make_fixture:
        make_fixture(a.make_fixture)
        print(f"fixture written: {a.make_fixture}")
        return 0

    db = None if a.dry_run else Surreal(load_env(a.env))
    if a.counts:
        print(json.dumps(db.run(counts_sql())[0], sort_keys=True))
        return 0
    if a.delete_prefix:
        if len(a.delete_prefix) < 3:
            sys.exit("--delete-prefix must be at least 3 characters")
        print("deleted", json.dumps(db.run(delete_prefix_sql(a.delete_prefix))[-1]))
        return 0
    if not a.sqlite:
        ap.error("--sqlite is required")
    if a.apply_schema:
        for f in sorted(SCHEMA_DIR.glob("*.surql")):
            if a.dry_run:
                print(f"-- would apply {f.name}")
            else:
                db.run(f.read_text(encoding="utf-8"))
                print(f"applied {f.name}")

    hub = read_hub(a.sqlite)
    only = set(a.only.split(",")) if a.only else None
    reqs = migrate(hub, only, a.slug_prefix)
    failed = 0
    for sql in reqs:
        if a.dry_run:
            print(sql)
            continue
        try:
            db.run(sql)
        except RuntimeError as e:
            failed += 1
            print(f"FAILED: {e}", file=sys.stderr)
    if not a.dry_run:
        print(f"{len(reqs)} requests, {failed} failed")
        print(json.dumps(db.run(counts_sql())[0], sort_keys=True))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
