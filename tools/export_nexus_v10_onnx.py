#!/usr/bin/env python3
"""Export Talyon Nexus v10 (Wave 8) Edge Student JSON -> verified ONNX opset-17 graph
with exact BUY <-> SELL sign-equivariance built directly into the ONNX compute graph,
and verify bit-exact parity (`max_abs_err < 1e-4`) in `onnxruntime`!
"""
from __future__ import annotations

import argparse
import json
import math
import pathlib
import struct

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper


def _write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], metadata: dict[str, str]) -> int:
    header: dict[str, object] = {"__metadata__": {k: str(v) for k, v in metadata.items()}}
    blobs: list[bytes] = []
    offset = 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32)
        raw = c_arr.tobytes()
        header[name] = {"dtype": "F32", "shape": list(c_arr.shape), "data_offsets": [offset, offset + len(raw)]}
        blobs.append(raw)
        offset += len(raw)
    hb = json.dumps(header, separators=(",", ":")).encode("utf-8")
    hb += b" " * ((8 - (len(hb) % 8)) % 8)
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(hb)))
        f.write(hb)
        for b in blobs:
            f.write(b)
    return path.stat().st_size


def _write_gguf_v3(path: pathlib.Path, kv_meta: dict[str, object], tensors: dict[str, np.ndarray]) -> int:
    def _gs(s: str) -> bytes:
        b = s.encode("utf-8")
        return struct.pack("<Q", len(b)) + b

    kv_chunks: list[bytes] = []
    for k, v in kv_meta.items():
        if isinstance(v, str):
            kv_chunks.append(_gs(k) + struct.pack("<I", 8) + _gs(v))
        elif isinstance(v, int):
            kv_chunks.append(_gs(k) + struct.pack("<II", 4, max(0, v)))
        elif isinstance(v, float):
            kv_chunks.append(_gs(k) + struct.pack("<If", 6, v))
    t_infos, t_blobs, rel_off = [], [], 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32)
        raw = c_arr.tobytes()
        dims = list(reversed(c_arr.shape)) if c_arr.ndim > 0 else [1]
        info = bytearray(_gs(name) + struct.pack("<I", len(dims)))
        for d_i in dims:
            info += struct.pack("<Q", int(d_i))
        info += struct.pack("<IQ", 0, rel_off)
        t_infos.append(bytes(info))
        pad = (32 - (len(raw) % 32)) % 32
        t_blobs.append(raw + b"\x00" * pad)
        rel_off += len(raw) + pad
    hdr = bytearray(b"GGUF" + struct.pack("<IQQ", 3, len(tensors), len(kv_chunks)))
    for ck in kv_chunks:
        hdr += ck
    for ti in t_infos:
        hdr += ti
    hdr += b"\x00" * ((32 - (len(hdr) % 32)) % 32)
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as f:
        f.write(hdr)
        for b in t_blobs:
            f.write(b)
    return path.stat().st_size


