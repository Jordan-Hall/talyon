#!/usr/bin/env python3
"""
White-Label Desktop Brand Packager (Windows WinUI 3 · macOS SwiftUI · Linux GTK4).

Reads any client brand entry from `design/tokens.json` (the same single source of
truth used by Android, iOS, and gd-hub) and generates a clean, self-contained brand
overlay directory (`brand.json`, `brand-logo.png`, `brand-wordmark.png`, and OS
installer/bundle metadata) without leaking any private brand into the public
open-core `desktop/` tree.

Examples:
    python deploy/desktop/brand_desktop.py --list
    python deploy/desktop/brand_desktop.py --brand tmt --out dist/desktop-brands/tmt
    python deploy/desktop/brand_desktop.py --brand golddesk --out dist/desktop-brands/talyon
"""
from __future__ import annotations

import argparse
import json
import pathlib
import re
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
TOKENS_PATH = ROOT / "design" / "tokens.json"
DEFAULT_HUB_URL = "https://api.talyon.example"


def load_tokens() -> dict:
    return json.loads(TOKENS_PATH.read_text(encoding="utf-8"))


def slugify(value: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-") or "desktop"


def resolve_optional_png(raw: str | None) -> pathlib.Path | None:
    if not raw:
        return None
    # Strip trailing human notes in tokens.json (e.g. "design/brands/tmt/foo.png (upload in...)")
    token = raw.strip().split()[0]
    p = ROOT / token
    return p if p.is_file() else None


def build_brand_bundle(brand_id: str, out_dir: pathlib.Path, hub_url: str) -> dict:
    tokens = load_tokens()
    brands = tokens.get("brands", [])
    entry = next(
        (b for b in brands if b.get("id") == brand_id or b.get("hubTenant") == brand_id),
        None,
    )
    if entry is None:
        avail = ", ".join(b.get("id", "?") for b in brands)
        raise SystemExit(f"Unknown brand '{brand_id}'. Available in design/tokens.json: {avail}")

    out_dir.mkdir(parents=True, exist_ok=True)
    bid = entry["id"]
    name = entry["name"]
    hub_tenant = entry.get("hubTenant") or bid
    suffix = (entry.get("android") or {}).get("applicationIdSuffix") or ""
    app_id = f"com.talyon.desktop{suffix}" if suffix else "com.talyon.desktop"
    accent = entry["accent"]
    symbols = (entry.get("android") or {}).get("symbols") or ["XAUUSD", "BTCUSD", "EURUSD"]

    assets = entry.get("assets") or {}
    logo_src = resolve_optional_png(assets.get("hubLogo"))
    wordmark_src = resolve_optional_png(assets.get("wordmark"))

    logo_rel = None
    if logo_src:
        shutil.copy2(logo_src, out_dir / "brand-logo.png")
        logo_rel = "brand-logo.png"

    wordmark_rel = None
    if wordmark_src:
        shutil.copy2(wordmark_src, out_dir / "brand-wordmark.png")
        wordmark_rel = "brand-wordmark.png"

    # The app's own icon: .ico for Windows, a 1024 px square for Mac and Linux.
    for name_of in ("app.ico", "app-icon.png"):
        art = ROOT / "design" / "brands" / bid / name_of
        if art.is_file():
            shutil.copy2(art, out_dir / name_of)

    brand_doc = {
        "id": bid,
        "name": name,
        "publisher": name,
        "website_url": "https://talyon.example",
        "update_feed_url": f"{hub_url.rstrip('/')}/pkg/windows/latest.json",
        "app_version": "1.0.2",
        "app_version_code": 10002,
        "hub_tenant": hub_tenant,
        "hub_url": hub_url.rstrip("/"),
        "app_id": app_id,
        "customer_app": bool(entry.get("customerApp", True)),
        "accent_dark": accent["dark"],
        "on_accent_dark": accent["onDark"],
        "accent_light": accent["light"],
        "on_accent_light": accent["onLight"],
        "colour_blind_default": bool((entry.get("defaults") or {}).get("colourBlind", False)),
        "symbols": symbols,
        "logo_path": logo_rel,
        "wordmark_path": wordmark_rel,
    }
    (out_dir / "brand.json").write_text(json.dumps(brand_doc, indent=2) + "\n", encoding="utf-8")

    # Linux .desktop launcher metadata
    desktop_slug = slugify(name)
    desktop_entry = (
        "[Desktop Entry]\n"
        "Type=Application\n"
        f"Name={name}\n"
        f"Comment={name} Native Trading Desktop\n"
        "Exec=talyon-desktop\n"
        f"Icon={desktop_slug}\n"
        "Categories=Finance;Office;\n"
        "Terminal=false\n"
        f"StartupWMClass={app_id}\n"
    )
    (out_dir / f"{desktop_slug}.desktop").write_text(desktop_entry, encoding="utf-8")

    # Windows Inno Setup / MSIX branding properties
    win_props = {
        "AppName": name,
        "Publisher": name,
        "PublisherUrl": "https://talyon.example",
        "AppId": app_id,
        "BrandId": bid,
        "HubTenant": hub_tenant,
        "OutputBaseFilename": f"{desktop_slug}-setup-x64",
    }
    (out_dir / "windows-brand.json").write_text(json.dumps(win_props, indent=2) + "\n", encoding="utf-8")

    # macOS Info.plist override metadata
    mac_props = {
        "CFBundleDisplayName": name,
        "CFBundleName": name,
        "CFBundleIdentifier": app_id,
        "BrandId": bid,
    }
    (out_dir / "macos-brand.json").write_text(json.dumps(mac_props, indent=2) + "\n", encoding="utf-8")

    return brand_doc


def main() -> int:
    ap = argparse.ArgumentParser(description="Package white-label desktop brand overlays from design/tokens.json")
    ap.add_argument("--list", action="store_true", help="List available brands in design/tokens.json")
    ap.add_argument("--brand", help="Brand id or hubTenant from design/tokens.json (e.g. tmt, golddesk)")
    ap.add_argument("--out", help="Output overlay directory (default: dist/desktop-brands/<brand>)")
    ap.add_argument("--hub-url", default=DEFAULT_HUB_URL, help="Hub API URL stamped into brand.json")
    args = ap.parse_args()

    if args.list:
        tokens = load_tokens()
        for b in tokens.get("brands", []):
            print(f"{b['id']:12s}  tenant={b.get('hubTenant', b['id']):10s}  name={b['name']}  accent={b['accent']['dark']}")
        return 0

    if not args.brand:
        ap.error("--brand is required (or pass --list)")

    out = pathlib.Path(args.out) if args.out else (ROOT / "dist" / "desktop-brands" / args.brand)
    doc = build_brand_bundle(args.brand, out, args.hub_url)
    print(f"Generated white-label desktop brand overlay for '{doc['name']}' ({doc['id']}) -> {out}")
    print(f"  Windows: ./desktop/windows/build-windows.ps1 -BrandDir \"{out}\"")
    print(f"  macOS:   ./desktop/macos/scripts/build-macos.sh --brand-dir \"{out}\"")
    print(f"  Linux:   ./desktop/linux/packaging/build-linux.sh --brand-dir \"{out}\"")
    return 0


if __name__ == "__main__":
    sys.exit(main())
