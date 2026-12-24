#!/usr/bin/env python3
"""Verify that packaged native libraries export the Android lifecycle JNI ABI."""
from __future__ import annotations

import argparse
import json
import struct
import zipfile
from pathlib import Path

REQUIRED = frozenset(
    f"Java_com_golddesk_mobile_engine_EngineNative_{method}"
    for method in ("start", "stop", "status", "pauseEntries", "chartStudy", "marketStructure", "reviewStructure")
)
MACHINES = {"arm64-v8a": 183, "x86_64": 62}
MAX_LIBRARY_BYTES = 256 * 1024 * 1024


def exported_functions(data: bytes, machine: int) -> set[str]:
    """Read defined, externally visible functions from ELF64 .dynsym only."""
    if len(data) < 64 or data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("expected a little-endian ELF64 shared library")
    kind, actual_machine = struct.unpack_from("<HH", data, 16)
    if kind != 3 or actual_machine != machine:
        raise ValueError("wrong ELF type or architecture")
    offset = struct.unpack_from("<Q", data, 40)[0]
    entry_size, count = struct.unpack_from("<HH", data, 58)
    if entry_size < 64 or count == 0 or offset + entry_size * count > len(data):
        raise ValueError("invalid or unsupported ELF section table")
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, offset + i * entry_size) for i in range(count)]

    def section_bytes(section: tuple[int, ...]) -> bytes:
        begin, size = section[4], section[5]
        if begin + size > len(data):
            raise ValueError("ELF section extends beyond the library")
        return data[begin:begin + size]

    exports: set[str] = set()
    for section in sections:
        if section[1] != 11:  # SHT_DYNSYM
            continue
        linked, size = section[6], section[9]
        if linked >= len(sections) or sections[linked][1] != 3 or size < 24:
            raise ValueError("invalid dynamic symbol/string table")
        strings = section_bytes(sections[linked])
        symbols = section_bytes(section)
        if len(symbols) % size:
            raise ValueError("truncated dynamic symbol table")
        for position in range(0, len(symbols), size):
            name, info, visibility, defined, _, _ = struct.unpack_from("<IBBHQQ", symbols, position)
            if defined == 0 or info >> 4 not in (1, 2) or info & 15 != 2 or visibility & 3 not in (0, 3):
                continue
            if name >= len(strings):
                raise ValueError("dynamic symbol name is outside its string table")
            end = strings.find(b"\0", name)
            if end < 0:
                raise ValueError("unterminated dynamic symbol name")
            exports.add(strings[name:end].decode("utf-8", errors="strict"))
    return exports


def verify_apk(path: Path, abis: tuple[str, ...] = tuple(MACHINES)) -> dict[str, object]:
    if not abis or any(abi not in MACHINES for abi in abis):
        raise ValueError("unsupported or empty ABI selection")
    report: dict[str, object] = {"apk": path.name, "abis": {}}
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        if len(names) != len(set(names)):
            raise ValueError("duplicate APK ZIP entries")
        for abi in abis:
            member = f"lib/{abi}/libtalyon_core.so"
            try:
                info = archive.getinfo(member)
            except KeyError as error:
                raise ValueError(f"missing native library: {member}") from error
            if not 64 <= info.file_size <= MAX_LIBRARY_BYTES:
                raise ValueError(f"invalid library size: {member}")
            functions = exported_functions(archive.read(info), MACHINES[abi])
            missing = REQUIRED - functions
            if missing:
                raise ValueError(f"{abi}: missing defined JNI exports: {', '.join(sorted(missing))}")
            report["abis"][abi] = sorted(REQUIRED)
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--abi", action="append", choices=tuple(MACHINES))
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    try:
        report = verify_apk(args.apk, tuple(args.abi or MACHINES))
    except (OSError, ValueError, UnicodeError, struct.error, zipfile.BadZipFile) as error:
        parser.exit(1, f"JNI verification failed: {error}\n")
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.output:
        args.output.write_text(text, encoding="utf-8")
    print(text, end="")


if __name__ == "__main__":
    main()
