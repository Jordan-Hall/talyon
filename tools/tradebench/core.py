"""Core registry, statistical testing, and runner for Talyon-TradeBench (NVIDIA NeMo Evaluator-compatible design)."""

from __future__ import annotations

import json
import math
import pathlib
import time
from dataclasses import asdict, dataclass, field
from typing import Any, Callable

import numpy as np

BENCHMARK_REGISTRY: dict[str, dict[str, Any]] = {}
SCORER_REGISTRY: dict[str, Callable[..., dict[str, Any]]] = {}


def scorer(name: str):
    """Register a reusable trading benchmark scorer (NeMo Evaluator `@scorer` pattern)."""

    def _wrap(fn: Callable[..., dict[str, Any]]):
        SCORER_REGISTRY[name] = fn
        return fn

    return _wrap


def benchmark(name: str, scorer_name: str, description: str = "", gate: dict[str, float] | None = None):
    """Register a reproducible trading benchmark task (NeMo Evaluator `@benchmark` pattern)."""

    def _wrap(fn: Callable[..., Any]):
        BENCHMARK_REGISTRY[name] = {
            "name": name,
            "loader": fn,
            "scorer": scorer_name,
            "description": description,
            "gate": gate or {},
        }
        return fn

    return _wrap


class Solver:
    """Pluggable model/strategy interface evaluated identically across every TradeBench task."""

    name: str = "unnamed_solver"
    family: str = "baseline"
    params: int = 0
    latency_us: float = 0.0
    model_size_kb: float = 0.0
    edge_portable: bool = True

    def predict(self, task_data: dict[str, Any]) -> dict[str, Any]:
        raise NotImplementedError


@dataclass
class BenchmarkResult:
    benchmark: str
    solver: str
    family: str
    metrics: dict[str, Any]
    gate_passed: bool
    gate_details: dict[str, bool] = field(default_factory=dict)
    elapsed_s: float = 0.0


def paired_bootstrap_ci(
    a_returns: np.ndarray,
    b_returns: np.ndarray,
    n_boot: int = 2000,
    seed: int = 2026,
) -> dict[str, float]:
    """Paired bootstrap 95% confidence interval and one-sided p-value for mean(A - B) > 0."""
    n = min(len(a_returns), len(b_returns))
    if n < 5:
        return {"delta_total_r": 0.0, "ci_low": 0.0, "ci_high": 0.0, "p_value": 1.0}
    diff = np.asarray(a_returns[:n], dtype=np.float64) - np.asarray(b_returns[:n], dtype=np.float64)
    rng = np.random.default_rng(seed)
    idx = rng.integers(0, n, size=(n_boot, n))
    boot_sums = diff[idx].sum(axis=1)
    obs = float(diff.sum())
    ci_lo, ci_hi = float(np.percentile(boot_sums, 2.5)), float(np.percentile(boot_sums, 97.5))
    p_val = float(np.mean(boot_sums <= 0.0))
    return {
        "delta_total_r": round(obs, 3),
        "ci_low": round(ci_lo, 3),
        "ci_high": round(ci_hi, 3),
        "p_value": round(p_val, 4),
    }


def mcnemar_exact_p(a_correct: np.ndarray, b_correct: np.ndarray) -> float:
    """Two-sided exact McNemar's test p-value (matches NVIDIA NeMo Evaluator statistical suite)."""
    n = min(len(a_correct), len(b_correct))
    if n == 0:
        return 1.0
    a = np.asarray(a_correct[:n], dtype=bool)
    b = np.asarray(b_correct[:n], dtype=bool)
    n01 = int(np.sum((~a) & b))
    n10 = int(np.sum(a & (~b)))
    m = n01 + n10
    if m == 0:
        return 1.0
    k = min(n01, n10)
    # Exact binomial tail: 2 * sum_{i=0..k} C(m, i) * 0.5^m
    if m <= 1000:
        log2 = math.log(2.0)
        p_tail = 0.0
        for i in range(k + 1):
            log_c = math.lgamma(m + 1) - math.lgamma(i + 1) - math.lgamma(m - i + 1) - m * log2
            p_tail += math.exp(log_c)
        return round(min(1.0, 2.0 * p_tail), 5)
    # Continuity-corrected chi-square fallback for very large discordant counts
    chi2 = ((abs(n01 - n10) - 1.0) ** 2) / m
    return round(math.erfc(math.sqrt(chi2 / 2.0)), 5)


