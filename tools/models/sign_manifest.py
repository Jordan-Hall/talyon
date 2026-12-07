#!/usr/bin/env python3
"""Build and sign the on-device model manifest (needs the `cryptography` package).

Folder layout (one sub-folder per model id):

    models-to-publish/
      tiny-voca/
        model.json                  {"version": "2", "files_as": {"tiny-voca-model-v2.onnx": "tiny-voca-model.onnx"}}
        tiny-voca-model-v2.onnx
        tiny-voca-lexicon.tsv
      moonshine/
        model.json                  {"version": "1"}
        ...

model.json has "version" (dotted numbers, e.g. "2" or "1.1"; the app never goes backwards) and, optionally,
"files_as": a map from a file's name in the folder (and on the hub) to the name the app calls it. The app looks
files up by those names, so tiny-voca must still provide tiny-voca-model.onnx and tiny-voca-lexicon.tsv, moonshine
moonshine-v2-encoder.ort, moonshine-v2-decoder.ort and moonshine-v2-tokens.txt, whatever they are called on the hub.

Usage:
    sign_manifest.py --new-key [--key PATH]            make a keypair (refuses to overwrite)
    sign_manifest.py FOLDER [--out DIR] [--key PATH]   write manifest.json and manifest.json.sig into DIR (default FOLDER)
    sign_manifest.py --verify DIR [--key PATH]         check DIR/manifest.json against DIR/manifest.json.sig and the key

The private key is a PKCS#8 PEM at --key (default secrets/models/manifest-ed25519.key); the public key is written
next to it as <key>.pub (raw 32 bytes, base64). The signature is the raw 64-byte Ed25519 signature over the exact
bytes of manifest.json. Nothing is uploaded: copy the files to the hub by hand (docs/HANDOVER.md).
"""
import argparse
import base64
import hashlib
import json
import sys
from pathlib import Path

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

DEFAULT_KEY = Path(__file__).resolve().parents[2] / "secrets" / "models" / "manifest-ed25519.key"


def raw_public(pub: Ed25519PublicKey) -> bytes:
    return pub.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


def fingerprint(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def new_key(path: Path) -> None:
    if path.exists():
        sys.exit(f"{path} exists; not overwriting it")
    path.parent.mkdir(parents=True, exist_ok=True)
    key = Ed25519PrivateKey.generate()
    path.write_bytes(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    raw = raw_public(key.public_key())
    Path(str(path) + ".pub").write_text(base64.b64encode(raw).decode() + "\n")
    print(f"private key: {path}")
    print(f"public key (base64, for ModelManifestKey.PUBLIC_BASE64): {base64.b64encode(raw).decode()}")
    print(f"public key SHA-256 fingerprint: {fingerprint(raw)}")


def load_key(path: Path) -> Ed25519PrivateKey:
    if not path.is_file():
        sys.exit(f"no private key at {path} (make one with --new-key)")
    key = serialization.load_pem_private_key(path.read_bytes(), password=None)
    if not isinstance(key, Ed25519PrivateKey):
        sys.exit("that is not an Ed25519 key")
    return key


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def build(folder: Path) -> bytes:
    models = []
    for mdir in sorted(p for p in folder.iterdir() if p.is_dir()):
        cfg_path = mdir / "model.json"
        if not cfg_path.is_file():
            sys.exit(f"{mdir.name}: missing model.json")
        cfg = json.loads(cfg_path.read_text(encoding="utf-8"))
        version = str(cfg.get("version", "")).strip()
        if not version or not all(part.isdigit() for part in version.split(".")):
            sys.exit(f"{mdir.name}: version must be dotted numbers, got {version!r}")
        files_as = cfg.get("files_as", {})
        files = []
        for f in sorted(p for p in mdir.iterdir() if p.is_file() and p.name != "model.json"):
            entry = {"name": files_as.get(f.name, f.name), "size": f.stat().st_size, "sha256": sha256_file(f)}
            if entry["name"] != f.name:
                entry["path"] = f.name
            if entry["size"] == 0:
                sys.exit(f"{f} is empty")
            files.append(entry)
        if not files:
            sys.exit(f"{mdir.name}: no files")
        unknown = set(files_as) - {f.name for f in mdir.iterdir()}
        if unknown:
            sys.exit(f"{mdir.name}: files_as names files that are not there: {sorted(unknown)}")
        models.append({"id": mdir.name, "version": version, "files": files})
    if not models:
        sys.exit("no model folders found")
    return (json.dumps({"format": 1, "models": models}, indent=2) + "\n").encode("utf-8")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("folder", nargs="?", help="folder with one sub-folder per model")
    ap.add_argument("--key", type=Path, default=DEFAULT_KEY, help=f"private key path (default {DEFAULT_KEY})")
    ap.add_argument("--out", type=Path, help="where to write manifest.json and .sig (default: the folder)")
    ap.add_argument("--new-key", action="store_true", help="make a new keypair at --key")
    ap.add_argument("--verify", type=Path, metavar="DIR", help="verify DIR/manifest.json with the key's public half")
    a = ap.parse_args()

    if a.new_key:
        return new_key(a.key)
    if a.verify:
        pub = load_key(a.key).public_key()
        data = (a.verify / "manifest.json").read_bytes()
        sig = (a.verify / "manifest.json.sig").read_bytes()
        try:
            pub.verify(sig, data)
        except InvalidSignature:
            sys.exit("BAD signature")
        return print("signature OK, key fingerprint", fingerprint(raw_public(pub)))
    if not a.folder:
        ap.error("give the folder of models, --new-key or --verify")
    folder = Path(a.folder)
    out = a.out or folder
    out.mkdir(parents=True, exist_ok=True)
    key = load_key(a.key)
    data = build(folder)
    (out / "manifest.json").write_bytes(data)
    (out / "manifest.json.sig").write_bytes(key.sign(data))
    print(f"wrote {out / 'manifest.json'} and {out / 'manifest.json.sig'}")
    print("signed with key fingerprint", fingerprint(raw_public(key.public_key())))


if __name__ == "__main__":
    main()