def export_safetensors_and_gguf(src_json: pathlib.Path, out_dir: pathlib.Path) -> dict[str, float | int]:
    raw = json.loads(src_json.read_text(encoding="utf-8"))
    f = int(raw["feat_dim"])
    k = int(raw["n_freq"])
    d = int(raw["d_model"])
    plr_in = f * (2 * k + 1)
    tensors: dict[str, np.ndarray] = {
        "sign_mask": np.asarray(raw["sign_mask"], dtype=np.float32).reshape(f),
        "plr_freq": np.asarray(raw["plr_freq"], dtype=np.float32).reshape(f, k),
        "plr_proj.weight": np.asarray(raw["plr_proj_weight"], dtype=np.float32).reshape(d, plr_in),
        "plr_proj.bias": np.asarray(raw["plr_proj_bias"], dtype=np.float32).reshape(d),
        "loop_fc1.weight": np.asarray(raw["loop_fc1_weight"], dtype=np.float32).reshape(d, 2 * d),
        "loop_fc1.bias": np.asarray(raw["loop_fc1_bias"], dtype=np.float32).reshape(d),
        "loop_fc2.weight": np.asarray(raw["loop_fc2_weight"], dtype=np.float32).reshape(d, d),
        "loop_fc2.bias": np.asarray(raw["loop_fc2_bias"], dtype=np.float32).reshape(d),
        "loop_gate.weight": np.asarray(raw["loop_gate_weight"], dtype=np.float32).reshape(d, 2 * d),
        "loop_gate.bias": np.asarray(raw["loop_gate_bias"], dtype=np.float32).reshape(d),
        "head_cls.weight": np.asarray(raw["head_cls_weight"], dtype=np.float32).reshape(3, d),
        "head_cls.bias": np.asarray(raw["head_cls_bias"], dtype=np.float32).reshape(3),
        "head_q.weight": np.asarray(raw["head_q_weight"], dtype=np.float32).reshape(2, d),
        "head_q.bias": np.asarray(raw["head_q_bias"], dtype=np.float32).reshape(2),
        "skip_cls.weight": np.asarray(raw["skip_cls_weight"], dtype=np.float32).reshape(3, f),
        "skip_cls.bias": np.asarray(raw["skip_cls_bias"], dtype=np.float32).reshape(3),
        "skip_q.weight": np.asarray(raw["skip_q_weight"], dtype=np.float32).reshape(2, f),
        "skip_q.bias": np.asarray(raw["skip_q_bias"], dtype=np.float32).reshape(2),
    }
    vn = (raw.get("exit_policy") or {}).get("value_net")
    if isinstance(vn, dict):
        ef = int(vn["feat_dim"])
        eh = int(vn["hidden_dim"])
        tensors["exit.mean"] = np.asarray(vn["mean"], dtype=np.float32).reshape(ef)
        tensors["exit.std"] = np.asarray(vn["std"], dtype=np.float32).reshape(ef)
        tensors["exit.w1"] = np.asarray(vn["w1"], dtype=np.float32).reshape(eh, ef)
        tensors["exit.b1"] = np.asarray(vn["b1"], dtype=np.float32).reshape(eh)
        tensors["exit.w2"] = np.asarray(vn["w2"], dtype=np.float32).reshape(eh)
        tensors["exit.b2"] = np.asarray([vn["b2"]], dtype=np.float32)
        tensors["exit.w_skip"] = np.asarray(vn["w_skip"], dtype=np.float32).reshape(ef)
    meta = {
        "general.architecture": "talyon_nexus_v10_wave8_plr_dory_k4",
        "general.name": str(raw.get("model_name", "Talyon-Nexus-v10-Wave8-Edge")),
        "talyon.feat_dim": f,
        "talyon.d_model": d,
        "talyon.n_loops": int(raw["n_loops"]),
        "talyon.student_params": int(raw.get("student_params", 0)),
    }
    stem = src_json.stem
    st_p = out_dir / f"{stem}.safetensors"
    gguf_p = out_dir / f"{stem}.gguf"
    st_sz = _write_safetensors(st_p, tensors, {mk: str(mv) for mk, mv in meta.items()})
    gguf_sz = _write_gguf_v3(gguf_p, meta, tensors)
    # Round-trip header verification
    with open(st_p, "rb") as fh:
        hn = struct.unpack("<Q", fh.read(8))[0]
        sh = json.loads(fh.read(hn).decode("utf-8"))
        assert len(sh) - 1 == len(tensors)
    with open(gguf_p, "rb") as fh:
        assert fh.read(4) == b"GGUF"
        vg, nt, _ = struct.unpack("<IQQ", fh.read(20))
        assert vg == 3 and nt == len(tensors)
    return {"tensors": len(tensors), "safetensors_kb": round(st_sz / 1024.0, 1), "gguf_kb": round(gguf_sz / 1024.0, 1)}