class BenchmarkRunner:
    """Executes registered benchmarks across a roster of solvers and produces gated leaderboards."""

    def __init__(self, output_dir: pathlib.Path | None = None):
        self.output_dir = output_dir or (pathlib.Path.cwd() / "build" / "tradebench")
        self.output_dir.mkdir(parents=True, exist_ok=True)
        self.results: list[BenchmarkResult] = []
        self._raw_preds: dict[tuple[str, str], dict[str, Any]] = {}

    def run(self, benchmark_names: list[str], solvers: list[Solver]) -> list[BenchmarkResult]:
        for bname in benchmark_names:
            spec = BENCHMARK_REGISTRY[bname]
            dataset = spec["loader"]()
            score_fn = SCORER_REGISTRY[spec["scorer"]]
            gate_cfg = spec["gate"]

            for slv in solvers:
                t0 = time.perf_counter()
                pred = slv.predict(dataset)
                metrics = score_fn(pred, dataset, slv)
                elapsed = time.perf_counter() - t0
                gate_details: dict[str, bool] = {}
                for k, thr in gate_cfg.items():
                    val = float(metrics.get(k, -1e9))
                    gate_details[k] = val >= thr
                passed = all(gate_details.values()) if gate_details else True
                res = BenchmarkResult(
                    benchmark=bname,
                    solver=slv.name,
                    family=slv.family,
                    metrics=metrics,
                    gate_passed=passed,
                    gate_details=gate_details,
                    elapsed_s=round(elapsed, 3),
                )
                self.results.append(res)
                self._raw_preds[(bname, slv.name)] = pred
        return self.results

    def compare_paired(self, benchmark_name: str, solver_a: str, solver_b: str) -> dict[str, Any]:
        pa = self._raw_preds.get((benchmark_name, solver_a), {})
        pb = self._raw_preds.get((benchmark_name, solver_b), {})
        ra = np.asarray(pa.get("bar_pnl_r", []), dtype=np.float64)
        rb = np.asarray(pb.get("bar_pnl_r", []), dtype=np.float64)
        ca = np.asarray(pa.get("bar_correct", []), dtype=bool)
        cb = np.asarray(pb.get("bar_correct", []), dtype=bool)
        return {
            "benchmark": benchmark_name,
            "solver_a": solver_a,
            "solver_b": solver_b,
            "bootstrap": paired_bootstrap_ci(ra, rb),
            "mcnemar_p": mcnemar_exact_p(ca, cb),
        }

    def export(self, filename_stem: str = "tradebench_leaderboard") -> tuple[pathlib.Path, pathlib.Path]:
        json_path = self.output_dir / f"{filename_stem}.json"
        md_path = self.output_dir / f"{filename_stem}.md"

        payload = {
            "framework": "Talyon-TradeBench v1.0 (NVIDIA NeMo Evaluator architecture)",
            "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "results": [asdict(r) for r in self.results],
        }
        json_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")

        lines = [
            "# Talyon-TradeBench Leaderboard",
            "",
            f"Generated: `{payload['generated_utc']}` | Zero-lookahead strictly unseen evaluation",
            "",
        ]
        by_bench: dict[str, list[BenchmarkResult]] = {}
        for r in self.results:
            by_bench.setdefault(r.benchmark, []).append(r)
        for bname, rows in by_bench.items():
            lines.append(f"## Benchmark: `{bname}`")
            lines.append("")
            lines.append("| Solver | Family | TradeBench Score | Net R (1x) | Net R (2x) | PF | Sharpe | Latency (µs) | Params | Gate |")
            lines.append("|---|---|---:|---:|---:|---:|---:|---:|---:|:---:|")
            rows_sorted = sorted(rows, key=lambda r: float(r.metrics.get("composite_score", -999)), reverse=True)
            for r in rows_sorted:
                m = r.metrics
                lines.append(
                    f"| **{r.solver}** | {r.family} | **{m.get('composite_score', 0):.1f}** | "
                    f"{m.get('net_r_1x', 0):+.1f}R | {m.get('net_r_2x', 0):+.1f}R | "
                    f"{m.get('pf', 0):.3f} | {m.get('sharpe', 0):.2f} | "
                    f"{m.get('latency_us', 0):.1f} | {int(m.get('params', 0)):,} | "
                    f"{'PASS' if r.gate_passed else 'FAIL'} |"
                )
            lines.append("")
        md_path.write_text("\n".join(lines), encoding="utf-8")
        return json_path, md_path
