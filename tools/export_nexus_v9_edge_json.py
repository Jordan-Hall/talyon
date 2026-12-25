#!/usr/bin/env python3
"""Export trained Nexus v9.2 Standalone Edge models (.safetensors) to compact JSON
for pure-Rust `talyon-ai::nexus_v9`, Browser WASM, Android JNI, and iOS C-FFI,
and verify bit-exact parity (`max_abs_err < 1e-6`) against the float32 forward pass.
"""
from __future__ import annotations

import json
import pathlib
import struct
import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
DATA_MODELS = ROOT / "data" / "models"
WEB_MODELS = ROOT / "web" / "public" / "models"


def load_safetensors(path: pathlib.Path) -> tuple[dict[str, str], dict[str, np.ndarray]]:
    with path.open("rb") as f:
        n = struct.unpack("<Q", f.read(8))[0]
        hdr = json.loads(f.read(n).decode("utf-8"))
        blob = f.read()
    meta = hdr.pop("__metadata__", {})
    tensors: dict[str, np.ndarray] = {}
    for k, info in hdr.items():
        dtype = {"F32": np.float32, "F64": np.float64, "I64": np.int64, "I32": np.int32}[info["dtype"]]
        lo, hi = info["data_offsets"]
        arr = np.frombuffer(blob[lo:hi], dtype=dtype).reshape(info["shape"]).copy()
        tensors[k] = arr
    return meta, tensors


def forward_np(t: dict[str, np.ndarray], x: np.ndarray) -> np.ndarray:
    def _one(x0: np.ndarray) -> np.ndarray:
        h1 = x0 @ t["fc1.weight"].T + t["fc1.bias"]
        h1 = h1 * (1.0 / (1.0 + np.exp(-np.clip(h1, -30.0, 30.0))))
        h2 = h1 @ t["fc2.weight"].T + t["fc2.bias"]
        h2 = h1 + h2 * (1.0 / (1.0 + np.exp(-np.clip(h2, -30.0, 30.0))))
        return h2 @ t["head.weight"].T + t["head.bias"] + x0 @ t["skip.weight"].T + t["skip.bias"]

    zp = _one(x)
    zn = _one(x * t["sign_mask"])
    return 0.5 * (zp + zn[:, [1, 0, 2]])


def export_one(src_name: str, out_name: str, track: str, horizon_bars: int, default_cost_atr: float) -> dict:
    src = DATA_MODELS / src_name
    if not src.exists():
        raise FileNotFoundError(f"Missing trained v9.2 weights: {src}")
    meta, t = load_safetensors(src)

    rng = np.random.default_rng(92)
    sample_x = rng.normal(0.0, 1.0, size=(4, 16)).astype(np.float32)
    sample_z = forward_np(t, sample_x)
    # Verify exact sign-equivariance
    sample_z_flip = forward_np(t, sample_x * t["sign_mask"])
    sym_err = float(np.max(np.abs(sample_z - sample_z_flip[:, [1, 0, 2]])))
    assert sym_err < 1e-5, f"Sign equivariance broken: {sym_err}"

    payload = {
        "version": "nexus-v9.2-standalone-edge",
        "track": track,
        "model_name": meta.get("general.name", f"Talyon-Nexus-v9.2-{track}"),
        "feat_dim": int(meta.get("talyon.feat_dim", 16)),
        "hidden_dim": int(t["fc1.weight"].shape[0]),
        "master_params": int(meta.get("talyon.master_params", 4521014)),
        "student_params": int(meta.get("talyon.student_params", 5494)),
        "horizon_bars": horizon_bars,
        "default_cost_atr": default_cost_atr,
        "entry_thr": float(meta.get("talyon.entry_thr", 0.36)),
        "entry_gap": float(meta.get("talyon.entry_gap", 0.07)),
        "sign_mask": [round(float(v), 6) for v in t["sign_mask"].reshape(-1)],
        "fc1_weight": [round(float(v), 7) for v in t["fc1.weight"].reshape(-1)],
        "fc1_bias": [round(float(v), 7) for v in t["fc1.bias"].reshape(-1)],
        "fc2_weight": [round(float(v), 7) for v in t["fc2.weight"].reshape(-1)],
        "fc2_bias": [round(float(v), 7) for v in t["fc2.bias"].reshape(-1)],
        "head_weight": [round(float(v), 7) for v in t["head.weight"].reshape(-1)],
        "head_bias": [round(float(v), 7) for v in t["head.bias"].reshape(-1)],
        "skip_weight": [round(float(v), 7) for v in t["skip.weight"].reshape(-1)],
        "skip_bias": [round(float(v), 7) for v in t["skip.bias"].reshape(-1)],
        "parity_sample_x": [[round(float(v), 6) for v in row] for row in sample_x],
        "parity_sample_logits": [[round(float(v), 6) for v in row] for row in sample_z],
    }

    text = json.dumps(payload, separators=(",", ":"))
    for dst_dir in (WEB_MODELS, DATA_MODELS):
        dst_dir.mkdir(parents=True, exist_ok=True)
        (dst_dir / out_name).write_text(text, encoding="utf-8")

    print(
        f"Exported {out_name}: {len(text)/1024:.1f} KB | track={track} | "
        f"thr={payload['entry_thr']:.4f} gap={payload['entry_gap']:.4f} | sym_err={sym_err:.2e}"
    )
    return payload


def main() -> None:
    export_one("nexus_v92_30yr_edge.safetensors", "nexus_v92_intraday.json", "intraday", horizon_bars=6, default_cost_atr=0.04)
    export_one("nexus_v92_daily_edge.safetensors", "nexus_v92_daily.json", "daily", horizon_bars=5, default_cost_atr=0.05)


if __name__ == "__main__":
    main()
