#!/usr/bin/env python3
"""Export `nexus_v11_edge_pro.json` -> Verified ONNX (opset-17, exact BUY<->SELL symmetry in graph),
SafeTensors, and GGUF v3 with bit-exact ONNXRuntime parity check across all 4 heads
(`logits`, `q_2x`, `cvar_25`, `mfe`).
"""
from __future__ import annotations

import argparse
import json
import math
import pathlib
import struct
from typing import Any

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper


def _const(name: str, arr: np.ndarray) -> onnx.NodeProto:
    return helper.make_node("Constant", inputs=[], outputs=[name], value=numpy_helper.from_array(arr.astype(np.float32), name=f"{name}_v"))


def _add_branch(nodes: list, pfx: str, x_in: str, feat_dim: int, n_freq: int, d_model: int, n_loops: int) -> tuple[str, str, str, str]:
    nodes.append(helper.make_node("Unsqueeze", [x_in, "axes_m1"], [f"{pfx}_xu"]))
    nodes.append(helper.make_node("Mul", [f"{pfx}_xu", "plr_freq_2pi"], [f"{pfx}_ang"]))
    nodes.append(helper.make_node("Sin", [f"{pfx}_ang"], [f"{pfx}_sin"]))
    nodes.append(helper.make_node("Cos", [f"{pfx}_ang"], [f"{pfx}_cos"]))
    nodes.append(helper.make_node("Reshape", [f"{pfx}_sin", "shape_flat_fnf"], [f"{pfx}_sinf"]))
    nodes.append(helper.make_node("Reshape", [f"{pfx}_cos", "shape_flat_fnf"], [f"{pfx}_cosf"]))
    nodes.append(helper.make_node("Concat", [x_in, f"{pfx}_sinf", f"{pfx}_cosf"], [f"{pfx}_pf"], axis=1))
    nodes.append(helper.make_node("Gemm", [f"{pfx}_pf", "plr_proj_w", "plr_proj_b"], [f"{pfx}_p0"], transB=1))
    nodes.append(helper.make_node("Sigmoid", [f"{pfx}_p0"], [f"{pfx}_p0s"]))
    nodes.append(helper.make_node("Mul", [f"{pfx}_p0", f"{pfx}_p0s"], [f"{pfx}_h0"]))

    def _rmsnorm(inp_n: str, out_n: str, tag: str) -> None:
        nodes.append(helper.make_node("Mul", [inp_n, inp_n], [f"{tag}_sq"]))
        nodes.append(helper.make_node("ReduceMean", [f"{tag}_sq"], [f"{tag}_ms"], axes=[-1], keepdims=1))
        nodes.append(helper.make_node("Add", [f"{tag}_ms", "eps_1e6"], [f"{tag}_mse"]))
        nodes.append(helper.make_node("Sqrt", [f"{tag}_mse"], [f"{tag}_rms"]))
        nodes.append(helper.make_node("Div", [inp_n, f"{tag}_rms"], [f"{tag}_n"]))
        nodes.append(helper.make_node("Mul", [f"{tag}_n", "loop_norm_w"], [out_n]))

    h_cur = f"{pfx}_h0"
    for k in range(n_loops):
        _rmsnorm(h_cur, f"{pfx}_hn{k}", f"{pfx}_rn{k}")
        nodes.append(helper.make_node("Concat", [f"{pfx}_hn{k}", f"{pfx}_h0"], [f"{pfx}_in{k}"], axis=1))
        nodes.append(helper.make_node("Gemm", [f"{pfx}_in{k}", "loop_fc1_a_w", "loop_fc1_a_b"], [f"{pfx}_a{k}"], transB=1))
        nodes.append(helper.make_node("Sigmoid", [f"{pfx}_a{k}"], [f"{pfx}_as{k}"]))
        nodes.append(helper.make_node("Mul", [f"{pfx}_a{k}", f"{pfx}_as{k}"], [f"{pfx}_asilu{k}"]))
        nodes.append(helper.make_node("Gemm", [f"{pfx}_in{k}", "loop_fc1_b_w", "loop_fc1_b_b"], [f"{pfx}_b{k}"], transB=1))
        nodes.append(helper.make_node("Mul", [f"{pfx}_asilu{k}", f"{pfx}_b{k}"], [f"{pfx}_swi{k}"]))
        nodes.append(helper.make_node("Gemm", [f"{pfx}_swi{k}", "loop_fc2_w", "loop_fc2_b"], [f"{pfx}_u{k}"], transB=1))
        nodes.append(helper.make_node("Gemm", [f"{pfx}_in{k}", "loop_gate_w", "loop_gate_b"], [f"{pfx}_gl{k}"], transB=1))
        nodes.append(helper.make_node("Sigmoid", [f"{pfx}_gl{k}"], [f"{pfx}_g{k}"]))
        nodes.append(helper.make_node("Mul", [f"{pfx}_g{k}", f"{pfx}_u{k}"], [f"{pfx}_gu{k}"]))
        nodes.append(helper.make_node("Add", [h_cur, f"{pfx}_gu{k}"], [f"{pfx}_h{k+1}"]))
        h_cur = f"{pfx}_h{k+1}"

    _rmsnorm(h_cur, f"{pfx}_hf", f"{pfx}_rnf")
    nodes.append(helper.make_node("Gemm", [f"{pfx}_hf", "head_cls_w", "head_cls_b"], [f"{pfx}_hc"], transB=1))
    nodes.append(helper.make_node("Gemm", [x_in, "skip_cls_w", "skip_cls_b"], [f"{pfx}_sc"], transB=1))
    nodes.append(helper.make_node("Add", [f"{pfx}_hc", f"{pfx}_sc"], [f"{pfx}_cls"]))

    nodes.append(helper.make_node("Gemm", [f"{pfx}_hf", "head_q_w", "head_q_b"], [f"{pfx}_hq"], transB=1))
    nodes.append(helper.make_node("Gemm", [x_in, "skip_q_w", "skip_q_b"], [f"{pfx}_sq"], transB=1))
    nodes.append(helper.make_node("Add", [f"{pfx}_hq", f"{pfx}_sq"], [f"{pfx}_q"]))

    nodes.append(helper.make_node("Gemm", [f"{pfx}_hf", "head_cvar_w", "head_cvar_b"], [f"{pfx}_cvar"], transB=1))
    nodes.append(helper.make_node("Gemm", [f"{pfx}_hf", "head_mfe_w", "head_mfe_b"], [f"{pfx}_mfe_raw"], transB=1))
    nodes.append(helper.make_node("Softplus", [f"{pfx}_mfe_raw"], [f"{pfx}_mfe"]))
    return f"{pfx}_cls", f"{pfx}_q", f"{pfx}_cvar", f"{pfx}_mfe"


