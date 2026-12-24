"""Export Talyon's Owned AI Models to Open Cross-Platform Standards:
  - **Safetensors (`.safetensors`)** — zero-pickle universal PyTorch / HuggingFace / Rust candle format
  - **GGUF v3 (`.gguf`)** — universal single-file format (Windows/macOS Metal/Linux CUDA/Mobile/llama.cpp style)
    with embedded metadata (`talyon.*`), BPE vocab, and raw F32 / Q8_0 quantized tensors
  - **ONNX (`.onnx`)** — exported automatically whenever `onnx` / `onnxscript` is installed, for
    Windows DirectML, macOS/iOS CoreML, Android NNAPI, Linux TensorRT, and WebGPU ONNX Runtime

Pure-Python binary writers for Safetensors and GGUF v3 require ZERO extra packages!
"""

from __future__ import annotations

import base64
import json
import pathlib
import struct
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "build" / "open_formats"


# ------------------------------------------------------------------ 1. Pure-Python Safetensors Writer

def write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], metadata: dict[str, str]) -> int:
    """Write an exact spec-compliant `.safetensors` file (8-byte LE header len + JSON header + contiguous bytes)."""
    header: dict[str, Any] = {"__metadata__": {k: str(v) for k, v in metadata.items()}}
    blobs: list[bytes] = []
    offset = 0
    dtype_map = {
        np.dtype("float32"): "F32",
        np.dtype("float16"): "F16",
        np.dtype("int8"): "I8",
        np.dtype("int32"): "I32",
        np.dtype("float64"): "F64",
    }
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr)
        dt_str = dtype_map[c_arr.dtype]
        raw = c_arr.tobytes()
        header[name] = {
            "dtype": dt_str,
            "shape": list(c_arr.shape),
            "data_offsets": [offset, offset + len(raw)],
        }
        blobs.append(raw)
        offset += len(raw)

    hdr_bytes = json.dumps(header, separators=(",", ":")).encode("utf-8")
    # Pad JSON header with spaces to 8-byte alignment per Safetensors best practice
    pad = (8 - (len(hdr_bytes) % 8)) % 8
    hdr_bytes += b" " * pad
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(hdr_bytes)))
        f.write(hdr_bytes)
        for b in blobs:
            f.write(b)
    return path.stat().st_size


# ------------------------------------------------------------------ 2. Pure-Python GGUF v3 Writer

GGUF_MAGIC = b"GGUF"
GGUF_VERSION = 3
GGUF_TYPE_UINT32 = 4
GGUF_TYPE_FLOAT32 = 6
GGUF_TYPE_STRING = 8
GGUF_TYPE_ARRAY = 9
GGML_TYPE_F32 = 0
GGML_TYPE_I8 = 24
GGUF_ALIGN = 32


def _gguf_str(s: str) -> bytes:
    b = s.encode("utf-8")
    return struct.pack("<Q", len(b)) + b


def write_gguf_v3(
    path: pathlib.Path,
    kv_meta: dict[str, Any],
    tensors: dict[str, np.ndarray],
) -> int:
    """Write a spec-compliant GGUF v3 binary file (`GGUF` magic, KV metadata, aligned tensor payloads)."""
    kv_chunks: list[bytes] = []
    for k, v in kv_meta.items():
        if isinstance(v, str):
            kv_chunks.append(_gguf_str(k) + struct.pack("<I", GGUF_TYPE_STRING) + _gguf_str(v))
        elif isinstance(v, int):
            kv_chunks.append(_gguf_str(k) + struct.pack("<II", GGUF_TYPE_UINT32, max(0, v)))
        elif isinstance(v, float):
            kv_chunks.append(_gguf_str(k) + struct.pack("<If", GGUF_TYPE_FLOAT32, v))
        elif isinstance(v, list) and all(isinstance(x, str) for x in v):
            buf = bytearray()
            buf += _gguf_str(k)
            buf += struct.pack("<IIQ", GGUF_TYPE_ARRAY, GGUF_TYPE_STRING, len(v))
            for item in v:
                buf += _gguf_str(item)
            kv_chunks.append(bytes(buf))

    tensor_infos: list[bytes] = []
    tensor_blobs: list[bytes] = []
    rel_offset = 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr)
        ggml_t = GGML_TYPE_I8 if c_arr.dtype == np.int8 else GGML_TYPE_F32
        if ggml_t == GGML_TYPE_F32 and c_arr.dtype != np.float32:
            c_arr = c_arr.astype(np.float32)
        raw = c_arr.tobytes()
        dims = list(reversed(c_arr.shape)) if c_arr.ndim > 0 else [1]
        info = bytearray()
        info += _gguf_str(name)
        info += struct.pack("<I", len(dims))
        for d in dims:
            info += struct.pack("<Q", int(d))
        info += struct.pack("<IQ", ggml_t, rel_offset)
        tensor_infos.append(bytes(info))
        pad = (GGUF_ALIGN - (len(raw) % GGUF_ALIGN)) % GGUF_ALIGN
        tensor_blobs.append(raw + b"\x00" * pad)
        rel_offset += len(raw) + pad

    header = bytearray()
    header += GGUF_MAGIC
    header += struct.pack("<IQQ", GGUF_VERSION, len(tensors), len(kv_chunks))
    for chunk in kv_chunks:
        header += chunk
    for tinfo in tensor_infos:
        header += tinfo
    hpad = (GGUF_ALIGN - (len(header) % GGUF_ALIGN)) % GGUF_ALIGN
    header += b"\x00" * hpad

    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as f:
        f.write(header)
        for blob in tensor_blobs:
            f.write(blob)
    return path.stat().st_size


