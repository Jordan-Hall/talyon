"""Talyon-TradeBench — Open Quantitative Trading & Edge-AI Benchmark Framework.

Architecture modeled on NVIDIA NeMo Evaluator:
  - `@benchmark` & `@scorer` registry decorators
  - Pluggable `Solver` interface (plug in local Rust/PyTorch models, LLMs, GBDTs, classical TA, or HTTP APIs)
  - Strict zero-lookahead temporal walk-forward & OOD market transfer enforcement
  - Statistical rigor: Paired Bootstrap 95% CI, Paired Win-Rate/Return Delta p-value, and McNemar's exact test
  - Automated CI gating thresholds & reproducible leaderboard export (JSON + Markdown)
"""

from .core import (
    BENCHMARK_REGISTRY,
    SCORER_REGISTRY,
    BenchmarkResult,
    BenchmarkRunner,
    Solver,
    benchmark,
    mcnemar_exact_p,
    paired_bootstrap_ci,
    scorer,
)

__all__ = [
    "BENCHMARK_REGISTRY",
    "SCORER_REGISTRY",
    "BenchmarkResult",
    "BenchmarkRunner",
    "Solver",
    "benchmark",
    "mcnemar_exact_p",
    "paired_bootstrap_ci",
    "scorer",
]
