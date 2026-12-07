"""Export a configured native account profile for Android, without its password."""
import argparse
import json
from pathlib import Path


def export(profile: Path, address: str, output: Path) -> None:
    from urllib.parse import urlsplit

    data = json.loads(profile.read_text(encoding="utf-8-sig"))
    if set(data) != {"client_build", "server_build", "environment", "account"}:
        raise ValueError("Expected a current metadata-only native login profile")
    if data["client_build"] != 6182:
        raise ValueError("Android currently supports native client build 6182")
    identity = data["account"]
    if not identity.get("login") or not identity.get("server"):
        raise ValueError("Profile requires an account and server identity")
    # The desk keeps the broker's access points as a comma-separated list; the
    # native session tries them in turn, so each one must be a host:port.
    for part in address.split(","):
        endpoint = urlsplit("tcp://" + part.strip())
        if not endpoint.hostname or not endpoint.port or endpoint.username or endpoint.path or endpoint.query or endpoint.fragment:
            raise ValueError("Address must be broker-host:port, or several separated by commas")
    bundle = json.dumps({"address": address, "profile": data}, indent=2)
    if len(bundle.encode()) > 64 * 1024:
        raise ValueError("Connection bundle is too large")
    # Refuse to replace another account's exported profile accidentally.
    with output.open("x", encoding="utf-8") as stream:
        stream.write(bundle + "\n")
    print(f"Exported account {identity['login']} on {identity['server']} to {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--address", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    export(args.profile, args.address, args.output)