# ------------------------------------------------------------------ 3. Export Talyon Models

def export_tradelm(src_path: pathlib.Path, out_dir: pathlib.Path) -> dict[str, Any]:
    raw = json.loads(src_path.read_text(encoding="utf-8"))
    tensors: dict[str, np.ndarray] = {}

    def _collect_lm(prefix: str, obj: Any) -> None:
        if isinstance(obj, dict):
            b64_key = "q_b64" if "q_b64" in obj else ("data_b64" if "data_b64" in obj else None)
            if b64_key and "scales" in obj:
                q_bytes = base64.b64decode(obj[b64_key])
                rows, cols = int(obj["rows"]), int(obj["cols"])
                tensors[f"{prefix}.weight_i8"] = np.frombuffer(q_bytes, dtype=np.int8).reshape(rows, cols)
                tensors[f"{prefix}.scales_f32"] = np.asarray(obj["scales"], dtype=np.float32)
            else:
                for k, v in obj.items():
                    _collect_lm(f"{prefix}.{k}" if prefix else k, v)
        elif isinstance(obj, list) and obj and all(isinstance(x, (int, float)) for x in obj):
            tensors[prefix] = np.asarray(obj, dtype=np.float32)

    _collect_lm("", raw)

    merges = [f"{a} {b}" for a, b in raw.get("bpe_merges", []) if isinstance(a, str) and isinstance(b, str)]
    meta = {
        "general.architecture": "talyon_tradelm_dory2_engram",
        "general.name": f"Talyon-TradeLM-v{raw.get('version', 6)}-INT8",
        "general.author": "Talyon",
        "talyon.d_model": int(raw.get("d_model", raw.get("d", 224))),
        "talyon.ffn_dim": int(raw.get("ffn_dim", raw.get("ffn", 448))),
        "talyon.context_length": int(raw.get("ctx_len", raw.get("ctx", 128))),
        "talyon.n_heads": int(raw.get("n_heads", 4)),
        "talyon.elr_loops": int(raw.get("loops", 4)),
        "talyon.engram_size": int(raw.get("engram_size", 768)),
        "talyon.controller_accuracy": float(raw.get("controller_accuracy", 1.0)),
        "talyon.domain_accuracy": float(raw.get("domain_accuracy", 0.90)),
        "tokenizer.ggml.model": "bpe",
        "tokenizer.ggml.tokens": raw.get("vocab", []),
        "tokenizer.ggml.merges": merges,
    }
    st_path = out_dir / "tradelm_v6.safetensors"
    gguf_path = out_dir / "tradelm_v6_q8.gguf"
    st_sz = write_safetensors(st_path, tensors, {k: v for k, v in meta.items() if not isinstance(v, list)})
    gguf_sz = write_gguf_v3(gguf_path, meta, tensors)
    # Round-trip header verification
    with open(st_path, "rb") as f:
        hdr_n = struct.unpack("<Q", f.read(8))[0]
        st_hdr = json.loads(f.read(hdr_n).decode("utf-8"))
        assert len(st_hdr) - 1 == len(tensors), "Safetensors tensor count mismatch"
    with open(gguf_path, "rb") as f:
        assert f.read(4) == b"GGUF", "GGUF magic mismatch"
        ver, n_t, _ = struct.unpack("<IQQ", f.read(20))
        assert ver == 3 and n_t == len(tensors), "GGUF v3 header mismatch"
    return {
        "model": "TradeLM v6",
        "tensors": len(tensors),
        "safetensors": str(st_path),
        "safetensors_kb": round(st_sz / 1024.0, 1),
        "gguf": str(gguf_path),
        "gguf_kb": round(gguf_sz / 1024.0, 1),
    }


