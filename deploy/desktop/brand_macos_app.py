#!/usr/bin/env python3
"""Puts a brand on the unbranded Talyon.app that GitHub builds.

The public repository builds only the unbranded app. This runs anywhere (it
needs no Mac), so a client's brand never goes through the public build:

    python deploy/desktop/brand_macos_app.py --app Talyon-macOS.zip \
        --brand-json brand.json --rcodesign rcodesign --out dist/macos

`rcodesign` is https://github.com/indygreg/apple-platform-rs. Changing anything
inside the app breaks its signature and Apple Silicon runs nothing unsigned, so
the app is signed again (ad hoc) afterwards.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import pathlib
import plistlib
import re
import shutil
import subprocess
import tempfile
import zipfile


def one_word(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9]", "", name)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--app", required=True, type=pathlib.Path)
    ap.add_argument("--brand-json", required=True, type=pathlib.Path)
    ap.add_argument("--icns", type=pathlib.Path)
    ap.add_argument("--rcodesign", default="rcodesign")
    ap.add_argument("--notes", default="")
    ap.add_argument("--out", required=True, type=pathlib.Path)
    args = ap.parse_args()

    brand = json.loads(args.brand_json.read_text(encoding="utf-8"))
    name, word = brand["name"], one_word(brand["name"])
    if not word or "/" in name:
        raise SystemExit(f"cannot name an app after {name!r}")
    base = brand["hub_url"].rstrip("/") + "/pkg/macos"
    brand["update_feed_url"] = f"{base}/latest.json"
    args.out.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory() as tmp:
        with zipfile.ZipFile(args.app) as z:
            z.extractall(tmp)
        built = next(pathlib.Path(tmp).glob("*.app"))
        app = built.rename(built.with_name(f"{name}.app"))
        contents = app / "Contents"
        shutil.rmtree(contents / "_CodeSignature", ignore_errors=True)

        plist = contents / "Info.plist"
        info = plistlib.loads(plist.read_bytes())
        (contents / "MacOS" / info["CFBundleExecutable"]).rename(contents / "MacOS" / word)
        info.update(
            CFBundleExecutable=word,
            CFBundleName=name,
            CFBundleDisplayName=name,
            CFBundleIdentifier=brand["app_id"],
            CFBundleShortVersionString=brand["app_version"],
            CFBundleVersion=str(brand["app_version_code"]),
            NSLocalNetworkUsageDescription=f"Connect to a {name} desk on your own network.",
        )
        resources = contents / "Resources"
        resources.mkdir(parents=True, exist_ok=True)
        if args.icns:
            shutil.copyfile(args.icns, resources / "AppIcon.icns")
            info["CFBundleIconFile"] = "AppIcon"
        plist.write_bytes(plistlib.dumps(info))
        for key in ("logo_path", "wordmark_path"):
            if brand.get(key):
                src = args.brand_json.parent / brand[key]
                shutil.copyfile(src, resources / src.name)
                brand[key] = src.name
        (resources / "brand.json").write_text(json.dumps(brand, indent=2) + "\n", encoding="utf-8")

        subprocess.run([args.rcodesign, "sign", "--code-signature-flags", "runtime", str(app)], check=True)

        out = args.out / f"{word}-macOS.zip"
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for path in [app, *sorted(app.rglob("*"))]:
                rel = path.relative_to(tmp).as_posix()
                entry = zipfile.ZipInfo(rel + "/" * path.is_dir(), datetime.datetime.now().timetuple()[:6])
                entry.create_system = 3  # Unix, so the file modes below count
                entry.compress_type = zipfile.ZIP_DEFLATED
                runs = path.is_dir() or path.parent.name == "MacOS"
                entry.external_attr = ((0o040000 if path.is_dir() else 0o100000) | (0o755 if runs else 0o644)) << 16
                z.writestr(entry, b"" if path.is_dir() else path.read_bytes())

    data = out.read_bytes()
    feed = {
        "brand": brand["id"],
        "publisher": brand["publisher"],
        "platform": "macos",
        "arch": "universal",
        "version": brand["app_version"],
        "version_code": brand["app_version_code"],
        "published_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "mandatory": False,
        "min_supported_version_code": 10000,
        "release_notes": args.notes,
        "installer_type": "macos_zip",
        "url": f"{base}/{out.name}",
        "sha256": hashlib.sha256(data).hexdigest(),
        "size": len(data),
    }
    (args.out / "latest.json").write_text(json.dumps(feed, indent=2) + "\n", encoding="utf-8")
    print(f"{out}  {feed['sha256']}")


if __name__ == "__main__":
    main()
