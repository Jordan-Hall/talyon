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
    ver = int(raw.get("version", 8))
    st_path = out_dir / f"tradelm_v{ver}.safetensors"
    gguf_path = out_dir / f"tradelm_v{ver}_q8.gguf"
    st_sz = write_safetensors(st_path, tensors, {k: v for k, v in meta.items() if not isinstance(v, list)})
    gguf_sz = write_gguf_v3(gguf_path, meta, tensors)
    # Round-trip header verification
    with open(st_path, "rb") as f:
        hdr_n = struct.unpack("<Q", f.read(8))[0]
        st_hdr = json.loads(f.read(hdr_n).decode("utf-8"))
        assert len(st_hdr) - 1 == len(tensors), "Safetensors tensor count mismatch"
    with open(gguf_path, "rb") as f:
        assert f.read(4) == b"GGUF", "GGUF magic mismatch"
        ver_g, n_t, _ = struct.unpack("<IQQ", f.read(20))
        assert ver_g == 3 and n_t == len(tensors), "GGUF v3 header mismatch"
    return {
        "model": f"TradeLM v{ver}",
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

    # Export real ONNX graphs for Nexus-Nano & Compact MLP models when `onnx` is installed!
    onnx_exported = []
    onnx_available = False
    try:
        import onnx  # noqa: F401
        from onnx import TensorProto, helper, numpy_helper  # noqa: F401
        onnx_available = True
    except Exception:
        onnx_available = False

    if onnx_available:
        import onnx
        from onnx import TensorProto, helper, numpy_helper

        def _export_mlp_onnx(src: pathlib.Path, dst: pathlib.Path) -> int:
            raw = json.loads(src.read_text(encoding="utf-8"))
            if "w1" not in raw or "w2" not in raw:
                return 0
            fdim = int(raw["feat_dim"])
            hdim = int(raw["hidden_dim"])
            odim = int(raw["out_dim"])
            mu = np.asarray(raw.get("mean", np.zeros(fdim)), dtype=np.float32)
            sd = np.maximum(np.asarray(raw.get("std", np.ones(fdim)), dtype=np.float32), 1e-6)
            w1 = np.asarray(raw["w1"], dtype=np.float32).reshape(hdim, fdim).T
            b1 = np.asarray(raw["b1"], dtype=np.float32)
            w2 = np.asarray(raw["w2"], dtype=np.float32).reshape(odim, hdim).T
            b2 = np.asarray(raw["b2"], dtype=np.float32)
            inits = [
                numpy_helper.from_array(mu, "mean"),
                numpy_helper.from_array(sd, "std"),
                numpy_helper.from_array(w1, "w1"),
                numpy_helper.from_array(b1, "b1"),
                numpy_helper.from_array(w2, "w2"),
                numpy_helper.from_array(b2, "b2"),
            ]
            nodes = [
                helper.make_node("Sub", ["x", "mean"], ["xc"]),
                helper.make_node("Div", ["xc", "std"], ["z"]),
                helper.make_node("MatMul", ["z", "w1"], ["h1m"]),
                helper.make_node("Add", ["h1m", "b1"], ["h1b"]),
                helper.make_node("Relu", ["h1b"], ["h1r"]),
                helper.make_node("MatMul", ["h1r", "w2"], ["om"]),
                helper.make_node("Add", ["om", "b2"], ["logits"]),
            ]
            g = helper.make_graph(
                nodes,
                dst.stem,
                [helper.make_tensor_value_info("x", TensorProto.FLOAT, ["batch", fdim])],
                [helper.make_tensor_value_info("logits", TensorProto.FLOAT, ["batch", odim])],
                initializer=inits,
            )
            m = helper.make_model(g, opset_imports=[helper.make_opsetid("", 17)])
            onnx.checker.check_model(m)
            onnx.save(m, str(dst))
            return dst.stat().st_size

        def _export_nexus_onnx(src: pathlib.Path, dst: pathlib.Path) -> int:
            raw = json.loads(src.read_text(encoding="utf-8"))
            nx = raw.get("nexus")
            if not isinstance(nx, dict):
                return 0
            fdim = int(nx["feat_dim"])
            dm = int(nx["d_model"])
            ffn = int(nx["ffn_dim"])
            mu = np.asarray(raw["mean"], dtype=np.float32)[:fdim]
            sd = np.maximum(np.asarray(raw["std"], dtype=np.float32)[:fdim], 1e-6)
            w_in = np.asarray(nx["w_in"], dtype=np.float32).reshape(dm, fdim).T
            b_in = np.asarray(nx["b_in"], dtype=np.float32)
            w_ff1 = np.asarray(nx["w_ff1"], dtype=np.float32).reshape(ffn, dm).T
            b_ff1 = np.asarray(nx["b_ff1"], dtype=np.float32)
            w_ff2 = np.asarray(nx["w_ff2"], dtype=np.float32).reshape(dm, ffn).T
            b_ff2 = np.asarray(nx["b_ff2"], dtype=np.float32)
            w_out = np.asarray(nx["w_out"], dtype=np.float32).reshape(3, dm).T
            b_out = np.asarray(nx["b_out"], dtype=np.float32)
            w_skip = np.asarray(nx["w_skip"], dtype=np.float32).reshape(3, fdim).T
            b_skip = np.asarray(nx["b_skip"], dtype=np.float32)
            inits = [
                numpy_helper.from_array(mu, "mean"), numpy_helper.from_array(sd, "std"),
                numpy_helper.from_array(w_in, "w_in"), numpy_helper.from_array(b_in, "b_in"),
                numpy_helper.from_array(w_ff1, "w_ff1"), numpy_helper.from_array(b_ff1, "b_ff1"),
                numpy_helper.from_array(w_ff2, "w_ff2"), numpy_helper.from_array(b_ff2, "b_ff2"),
                numpy_helper.from_array(w_out, "w_out"), numpy_helper.from_array(b_out, "b_out"),
                numpy_helper.from_array(w_skip, "w_skip"), numpy_helper.from_array(b_skip, "b_skip"),
            ]
            nodes = [
                helper.make_node("Sub", ["x", "mean"], ["xc"]),
                helper.make_node("Div", ["xc", "std"], ["z"]),
                helper.make_node("MatMul", ["z", "w_in"], ["h0m"]),
                helper.make_node("Add", ["h0m", "b_in"], ["h0"]),
                helper.make_node("MatMul", ["h0", "w_ff1"], ["f1m"]),
                helper.make_node("Add", ["f1m", "b_ff1"], ["f1b"]),
                helper.make_node("Relu", ["f1b"], ["f1r"]),
                helper.make_node("Mul", ["f1r", "f1r"], ["f1sq"]),
                helper.make_node("MatMul", ["f1sq", "w_ff2"], ["f2m"]),
                helper.make_node("Add", ["f2m", "b_ff2"], ["f2b"]),
                helper.make_node("Add", ["h0", "f2b"], ["h1"]),
                helper.make_node("MatMul", ["h1", "w_out"], ["om"]),
                helper.make_node("Add", ["om", "b_out"], ["ob"]),
                helper.make_node("MatMul", ["z", "w_skip"], ["sm"]),
                helper.make_node("Add", ["sm", "b_skip"], ["sb"]),
                helper.make_node("Add", ["ob", "sb"], ["logits"]),
            ]
            g = helper.make_graph(
                nodes,
                dst.stem,
                [helper.make_tensor_value_info("x", TensorProto.FLOAT, ["batch", fdim])],
                [helper.make_tensor_value_info("logits", TensorProto.FLOAT, ["batch", 3])],
                initializer=inits,
            )
            m = helper.make_model(g, opset_imports=[helper.make_opsetid("", 17)])
            onnx.checker.check_model(m)
            onnx.save(m, str(dst))
            return dst.stat().st_size

        for stem_n, rel_p in [
            ("macro_regime_fred", "web/public/models/macro_regime.json"),
            ("tilt_guard", "web/public/models/tilt_guard.json"),
            ("tail_risk", "web/public/models/tail_risk.json"),
            ("exec_cost", "web/public/models/exec_cost.json"),
            ("news_pulse", "web/public/models/news_pulse.json"),
        ]:
            sp = ROOT / rel_p
            if sp.exists():
                sz = _export_mlp_onnx(sp, OUT_DIR / f"{stem_n}.onnx")
                if sz:
                    onnx_exported.append({"model": stem_n, "onnx": str(OUT_DIR / f"{stem_n}.onnx"), "onnx_kb": round(sz / 1024.0, 1)})
        if nano_dir.exists():
            for np_file in sorted(nano_dir.glob("*_nano.json")):
                sz = _export_nexus_onnx(np_file, OUT_DIR / f"{np_file.stem}.onnx")
                if sz:
                    onnx_exported.append({"model": np_file.stem, "onnx": str(OUT_DIR / f"{np_file.stem}.onnx"), "onnx_kb": round(sz / 1024.0, 1)})

    summary = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsed_s": round(time.time() - t0, 2),
        "formats": ["safetensors", "gguf_v3"] + (["onnx"] if onnx_exported else []),
        "onnx_installed": onnx_available,
        "onnx_exported": onnx_exported,
        "exported": exported,
    }
    (OUT_DIR / "open_formats_manifest.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"Exported {len(exported)} open-format models (Safetensors + GGUF v3) in {summary['elapsed_s']}s -> {OUT_DIR}")
    for e in exported:
        print(f"  {e['model']:22s} | {e['tensors']:3d} tensors | Safetensors: {e['safetensors_kb']:6.1f} KB | GGUF v3: {e['gguf_kb']:6.1f} KB")


if __name__ == "__main__":
    main()