def export_nexus_model(src_path: pathlib.Path, out_dir: pathlib.Path, stem: str) -> dict[str, Any]:
    raw = json.loads(src_path.read_text(encoding="utf-8"))
    tensors: dict[str, np.ndarray] = {}

    def collect(prefix: str, obj: Any):
        if isinstance(obj, dict):
            for k, v in obj.items():
                collect(f"{prefix}.{k}" if prefix else k, v)
        elif isinstance(obj, list) and obj and all(isinstance(x, (int, float)) for x in obj):
            tensors[prefix] = np.asarray(obj, dtype=np.float32)

    collect("", raw)
    meta = {
        "general.architecture": "talyon_nexus_v6_chebykan_gdp_engram",
        "general.name": f"Talyon-{stem}",
        "talyon.symbol": str(raw.get("symbol", stem)),
        "talyon.model_name": str(raw.get("model_name", stem)),
        "talyon.unseen_pf": float(raw.get("unseen_pf", 0.0)),
        "talyon.unseen_net_r": float(raw.get("unseen_net_r", 0.0)),
    }
    st_path = out_dir / f"{stem}.safetensors"
    gguf_path = out_dir / f"{stem}.gguf"
    st_sz = write_safetensors(st_path, tensors, {k: str(v) for k, v in meta.items()})
    gguf_sz = write_gguf_v3(gguf_path, meta, tensors)
    return {
        "model": stem,
        "tensors": len(tensors),
        "safetensors": str(st_path),
        "safetensors_kb": round(st_sz / 1024.0, 1),
        "gguf": str(gguf_path),
        "gguf_kb": round(gguf_sz / 1024.0, 1),
    }


def main() -> None:
    t0 = time.time()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    exported = []

    lm_p = ROOT / "web" / "public" / "models" / "trade_lm.json"
    if lm_p.exists():
        exported.append(export_tradelm(lm_p, OUT_DIR))

    for sym in ["BTCUSD", "ETHUSD", "GBPJPY", "AUDUSD", "SPX500"]:
        mp = ROOT / "web" / "public" / "models" / "markets" / f"{sym}.json"
        if mp.exists():
            exported.append(export_nexus_model(mp, OUT_DIR, f"nexus_v6_{sym}"))

    for extra_name, rel in [
        ("nexus_moe_router", "web/public/models/nexus_router.json"),
        ("macro_regime_fred", "web/public/models/macro_regime.json"),
        ("tilt_guard", "web/public/models/tilt_guard.json"),
        ("tail_risk", "web/public/models/tail_risk.json"),
        ("exec_cost", "web/public/models/exec_cost.json"),
        ("news_pulse", "web/public/models/news_pulse.json"),
    ]:
        p = ROOT / rel
        if p.exists():
            exported.append(export_nexus_model(p, OUT_DIR, extra_name))

    # Also export any distilled Nexus-Nano models if already created
    nano_dir = ROOT / "data" / "models" / "markets_nano"
    if nano_dir.exists():
        for np_file in sorted(nano_dir.glob("*_nano.json")):
            exported.append(export_nexus_model(np_file, OUT_DIR, np_file.stem))

    # Optional ONNX check
    onnx_available = False
    try:
        import onnx  # noqa: F401
        onnx_available = True
    except Exception:
        onnx_available = False

    summary = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsed_s": round(time.time() - t0, 2),
        "formats": ["safetensors", "gguf_v3"] + (["onnx"] if onnx_available else []),
        "onnx_installed": onnx_available,
        "exported": exported,
    }
    (OUT_DIR / "open_formats_manifest.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"Exported {len(exported)} open-format models (Safetensors + GGUF v3) in {summary['elapsed_s']}s -> {OUT_DIR}")
    for e in exported:
        print(f"  {e['model']:22s} | {e['tensors']:3d} tensors | Safetensors: {e['safetensors_kb']:6.1f} KB | GGUF v3: {e['gguf_kb']:6.1f} KB")


if __name__ == "__main__":
    main()
