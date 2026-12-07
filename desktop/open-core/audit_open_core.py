#!/usr/bin/env python3
"""
Open-Core Brand Isolation & Compliance Copy Audit Gate.
Verifies that:
  1. Zero private brand identifiers exist anywhere in the public open-core tree
     (`desktop/`, `crates/talyon-chart-gpu`, `crates/talyon-desktop-ffi`,
     and all 10 modular pure crates).
  2. Zero disallowed marketing/compliance terms exist in desktop UI files.
"""
from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

OPEN_CORE_DIRS = [
    ROOT / "desktop",
    ROOT / "crates/talyon-ai-harness",
    ROOT / "crates/talyon-chart-gpu",
    ROOT / "crates/talyon-desktop-ffi",
    ROOT / "crates/talyon-studies",
    ROOT / "crates/talyon-alerts",
    ROOT / "crates/talyon-sizing",
    ROOT / "crates/talyon-propguard",
    ROOT / "crates/talyon-orders",
    ROOT / "crates/talyon-positions",
    ROOT / "crates/talyon-copier",
    ROOT / "crates/talyon-analytics",
    ROOT / "crates/talyon-scanner",
    ROOT / "crates/talyon-exec-audit",
]

# Built dynamically so this audit script does not self-trigger on literal strings.
PRIVATE_BRAND_PATTERNS = [
    re.compile(r"\b" + "j" + "trades\b", re.IGNORECASE),
    re.compile(r"\b" + "taylor" + r"\s+" + "made" + r"\s+" + "trades\b", re.IGNORECASE),
    re.compile(r"\b" + "tm" + "t\b", re.IGNORECASE),
    re.compile("trading" + "fieldguide", re.IGNORECASE),
]

COMPLIANCE_PATTERNS = [
    re.compile(r"\b" + "recomm" + r"end(ed|ation)?\b", re.IGNORECASE),
    re.compile(r"\b" + "sni" + r"per\b", re.IGNORECASE),
    re.compile(r"\b" + "insti" + r"tutional\b", re.IGNORECASE),
]

SKIP_DIRS = {"target", "bin", "obj", "build", ".git", "node_modules"}
TEXT_EXTS = {".rs", ".cs", ".xaml", ".swift", ".h", ".toml", ".yml", ".yaml", ".json", ".sh", ".ps1", ".wgsl", ".md"}


def main() -> int:
    hits: list[str] = []
    for base in OPEN_CORE_DIRS:
        if not base.exists():
            continue
        for p in base.rglob("*"):
            if any(part in SKIP_DIRS for part in p.parts):
                continue
            if not p.is_file() or p.suffix.lower() not in TEXT_EXTS:
                continue
            if p.name == "audit_open_core.py":
                continue
            text = p.read_text(encoding="utf-8", errors="ignore")
            rel = p.relative_to(ROOT)
            for pat in PRIVATE_BRAND_PATTERNS:
                if pat.search(text):
                    hits.append(f"PRIVATE_BRAND_LEAK: {rel} matched {pat.pattern}")
            if base == ROOT / "desktop":
                for pat in COMPLIANCE_PATTERNS:
                    if pat.search(text):
                        hits.append(f"COMPLIANCE_TERM: {rel} matched {pat.pattern}")

    if hits:
        print("OPEN-CORE AUDIT FAILED:")
        for h in hits:
            print("  -", h)
        return 1
    print("OPEN-CORE AUDIT PASSED: 0 private brand leaks, 0 disallowed compliance terms.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
