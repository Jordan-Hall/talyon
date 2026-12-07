"""Merge the reviewed candidate profile into a LOCAL settings JSON file. No network calls."""
import argparse
import json
import os
from pathlib import Path


def merge(settings: dict, profile: list[dict], enable: bool = False) -> dict:
    out = json.loads(json.dumps(settings, allow_nan=False))
    if not isinstance(out, dict) or not isinstance(out.get("strategies", []), list):
        raise ValueError("Expected engine settings with a strategies array")
    existing = out.setdefault("strategies", [])
    ids = {s["id"] for s in existing}
    if len(ids) != len(existing):
        raise ValueError("Existing strategies contain duplicate IDs")
    for entry in profile:
        if entry["id"] in ids:
            raise ValueError(f"Refusing to overwrite existing strategy {entry['id']}")
        ids.add(entry["id"])
        record = json.loads(json.dumps(entry, allow_nan=False))
        record["enabled"] = enable
        existing.append(record)
    # Continue evaluating after a daily target; this does not disable a manual
    # pause, stale-data rejection, broker constraints or supervision controls.
    out.setdefault("daily_target", {})["mode"] = "continue"
    return out


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--enable", action="store_true", help="Enable candidate strategies in the output file only")
    args = parser.parse_args()
    if args.settings.resolve() == args.output.resolve():
        parser.error("Use a different output file so the original settings remain intact")
    root = Path(__file__).resolve().parents[1]
    try:
        settings = json.loads(args.settings.read_text())
        profile = json.loads((root / "config/deterministic-native.strategies.json").read_text())
        result = merge(settings, profile, args.enable)
        # Avoid creating a world-readable copy of settings containing bearer tokens.
        fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w") as stream:
            stream.write(json.dumps(result, indent=2, allow_nan=False)+"\n")
    except (OSError, ValueError, TypeError, KeyError) as exc:
        parser.exit(1, f"Profile merge failed: {exc}\n")


if __name__ == "__main__":
    main()