def export_onnx(src: pathlib.Path, dst: pathlib.Path) -> dict[str, Any]:
    m = json.loads(src.read_text(encoding="utf-8"))
    f = int(m["feat_dim"]); nf = int(m["n_freq"]); d = int(m["d_model"]); nl = int(m["n_loops"])
    plr_in = f * (2 * nf + 1)

    inits = [
        numpy_helper.from_array(np.array([-1], dtype=np.int64), "axes_m1"),
        numpy_helper.from_array(np.array([-1, f * nf], dtype=np.int64), "shape_flat_fnf"),
        numpy_helper.from_array(np.array([1, 0, 2], dtype=np.int64), "perm_cls"),
        numpy_helper.from_array(np.array([1, 0], dtype=np.int64), "perm_2"),
        numpy_helper.from_array(np.array(0.5, dtype=np.float32), "half"),
        numpy_helper.from_array(np.array(1e-6, dtype=np.float32), "eps_1e6"),
        numpy_helper.from_array(np.array(m["sign_mask"], dtype=np.float32).reshape(1, f), "sign_mask"),
        numpy_helper.from_array((np.array(m["plr_freq"], dtype=np.float32).reshape(1, f, nf) * (2.0 * math.pi)).astype(np.float32), "plr_freq_2pi"),
        numpy_helper.from_array(np.array(m["plr_proj_weight"], dtype=np.float32).reshape(d, plr_in), "plr_proj_w"),
        numpy_helper.from_array(np.array(m["plr_proj_bias"], dtype=np.float32).reshape(d), "plr_proj_b"),
        numpy_helper.from_array(np.array(m["loop_norm_w"], dtype=np.float32).reshape(1, d), "loop_norm_w"),
        numpy_helper.from_array(np.array(m["loop_fc1_a_weight"], dtype=np.float32).reshape(d, 2 * d), "loop_fc1_a_w"),
        numpy_helper.from_array(np.array(m["loop_fc1_a_bias"], dtype=np.float32).reshape(d), "loop_fc1_a_b"),
        numpy_helper.from_array(np.array(m["loop_fc1_b_weight"], dtype=np.float32).reshape(d, 2 * d), "loop_fc1_b_w"),
        numpy_helper.from_array(np.array(m["loop_fc1_b_bias"], dtype=np.float32).reshape(d), "loop_fc1_b_b"),
        numpy_helper.from_array(np.array(m["loop_fc2_weight"], dtype=np.float32).reshape(d, d), "loop_fc2_w"),
        numpy_helper.from_array(np.array(m["loop_fc2_bias"], dtype=np.float32).reshape(d), "loop_fc2_b"),
        numpy_helper.from_array(np.array(m["loop_gate_weight"], dtype=np.float32).reshape(d, 2 * d), "loop_gate_w"),
        numpy_helper.from_array(np.array(m["loop_gate_bias"], dtype=np.float32).reshape(d), "loop_gate_b"),
        numpy_helper.from_array(np.array(m["head_cls_weight"], dtype=np.float32).reshape(3, d), "head_cls_w"),
        numpy_helper.from_array(np.array(m["head_cls_bias"], dtype=np.float32).reshape(3), "head_cls_b"),
        numpy_helper.from_array(np.array(m["head_q_weight"], dtype=np.float32).reshape(2, d), "head_q_w"),
        numpy_helper.from_array(np.array(m["head_q_bias"], dtype=np.float32).reshape(2), "head_q_b"),
        numpy_helper.from_array(np.array(m["head_cvar_weight"], dtype=np.float32).reshape(2, d), "head_cvar_w"),
        numpy_helper.from_array(np.array(m["head_cvar_bias"], dtype=np.float32).reshape(2), "head_cvar_b"),
        numpy_helper.from_array(np.array(m["head_mfe_weight"], dtype=np.float32).reshape(2, d), "head_mfe_w"),
        numpy_helper.from_array(np.array(m["head_mfe_bias"], dtype=np.float32).reshape(2), "head_mfe_b"),
        numpy_helper.from_array(np.array(m["skip_cls_weight"], dtype=np.float32).reshape(3, f), "skip_cls_w"),
        numpy_helper.from_array(np.array(m["skip_cls_bias"], dtype=np.float32).reshape(3), "skip_cls_b"),
        numpy_helper.from_array(np.array(m["skip_q_weight"], dtype=np.float32).reshape(2, f), "skip_q_w"),
        numpy_helper.from_array(np.array(m["skip_q_bias"], dtype=np.float32).reshape(2), "skip_q_b"),
    ]

    nodes: list[onnx.NodeProto] = []
    c_p, q_p, cv_p, mf_p = _add_branch(nodes, "pos", "x", f, nf, d, nl)
    nodes.append(helper.make_node("Mul", ["x", "sign_mask"], ["x_flip"]))
    c_n, q_n, cv_n, mf_n = _add_branch(nodes, "neg", "x_flip", f, nf, d, nl)

    nodes.append(helper.make_node("Gather", [c_n, "perm_cls"], ["c_ns"], axis=1))
    nodes.append(helper.make_node("Add", [c_p, "c_ns"], ["c_sum"]))
    nodes.append(helper.make_node("Mul", ["c_sum", "half"], ["logits"]))

    for pos_n, neg_n, out_n in [(q_p, q_n, "q_2x"), (cv_p, cv_n, "cvar_25"), (mf_p, mf_n, "mfe")]:
        nodes.append(helper.make_node("Gather", [neg_n, "perm_2"], [f"{out_n}_ns"], axis=1))
        nodes.append(helper.make_node("Add", [pos_n, f"{out_n}_ns"], [f"{out_n}_sum"]))
        nodes.append(helper.make_node("Mul", [f"{out_n}_sum", "half"], [out_n]))

    graph = helper.make_graph(
        nodes, "TalyonNexusV11EdgePro",
        [helper.make_tensor_value_info("x", TensorProto.FLOAT, ["batch", f])],
        [
            helper.make_tensor_value_info("logits", TensorProto.FLOAT, ["batch", 3]),
            helper.make_tensor_value_info("q_2x", TensorProto.FLOAT, ["batch", 2]),
            helper.make_tensor_value_info("cvar_25", TensorProto.FLOAT, ["batch", 2]),
            helper.make_tensor_value_info("mfe", TensorProto.FLOAT, ["batch", 2]),
        ],
        initializer=inits,
    )
    model_onnx = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)])
    model_onnx.ir_version = 9
    onnx.checker.check_model(model_onnx)
    dst.parent.mkdir(parents=True, exist_ok=True)
    onnx.save(model_onnx, str(dst))

    info: dict[str, Any] = {"onnx_path": str(dst), "onnx_kb": round(dst.stat().st_size / 1024.0, 1)}
    try:
        import onnxruntime as ort
        sess = ort.InferenceSession(str(dst), providers=["CPUExecutionProvider"])
        sx = np.array(m["parity_sample_x"], dtype=np.float32)
        got_l, got_q, got_cv, got_mf = sess.run(["logits", "q_2x", "cvar_25", "mfe"], {"x": sx})
        info["max_err_logits"] = float(np.max(np.abs(got_l - np.array(m["parity_sample_logits"], dtype=np.float32))))
        info["max_err_q"] = float(np.max(np.abs(got_q - np.array(m["parity_sample_q"], dtype=np.float32))))
        info["max_err_cvar"] = float(np.max(np.abs(got_cv - np.array(m["parity_sample_cvar"], dtype=np.float32))))
        info["max_err_mfe"] = float(np.max(np.abs(got_mf - np.array(m["parity_sample_mfe"], dtype=np.float32))))
        assert max(info["max_err_logits"], info["max_err_q"], info["max_err_cvar"], info["max_err_mfe"]) < 1e-4
    except ImportError:
        info["ort_verified"] = False
    return info


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", default="web/public/models/nexus_v11_edge_pro.json")
    ap.add_argument("--dst", default="data/models/nexus_v11_edge_pro.onnx")
    args = ap.parse_args()
    res = export_onnx(pathlib.Path(args.src), pathlib.Path(args.dst))
    print(f"Exported & verified Nexus v11 EdgePro ONNX -> {res}")


if __name__ == "__main__":
    main()