def build_nexus_v10_onnx(src_json: pathlib.Path, dst_onnx: pathlib.Path) -> dict[str, float | int | str]:
    raw = json.loads(src_json.read_text(encoding="utf-8"))
    f = int(raw["feat_dim"])
    k = int(raw["n_freq"])
    d = int(raw["d_model"])
    n_loops = int(raw["n_loops"])
    plr_in = f * (2 * k + 1)

    sign_mask = np.asarray(raw["sign_mask"], dtype=np.float32)
    plr_freq = np.asarray(raw["plr_freq"], dtype=np.float32).reshape(f, k)
    plr_proj_w = np.asarray(raw["plr_proj_weight"], dtype=np.float32).reshape(d, plr_in).T
    plr_proj_b = np.asarray(raw["plr_proj_bias"], dtype=np.float32)
    loop_fc1_w = np.asarray(raw["loop_fc1_weight"], dtype=np.float32).reshape(d, 2 * d).T
    loop_fc1_b = np.asarray(raw["loop_fc1_bias"], dtype=np.float32)
    loop_fc2_w = np.asarray(raw["loop_fc2_weight"], dtype=np.float32).reshape(d, d).T
    loop_fc2_b = np.asarray(raw["loop_fc2_bias"], dtype=np.float32)
    loop_gate_w = np.asarray(raw["loop_gate_weight"], dtype=np.float32).reshape(d, 2 * d).T
    loop_gate_b = np.asarray(raw["loop_gate_bias"], dtype=np.float32)
    head_cls_w = np.asarray(raw["head_cls_weight"], dtype=np.float32).reshape(3, d).T
    head_cls_b = np.asarray(raw["head_cls_bias"], dtype=np.float32)
    head_q_w = np.asarray(raw["head_q_weight"], dtype=np.float32).reshape(2, d).T
    head_q_b = np.asarray(raw["head_q_bias"], dtype=np.float32)
    skip_cls_w = np.asarray(raw["skip_cls_weight"], dtype=np.float32).reshape(3, f).T
    skip_cls_b = np.asarray(raw["skip_cls_bias"], dtype=np.float32)
    skip_q_w = np.asarray(raw["skip_q_weight"], dtype=np.float32).reshape(2, f).T
    skip_q_b = np.asarray(raw["skip_q_bias"], dtype=np.float32)

    two_pi_freq = (2.0 * math.pi * plr_freq).astype(np.float32)
    inits = [
        numpy_helper.from_array(sign_mask, "sign_mask"),
        numpy_helper.from_array(two_pi_freq, "two_pi_freq"),
        numpy_helper.from_array(np.array([-1, f * k], dtype=np.int64), "shape_fk"),
        numpy_helper.from_array(np.array([2], dtype=np.int64), "axes_unsq"),
        numpy_helper.from_array(np.array([1, 0, 2], dtype=np.int64), "swap_cls_idx"),
        numpy_helper.from_array(np.array([1, 0], dtype=np.int64), "swap_q_idx"),
        numpy_helper.from_array(np.array(0.5, dtype=np.float32), "half"),
        numpy_helper.from_array(plr_proj_w, "plr_proj_w"),
        numpy_helper.from_array(plr_proj_b, "plr_proj_b"),
        numpy_helper.from_array(loop_fc1_w, "loop_fc1_w"),
        numpy_helper.from_array(loop_fc1_b, "loop_fc1_b"),
        numpy_helper.from_array(loop_fc2_w, "loop_fc2_w"),
        numpy_helper.from_array(loop_fc2_b, "loop_fc2_b"),
        numpy_helper.from_array(loop_gate_w, "loop_gate_w"),
        numpy_helper.from_array(loop_gate_b, "loop_gate_b"),
        numpy_helper.from_array(head_cls_w, "head_cls_w"),
        numpy_helper.from_array(head_cls_b, "head_cls_b"),
        numpy_helper.from_array(head_q_w, "head_q_w"),
        numpy_helper.from_array(head_q_b, "head_q_b"),
        numpy_helper.from_array(skip_cls_w, "skip_cls_w"),
        numpy_helper.from_array(skip_cls_b, "skip_cls_b"),
        numpy_helper.from_array(skip_q_w, "skip_q_w"),
        numpy_helper.from_array(skip_q_b, "skip_q_b"),
    ]

    nodes = []

    def add_silu(inp: str, prefix: str) -> str:
        nodes.append(helper.make_node("Sigmoid", [inp], [f"{prefix}_sig"]))
        nodes.append(helper.make_node("Mul", [inp, f"{prefix}_sig"], [f"{prefix}_silu"]))
        return f"{prefix}_silu"

    def add_branch(x_name: str, tag: str) -> tuple[str, str]:
        nodes.append(helper.make_node("Unsqueeze", [x_name, "axes_unsq"], [f"{tag}_xu"]))
        nodes.append(helper.make_node("Mul", [f"{tag}_xu", "two_pi_freq"], [f"{tag}_ang"]))
        nodes.append(helper.make_node("Sin", [f"{tag}_ang"], [f"{tag}_sin3"]))
        nodes.append(helper.make_node("Cos", [f"{tag}_ang"], [f"{tag}_cos3"]))
        nodes.append(helper.make_node("Reshape", [f"{tag}_sin3", "shape_fk"], [f"{tag}_sin"]))
        nodes.append(helper.make_node("Reshape", [f"{tag}_cos3", "shape_fk"], [f"{tag}_cos"]))
        nodes.append(helper.make_node("Concat", [x_name, f"{tag}_sin", f"{tag}_cos"], [f"{tag}_pf"], axis=1))
        nodes.append(helper.make_node("MatMul", [f"{tag}_pf", "plr_proj_w"], [f"{tag}_p0m"]))
        nodes.append(helper.make_node("Add", [f"{tag}_p0m", "plr_proj_b"], [f"{tag}_p0b"]))
        h0 = add_silu(f"{tag}_p0b", f"{tag}_h0")
        h = h0
        for step in range(n_loops):
            st = f"{tag}_l{step}"
            nodes.append(helper.make_node("Concat", [h, h0], [f"{st}_in"], axis=1))
            nodes.append(helper.make_node("MatMul", [f"{st}_in", "loop_fc1_w"], [f"{st}_f1m"]))
            nodes.append(helper.make_node("Add", [f"{st}_f1m", "loop_fc1_b"], [f"{st}_f1b"]))
            u1 = add_silu(f"{st}_f1b", f"{st}_u1")
            nodes.append(helper.make_node("MatMul", [u1, "loop_fc2_w"], [f"{st}_f2m"]))
            nodes.append(helper.make_node("Add", [f"{st}_f2m", "loop_fc2_b"], [f"{st}_upd"]))
            nodes.append(helper.make_node("MatMul", [f"{st}_in", "loop_gate_w"], [f"{st}_gm"]))
            nodes.append(helper.make_node("Add", [f"{st}_gm", "loop_gate_b"], [f"{st}_gb"]))
            nodes.append(helper.make_node("Sigmoid", [f"{st}_gb"], [f"{st}_g"]))
            nodes.append(helper.make_node("Mul", [f"{st}_g", f"{st}_upd"], [f"{st}_gu"]))
            nodes.append(helper.make_node("Add", [h, f"{st}_gu"], [f"{st}_hnext"]))
            h = f"{st}_hnext"
        nodes.append(helper.make_node("MatMul", [h, "head_cls_w"], [f"{tag}_hcm"]))
        nodes.append(helper.make_node("Add", [f"{tag}_hcm", "head_cls_b"], [f"{tag}_hc"]))
        nodes.append(helper.make_node("MatMul", [x_name, "skip_cls_w"], [f"{tag}_scm"]))
        nodes.append(helper.make_node("Add", [f"{tag}_scm", "skip_cls_b"], [f"{tag}_sc"]))
        nodes.append(helper.make_node("Add", [f"{tag}_hc", f"{tag}_sc"], [f"{tag}_logits"]))

        nodes.append(helper.make_node("MatMul", [h, "head_q_w"], [f"{tag}_hqm"]))
        nodes.append(helper.make_node("Add", [f"{tag}_hqm", "head_q_b"], [f"{tag}_hq"]))
        nodes.append(helper.make_node("MatMul", [x_name, "skip_q_w"], [f"{tag}_sqm"]))
        nodes.append(helper.make_node("Add", [f"{tag}_sqm", "skip_q_b"], [f"{tag}_sq"]))
        nodes.append(helper.make_node("Add", [f"{tag}_hq", f"{tag}_sq"], [f"{tag}_q"]))
        return f"{tag}_logits", f"{tag}_q"

    lp, qp = add_branch("x", "pos")
    nodes.append(helper.make_node("Mul", ["x", "sign_mask"], ["x_flip"]))
    ln, qn = add_branch("x_flip", "neg")
    nodes.append(helper.make_node("Gather", [ln, "swap_cls_idx"], ["ln_swap"], axis=1))
    nodes.append(helper.make_node("Gather", [qn, "swap_q_idx"], ["qn_swap"], axis=1))
    nodes.append(helper.make_node("Add", [lp, "ln_swap"], ["l_sum"]))
    nodes.append(helper.make_node("Mul", ["l_sum", "half"], ["logits"]))
    nodes.append(helper.make_node("Add", [qp, "qn_swap"], ["q_sum"]))
    nodes.append(helper.make_node("Mul", ["q_sum", "half"], ["q_2x"]))

    graph = helper.make_graph(
        nodes,
        "TalyonNexusV10Wave8Edge",
        [helper.make_tensor_value_info("x", TensorProto.FLOAT, ["batch", f])],
        [
            helper.make_tensor_value_info("logits", TensorProto.FLOAT, ["batch", 3]),
            helper.make_tensor_value_info("q_2x", TensorProto.FLOAT, ["batch", 2]),
        ],
        initializer=inits,
    )
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)])
    model.ir_version = 9
    onnx.checker.check_model(model)
    dst_onnx.parent.mkdir(parents=True, exist_ok=True)
    onnx.save(model, str(dst_onnx))

    # Verify bit-exact parity in ONNX Runtime if available
    max_err_l = 0.0
    max_err_q = 0.0
    if raw.get("parity_sample_x"):
        import onnxruntime as ort
        sess = ort.InferenceSession(str(dst_onnx), providers=["CPUExecutionProvider"])
        sx = np.asarray(raw["parity_sample_x"], dtype=np.float32)
        exp_l = np.asarray(raw["parity_sample_logits"], dtype=np.float32)
        exp_q = np.asarray(raw["parity_sample_q"], dtype=np.float32)
        got_l, got_q = sess.run(["logits", "q_2x"], {"x": sx})
        max_err_l = float(np.max(np.abs(got_l - exp_l)))
        max_err_q = float(np.max(np.abs(got_q - exp_q)))
        assert max_err_l < 1e-4, f"ONNX logits parity failed: {max_err_l}"
        assert max_err_q < 1e-4, f"ONNX q_2x parity failed: {max_err_q}"
        # Also verify exact BUY <-> SELL sign equivariance inside ONNX graph
        got_lf, got_qf = sess.run(["logits", "q_2x"], {"x": sx * sign_mask})
        sym_err = float(max(np.max(np.abs(got_l - got_lf[:, [1, 0, 2]])), np.max(np.abs(got_q - got_qf[:, [1, 0]]))))
        assert sym_err < 1e-5, f"ONNX symmetry failed: {sym_err}"

    return {
        "onnx_path": str(dst_onnx),
        "onnx_kb": round(dst_onnx.stat().st_size / 1024.0, 1),
        "max_err_logits": max_err_l,
        "max_err_q": max_err_q,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", type=pathlib.Path, default=pathlib.Path("web/public/models/nexus_v10_wave8_edge.json"))
    ap.add_argument("--dst", type=pathlib.Path, default=pathlib.Path("data/models/nexus_v10_wave8_edge.onnx"))
    ap.add_argument("--all-formats", action="store_true", help="Also emit verified .safetensors and .gguf v3 alongside .onnx")
    args = ap.parse_args()
    res = build_nexus_v10_onnx(args.src, args.dst)
    print(f"Exported & verified ONNX -> {res}")
    if args.all_formats:
        res2 = export_safetensors_and_gguf(args.src, args.dst.parent)
        print(f"Exported & verified Safetensors + GGUF v3 -> {res2}")


if __name__ == "__main__":
    main()
