"""Check Android native payloads; APK signing and ZIP alignment are separate checks."""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import zipfile
from pathlib import Path
from typing import Any

MACHINES = {"arm64-v8a": 183, "x86_64": 62}
MAX_LIBRARY_BYTES = 256 * 1024 * 1024
ELF_HEADER = struct.Struct("<16sHHIQQQIHHHHHH")
PROGRAM_HEADER = struct.Struct("<IIQQQQQQ")


def inspect_elf(data: bytes, abi: str, page_size: int = 16384) -> dict[str, Any]:
    if abi not in MACHINES:
        raise ValueError(f"Unsupported ABI: {abi}")
    if page_size <= 0 or page_size & (page_size - 1):
        raise ValueError("Page size must be a positive power of two")
    if len(data) < ELF_HEADER.size:
        raise ValueError("Truncated ELF header")
    header = ELF_HEADER.unpack_from(data)
    ident, kind, machine, version = header[:4]
    if ident[:6] != b"\x7fELF\x02\x01" or ident[6] != 1:
        raise ValueError("Expected a little-endian ELF64 library")
    if kind != 3 or machine != MACHINES[abi] or version != 1:
        raise ValueError(f"Wrong ELF type, version or architecture for {abi}")
    phoff, ehsize, phentsize, phnum = header[5], header[8], header[9], header[10]
    if ehsize != ELF_HEADER.size or phentsize < PROGRAM_HEADER.size or phnum == 0:
        raise ValueError("Invalid ELF program-header layout")
    if phoff < ELF_HEADER.size or phoff + phentsize * phnum > len(data):
        raise ValueError("Program headers extend beyond the library")
    alignments: list[int] = []
    for index in range(phnum):
        kind, _, offset, vaddr, _, filesz, memsz, alignment = PROGRAM_HEADER.unpack_from(data, phoff + index * phentsize)
        if kind != 1:
            continue
        if filesz > memsz or offset + filesz > len(data):
            raise ValueError("Invalid loadable-segment bounds")
        if alignment < page_size or alignment & (alignment - 1):
            raise ValueError(f"PT_LOAD alignment {alignment} is incompatible with {page_size}-byte pages")
        if offset % alignment != vaddr % alignment:
            raise ValueError("ELF segment offset and virtual address are not congruent")
        alignments.append(alignment)
    if not alignments:
        raise ValueError("ELF contains no loadable segments")
    return {"abi": abi, "machine": machine, "load_alignments": alignments}


def verify_apk(path: Path, page_size: int = 16384) -> dict[str, Any]:
    libraries: list[dict[str, Any]] = []
    with zipfile.ZipFile(path) as apk:
        names = apk.namelist()
        if len(names) != len(set(names)):
            raise ValueError("APK contains duplicate ZIP entries")
        for abi in MACHINES:
            expected = f"lib/{abi}/libtalyon_core.so"
            if expected not in names:
                raise ValueError(f"Missing native engine: {expected}")
        for item in apk.infolist():
            parts = item.filename.split("/")
            if len(parts) != 3 or parts[0] != "lib" or not parts[2].endswith(".so"):
                continue
            if item.file_size <= 0 or item.file_size > MAX_LIBRARY_BYTES:
                raise ValueError(f"Invalid native library size: {item.filename}")
            report = inspect_elf(apk.read(item), parts[1], page_size)
            libraries.append({"path": item.filename, **report})
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return {"apk": path.name, "sha256": digest, "page_size": page_size, "native_libraries": libraries}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--page-size", type=int, default=16384)
    args = parser.parse_args()
    try:
        report = verify_apk(args.apk, args.page_size)
    except (OSError, ValueError, struct.error, zipfile.BadZipFile) as exc:
        parser.exit(1, f"APK verification failed: {exc}\n")
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
