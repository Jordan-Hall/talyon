"""Tick replay and chronological model comparison using the live native C kernel.

No broker connection or order submission. Inputs and costs are explicit; the
reported results describe the supplied dataset and model, not future returns.
"""
from __future__ import annotations

import argparse
import bisect
import csv
import ctypes as ct
import dataclasses as dc
import hashlib
import json
import math
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
from collections import Counter, deque
from typing import Iterable, Sequence

ROOT = Path(__file__).resolve().parents[1]
NATIVE = ROOT / "crates/talyon-core/native"
MODEL_VERSION = "gd-deterministic-v1"
DAY_MS = 86_400_000


@dc.dataclass(frozen=True)
class Tick:
    time_ms: int
    bid: float
    ask: float


@dc.dataclass(frozen=True)
class Bar:
    time: int
    open: float
    high: float
    low: float
    close: float


@dc.dataclass(frozen=True)
class ModelConfig:
    fast: int = 12
    slow: int = 48
    atr: int = 14
    breakout: int = 20
    efficiency: int = 20
    trend_min_er: float = 0.35
    range_max_er: float = 0.20
    trend_separation_atr: float = 0.25
    range_z: float = 1.5
    stop_atr: float = 2.0
    stop_distance: float = 0.0


@dc.dataclass(frozen=True)
class StrategyConfig:
    model: ModelConfig = dc.field(default_factory=ModelConfig)
    timeframe_seconds: int = 900
    tp_r: float = 2.0
    cooldown_bars: int = 0

    def validate(self) -> None:
        if self.timeframe_seconds not in (60, 300, 900, 1800, 3600, 14400, 86400):
            raise ValueError("Unsupported timeframe_seconds")
        if not math.isfinite(self.tp_r) or self.tp_r <= 0:
            raise ValueError("tp_r must be finite and positive")
        if not isinstance(self.cooldown_bars, int) or self.cooldown_bars < 0:
            raise ValueError("cooldown_bars must be a nonnegative integer")


@dc.dataclass(frozen=True)
class RiskPolicy:
    target_risk_pct: float = 0.5
    account_risk_cap_pct: float = 3.0
    minimum_lot_overrisk: bool = False
    threshold_cash: float = 750.0
    threshold_currency: str = "USD"

    def validate(self) -> None:
        for name in ("target_risk_pct", "account_risk_cap_pct"):
            value = getattr(self, name)
            if not math.isfinite(value) or not 0 < value <= 100:
                raise ValueError(f"{name} must be in (0,100]")
        if not math.isfinite(self.threshold_cash) or self.threshold_cash <= 0:
            raise ValueError("threshold_cash must be positive")
        if len(self.threshold_currency) != 3 or not all("A" <= c <= "Z" for c in self.threshold_currency):
            raise ValueError("threshold_currency must be an uppercase three-letter account currency")

    def small(self, equity: float, currency: str) -> bool:
        return (self.minimum_lot_overrisk and currency == self.threshold_currency
                and math.isfinite(equity) and 0 < equity < self.threshold_cash)


@dc.dataclass(frozen=True)
class BrokerSpec:
    symbol: str
    currency: str
    tick_size: float
    tick_value_loss: float
    tick_value_profit: float
    minimum_lot: float
    volume_step: float
    maximum_lot: float
    minimum_stop_distance: float
    margin_per_lot: float
    commission_round_trip_per_lot: float
    slippage_ticks: float
    stop_out_pct: float
    carry_long_per_day_per_lot: float = 0.0
    carry_short_per_day_per_lot: float = 0.0
    rollover_hour_utc: int = 0
    triple_weekday: int = -1

    def validate(self) -> None:
        if not self.symbol or len(self.currency) != 3:
            raise ValueError("Exact broker symbol and account currency are required")
        positive = ("tick_size", "tick_value_loss", "tick_value_profit", "minimum_lot",
                    "volume_step", "maximum_lot", "margin_per_lot")
        nonnegative = ("minimum_stop_distance", "commission_round_trip_per_lot",
                       "slippage_ticks", "stop_out_pct")
        for name in positive + nonnegative:
            value = getattr(self, name)
            if not math.isfinite(value) or (value <= 0 if name in positive else value < 0):
                raise ValueError(f"Invalid broker {name}")
        for name in ("carry_long_per_day_per_lot", "carry_short_per_day_per_lot"):
            if not math.isfinite(getattr(self, name)):
                raise ValueError(f"Invalid broker {name}")
        if self.maximum_lot < self.minimum_lot or not 0 <= self.rollover_hour_utc < 24 or not -1 <= self.triple_weekday <= 6:
            raise ValueError("Invalid lot range or rollover calendar")
        steps = self.minimum_lot / self.volume_step
        if abs(steps-round(steps)) > 1e-7:
            raise ValueError("minimum_lot must lie on the broker volume step")

    def profit(self, side: int, entry: float, exit_price: float, volume: float) -> float:
        change = side * (exit_price-entry)
        value = self.tick_value_profit if change >= 0 else self.tick_value_loss
        return change / self.tick_size * value * volume


class CBar(ct.Structure):
    _fields_ = [("time", ct.c_int64), ("open", ct.c_double), ("high", ct.c_double),
                ("low", ct.c_double), ("close", ct.c_double)]


class CModel(ct.Structure):
    _fields_ = [(name, ct.c_uint32) for name in ("abi", "fast", "slow", "atr", "breakout", "efficiency")] + [
        (name, ct.c_double) for name in ("trend_min_er", "range_max_er", "trend_separation_atr",
                                        "range_z", "stop_atr", "stop_distance")]


class CDecision(ct.Structure):
    _fields_ = [("side", ct.c_int32), ("reason", ct.c_int32), ("atr", ct.c_double),
                ("efficiency", ct.c_double), ("raw_stop", ct.c_double)]


def native_digest() -> str:
    return hashlib.sha256((NATIVE / "gd_deterministic.h").read_bytes()
                          + (NATIVE / "gd_deterministic.c").read_bytes()).hexdigest()


def build_native(output: Path | None = None) -> Path:
    suffix = ".dll" if os.name == "nt" else (".dylib" if os.uname().sysname == "Darwin" else ".so")
    path = output or Path(tempfile.gettempdir()) / f"gd-native-{native_digest()}{suffix}"
    path = path.resolve()
    path.parent.mkdir(parents=True, exist_ok=True)
    if output is None and path.exists():
        return path
    with tempfile.TemporaryDirectory(dir=path.parent) as directory:
        temporary = Path(directory) / path.name
        if os.name == "nt":
            environment = os.environ.copy()
            if not shutil.which("cl.exe"):
                locator = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Microsoft Visual Studio/Installer/vswhere.exe"
                if not locator.exists():
                    raise ValueError("Install Visual Studio C++ Build Tools or supply --library with a compiled native DLL")
                installation = subprocess.check_output([str(locator), "-latest", "-products", "*", "-requires",
                    "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"], text=True).strip()
                setup = Path(installation) / "VC/Auxiliary/Build/vcvars64.bat"
                if not installation or not setup.exists():
                    raise ValueError("Visual Studio x64 C++ tools are required for native replay")
                values = subprocess.check_output(f'cmd.exe /d /s /c ""{setup}" >nul && set"', text=True, timeout=60)
                for line in values.splitlines():
                    key, separator, value = line.partition("=")
                    if separator and key:
                        environment[key.upper()] = value
                environment.pop("Path", None)
            compiler = shutil.which("cl.exe", path=environment.get("PATH", environment.get("Path")))
            exports = ["gd_model_abi", "gd_model_validate", "gd_model_warmup", "gd_model_evaluate", "gd_size", "gd_minimum_exception"]
            subprocess.run([compiler or "cl.exe", "/nologo", "/LD", "/O2", "/std:c11", "/fp:strict",
                            str(NATIVE / "gd_deterministic.c"), "/link", f"/OUT:{temporary}",
                            *[f"/EXPORT:{name}" for name in exports]],
                           cwd=directory, env=environment, check=True, timeout=60, capture_output=True)
            os.replace(temporary, path)
            return path
        compiler = shlex.split(os.environ.get("CC", "cc"))
        if not compiler:
            raise ValueError("CC is empty")
        shared = "-dynamiclib" if suffix == ".dylib" else "-shared"
        subprocess.run(compiler + ["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror",
                       "-fPIC", "-ffp-contract=off", "-fno-fast-math", shared,
                       str(NATIVE / "gd_deterministic.c"), "-lm", "-o", str(temporary)],
                       check=True, timeout=60)
        os.replace(temporary, path)
    return path


class NativeModel:
    def __init__(self, library: Path | None = None) -> None:
        self.library_path = (library or build_native()).resolve()
        self.lib = ct.CDLL(str(self.library_path))
        self.lib.gd_model_abi.argtypes = []
        self.lib.gd_model_abi.restype = ct.c_uint32
        if self.lib.gd_model_abi() != 1:
            raise ValueError("Native model ABI mismatch")
        self.lib.gd_model_validate.argtypes = [ct.POINTER(CModel)]
        self.lib.gd_model_validate.restype = ct.c_int
        self.lib.gd_model_warmup.argtypes = [ct.POINTER(CModel)]
        self.lib.gd_model_warmup.restype = ct.c_size_t
        self.lib.gd_model_evaluate.argtypes = [ct.POINTER(CBar), ct.c_size_t, ct.POINTER(CModel), ct.POINTER(CDecision)]
        self.lib.gd_model_evaluate.restype = ct.c_int
        self.lib.gd_size.argtypes = [ct.c_double]*5 + [ct.c_int, ct.POINTER(ct.c_double)]
        self.lib.gd_size.restype = ct.c_int
        self.lib.gd_minimum_exception.argtypes = [ct.c_double, ct.c_double, ct.c_int, ct.c_int,
                                                 ct.c_int, ct.c_double, ct.c_double]
        self.lib.gd_minimum_exception.restype = ct.c_int

    def config(self, config: ModelConfig) -> CModel:
        for field in ("fast", "slow", "atr", "breakout", "efficiency"):
            value = getattr(config, field)
            if not isinstance(value, int) or isinstance(value, bool) or not 2 <= value <= 256:
                raise ValueError(f"Invalid {field}")
        raw = CModel(1, **dc.asdict(config))
        if self.lib.gd_model_validate(ct.byref(raw)):
            raise ValueError("Native model configuration rejected")
        return raw

    def warmup(self, config: ModelConfig) -> int:
        raw = self.config(config)
        return self.lib.gd_model_warmup(ct.byref(raw))

    def evaluate(self, bars: Sequence[Bar], config: ModelConfig) -> CDecision:
        raw = self.config(config)
        array = (CBar * len(bars))(*(CBar(b.time, b.open, b.high, b.low, b.close) for b in bars))
        out = CDecision()
        code = self.lib.gd_model_evaluate(array, len(bars), ct.byref(raw), ct.byref(out))
        if code:
            raise ValueError(f"Native decision rejected malformed input ({code})")
        return out

    def size(self, budget: float, per_lot: float, spec: BrokerSpec, allow_minimum: bool) -> float | None:
        out = ct.c_double()
        code = self.lib.gd_size(budget, per_lot, spec.minimum_lot, spec.volume_step,
                                spec.maximum_lot, int(allow_minimum), ct.byref(out))
        if code == 1:
            return None
        if code:
            raise ValueError(f"Native sizing rejected input ({code})")
        return out.value

    def exception(self, equity: float, currency: str, policy: RiskPolicy, volume: float, minimum: float) -> bool:
        return bool(self.lib.gd_minimum_exception(equity, policy.threshold_cash, policy.minimum_lot_overrisk,
                    currency == policy.threshold_currency, 1, volume, minimum))


def validate_ticks(ticks: Sequence[Tick]) -> None:
    if not ticks:
        raise ValueError("No ticks supplied")
    previous = -1
    for index, tick in enumerate(ticks):
        if (not isinstance(tick.time_ms, int) or tick.time_ms < 0 or tick.time_ms < previous
                or not math.isfinite(tick.bid) or not math.isfinite(tick.ask)
                or tick.bid <= 0 or tick.ask < tick.bid):
            raise ValueError(f"Invalid/out-of-order tick at index {index}")
        previous = tick.time_ms


def read_ticks(path: Path) -> list[Tick]:
    with path.open(newline="", encoding="utf-8-sig") as stream:
        reader = csv.DictReader(stream)
        if not {"time_ms", "bid", "ask"}.issubset(reader.fieldnames or []):
            raise ValueError("CSV requires time_ms,bid,ask columns in UTC milliseconds")
        ticks = [Tick(int(row["time_ms"]), float(row["bid"]), float(row["ask"])) for row in reader]
    validate_ticks(ticks)
    return ticks


class BarBuilder:
    def __init__(self, timeframe: int) -> None:
        self.timeframe = timeframe
        self.current: Bar | None = None

    def push(self, tick: Tick) -> Bar | None:
        time = tick.time_ms // (self.timeframe*1000) * self.timeframe
        if self.current is None or time > self.current.time:
            closed = self.current
            self.current = Bar(time, tick.bid, tick.bid, tick.bid, tick.bid)
            return closed
        if time < self.current.time:
            raise ValueError("Bar clock moved backwards")
        b = self.current
        self.current = Bar(time, b.open, max(b.high, tick.bid), min(b.low, tick.bid), tick.bid)
        return None


@dc.dataclass
class Position:
    side: int
    volume: float
    entry: float
    stop: float
    target: float
    entry_ms: int
    signal_bar: int
    reason: int
    entry_commission: float
    financing: float
    risk_cash: float
    target_budget_cash: float
    equity_at_entry: float
    minimum_exception: bool


def rounded_stop(raw: float, side: int, tick_size: float) -> float:
    return (math.floor(raw/tick_size) if side == 1 else math.ceil(raw/tick_size))*tick_size


def make_entry(decision: CDecision, bar: Bar, tick: Tick, equity: float, spec: BrokerSpec,
               config: StrategyConfig, policy: RiskPolicy, native: NativeModel) -> tuple[Position | None, str]:
    if equity <= 0:
        return None, "no_equity"
    side = decision.side
    stop = rounded_stop(decision.raw_stop, side, spec.tick_size)
    distance = (bar.close-stop)*side
    if stop <= 0 or distance <= 0 or distance+1e-9 < spec.minimum_stop_distance:
        return None, "invalid_stop"
    target = math.floor((bar.close+side*distance*config.tp_r)/spec.tick_size+0.5)*spec.tick_size
    if target <= 0:
        return None, "invalid_target"
    budget = equity*policy.target_risk_pct/100
    per_lot = distance/spec.tick_size*spec.tick_value_loss
    volume = native.size(budget, per_lot, spec, policy.small(equity, spec.currency))
    if volume is None:
        return None, "minimum_lot_exceeds_target"
    entry = (tick.ask if side == 1 else tick.bid) + side*spec.slippage_ticks*spec.tick_size
    if (entry-stop)*side < spec.minimum_stop_distance or (target-entry)*side <= 0:
        return None, "setup_passed_or_stop_invalid_at_fill"
    risk = (entry-stop)*side/spec.tick_size*spec.tick_value_loss*volume
    exception = native.exception(equity, spec.currency, policy, volume, spec.minimum_lot)
    if risk > equity*policy.account_risk_cap_pct/100+1e-9 and not exception:
        return None, "account_risk_cap"
    fee = spec.commission_round_trip_per_lot*volume/2
    close_quote = tick.bid if side == 1 else tick.ask
    after_fill_equity = equity-fee+spec.profit(side, entry, close_quote, volume)
    required_margin = volume*spec.margin_per_lot
    if required_margin > after_fill_equity+1e-9 or after_fill_equity <= required_margin*spec.stop_out_pct/100:
        return None, "insufficient_margin"
    return Position(side, volume, entry, stop, target, tick.time_ms, bar.time, decision.reason,
                    fee, 0.0, risk, budget, equity, exception), "entered"


def replay(ticks: Sequence[Tick], spec: BrokerSpec, config: StrategyConfig, policy: RiskPolicy,
           initial_equity: float, native: NativeModel, trade_from_ms: int | None = None) -> dict:
    validate_ticks(ticks)
    spec.validate()
    policy.validate()
    config.validate()
    if not math.isfinite(initial_equity) or initial_equity <= 0:
        raise ValueError("initial_equity must be positive")
    start = ticks[0].time_ms if trade_from_ms is None else trade_from_ms
    bars: deque[Bar] = deque(maxlen=native.warmup(config.model))
    builder = BarBuilder(config.timeframe_seconds)
    balance = initial_equity
    peak = initial_equity
    max_drawdown_pct = 0.0
    max_drawdown_cash = 0.0
    min_equity = initial_equity
    position: Position | None = None
    last_entry_bar: int | None = None
    next_rollover: int | None = None
    reasons: Counter[str] = Counter()
    trades: list[dict] = []
    decisions: list[dict] = []
    ruin = False
    evaluations = 0

    def equity_at(tick: Tick) -> float:
        if position is None:
            return balance
        quote = tick.bid if position.side == 1 else tick.ask
        return balance+spec.profit(position.side, position.entry, quote, position.volume)

    def mark(tick: Tick) -> None:
        nonlocal peak, max_drawdown_pct, max_drawdown_cash, min_equity, ruin
        equity = equity_at(tick)
        peak = max(peak, equity)
        min_equity = min(min_equity, equity)
        max_drawdown_cash = max(max_drawdown_cash, peak-equity)
        max_drawdown_pct = max(max_drawdown_pct, (peak-equity)/peak*100)
        ruin = ruin or equity <= 0

    def close(tick: Tick, reason: str, target_fill: bool = False) -> None:
        nonlocal position, balance, next_rollover
        assert position is not None
        p = position
        quote = tick.bid if p.side == 1 else tick.ask
        # Stop gaps fill at the available quote, not at the historical stop.
        exit_price = (p.target if target_fill else quote)-p.side*spec.slippage_ticks*spec.tick_size
        gross = spec.profit(p.side, p.entry, exit_price, p.volume)
        exit_fee = spec.commission_round_trip_per_lot*p.volume/2
        balance += gross-exit_fee
        record = dc.asdict(p) | dict(exit_ms=tick.time_ms, exit=exit_price, outcome=reason, gross=gross,
                    commission=p.entry_commission+exit_fee, net=gross-p.entry_commission-exit_fee-p.financing)
        trades.append(record)
        position = None
        next_rollover = None

    for tick in ticks:
        if position is not None:
            assert next_rollover is not None
            while next_rollover <= tick.time_ms:
                weekday = (next_rollover//DAY_MS+3) % 7
                rate = spec.carry_long_per_day_per_lot if position.side == 1 else spec.carry_short_per_day_per_lot
                fee = rate*position.volume*(3 if weekday == spec.triple_weekday else 1)
                balance -= fee
                position.financing += fee
                next_rollover += DAY_MS
            quote = tick.bid if position.side == 1 else tick.ask
            if equity_at(tick) <= position.volume*spec.margin_per_lot*spec.stop_out_pct/100:
                close(tick, "margin_stop_out")
            elif (quote-position.stop)*position.side <= 0:
                close(tick, "stop")
            elif (quote-position.target)*position.side >= 0:
                close(tick, "target", target_fill=True)
        if tick.time_ms >= start:
            mark(tick)
        closed = builder.push(tick)
        if closed is None:
            continue
        bars.append(closed)
        if tick.time_ms < start:
            continue
        decision = native.evaluate(list(bars), config.model)
        evaluations += 1
        if not decision.side:
            reasons["warmup" if decision.reason == 4 else "no_setup"] += 1
            continue
        reason = "position_limit" if position is not None else ""
        if not reason and last_entry_bar is not None:
            if (closed.time-last_entry_bar)//config.timeframe_seconds < config.cooldown_bars:
                reason = "cooldown"
        if not reason:
            position, reason = make_entry(decision, closed, tick, balance, spec, config, policy, native)
            if position is not None:
                balance -= position.entry_commission
                last_entry_bar = closed.time
                rollover = (tick.time_ms//DAY_MS)*DAY_MS+spec.rollover_hour_utc*3_600_000
                next_rollover = rollover if rollover > tick.time_ms else rollover+DAY_MS
                mark(tick)
        reasons[reason] += 1
        decisions.append(dict(time_ms=tick.time_ms, signal_bar=closed.time, side=decision.side,
                              model_reason=decision.reason, outcome=reason))
    if position is not None:
        close(ticks[-1], "end_of_sample")
        mark(ticks[-1])
    wins = sum(t["net"] > 0 for t in trades)
    gross_wins = sum(max(t["net"], 0) for t in trades)
    gross_losses = -sum(min(t["net"], 0) for t in trades)
    return dict(model_version=MODEL_VERSION, native_source_sha256=native_digest(), initial_equity=initial_equity,
                final_equity=balance, net_profit=balance-initial_equity, currency=spec.currency, symbol=spec.symbol,
                max_drawdown_pct=max_drawdown_pct, max_drawdown_cash=max_drawdown_cash, minimum_equity=min_equity,
                ruined=ruin, trades=len(trades), wins=wins, losses=sum(t["net"] < 0 for t in trades),
                profit_factor=gross_wins/gross_losses if gross_losses else None,
                minimum_lot_exceptions=sum(t["minimum_exception"] for t in trades),
                evaluations=evaluations, reasons=dict(sorted(reasons.items())), fills=trades, decisions=decisions,
                assumptions=dict(tick_replay=True, signals="closed bid bars; fill at following quote",
                    margin_model="explicit constant account-currency margin per lot",
                    valuation="explicit constant profit/loss tick values; no implicit FX conversion",
                    target_fills="target less adverse slippage, no beneficial gap improvement",
                    portfolio="single instrument, one position; not cross-symbol portfolio proof"),
                config=dc.asdict(config), policy=dc.asdict(policy), broker_spec=dc.asdict(spec))


def walk_forward(ticks: Sequence[Tick], spec: BrokerSpec, candidates: Sequence[StrategyConfig], policy: RiskPolicy,
                 equity: float, native: NativeModel, train_days: int, test_days: int, minimum_trades: int = 20) -> dict:
    validate_ticks(ticks)
    if train_days <= 0 or test_days <= 0 or minimum_trades <= 0 or not candidates:
        raise ValueError("Positive train/test windows and minimum trades are required")
    times = [tick.time_ms for tick in ticks]
    cut = times[0]+train_days*DAY_MS
    folds = []
    while cut < times[-1]:
        left = bisect.bisect_left(times, cut-train_days*DAY_MS)
        mid = bisect.bisect_left(times, cut)
        end_ms = cut+test_days*DAY_MS
        end = bisect.bisect_left(times, end_ms)
        if end_ms > times[-1] or mid <= left or end <= mid:
            break
        training = []
        for index, candidate in enumerate(candidates):
            result = replay(ticks[left:mid], spec, candidate, policy, equity, native)
            eligible = result["trades"] >= minimum_trades and result["net_profit"] > 0 and not result["ruined"]
            score = result["net_profit"] / max(result["max_drawdown_cash"], equity*0.001)
            training.append(dict(candidate=index, eligible=eligible, score=score,
                                 trades=result["trades"], net_profit=result["net_profit"], drawdown=result["max_drawdown_pct"]))
        eligible = [item for item in training if item["eligible"]]
        selected = max(eligible, key=lambda r: (r["score"], -r["candidate"]))["candidate"] if eligible else None
        # The training tail warms indicators, but cannot open any test position.
        testing = replay(ticks[left:end], spec, candidates[selected], policy, equity, native, trade_from_ms=cut) if selected is not None else None
        folds.append(dict(train_from=times[left], test_from=cut, test_to=end_ms,
                          selected=selected, selection_uses="training_only", training=training, test=testing))
        cut = end_ms
    if not folds:
        raise ValueError("Dataset does not contain a complete training and test fold")
    return dict(model_version=MODEL_VERSION, folds=folds, candidates=[dc.asdict(c) for c in candidates],
                independent_fold_capital=True, initial_equity_per_fold=equity,
                note="Fold results are not a compounded portfolio. Reserve separate untouched data before any live promotion.")



def locked_holdout(ticks: Sequence[Tick], spec: BrokerSpec, candidates: Sequence[StrategyConfig],
                   policy: RiskPolicy, equity: float, native: NativeModel, holdout_days: int,
                   train_days: int, minimum_trades: int = 20) -> dict:
    validate_ticks(ticks)
    if holdout_days <= 0 or train_days <= 0 or not candidates or minimum_trades <= 0:
        raise ValueError("Invalid locked-holdout configuration")
    cut = ticks[-1].time_ms-holdout_days*DAY_MS
    times = [tick.time_ms for tick in ticks]
    left = bisect.bisect_left(times, cut-train_days*DAY_MS)
    mid = bisect.bisect_left(times, cut)
    if cut-train_days*DAY_MS < times[0] or mid <= left or mid >= len(ticks):
        raise ValueError("Dataset is too short for the untouched holdout")
    scores = []
    for index, config in enumerate(candidates):
        r = replay(ticks[left:mid], spec, config, policy, equity, native)
        eligible = r["trades"] >= minimum_trades and r["net_profit"] > 0 and not r["ruined"]
        scores.append(dict(candidate=index, eligible=eligible,
                           score=r["net_profit"]/max(r["max_drawdown_cash"], equity*0.001),
                           trades=r["trades"], net_profit=r["net_profit"]))
    qualified = [r for r in scores if r["eligible"]]
    chosen = max(qualified, key=lambda r: (r["score"], -r["candidate"]))["candidate"] if qualified else None
    result = replay(ticks[left:], spec, candidates[chosen], policy, equity, native, trade_from_ms=cut) if chosen is not None else None
    return dict(holdout_from=cut, holdout_to=times[-1], selected=chosen, training=scores, test=result,
                selection_uses="pre_holdout_training_only",
                warning="Do not retune against this holdout and continue to describe it as untouched.")


def cost_stress(ticks: Sequence[Tick], spec: BrokerSpec, multiplier: float) -> tuple[list[Tick], BrokerSpec]:
    if not math.isfinite(multiplier) or multiplier < 1:
        raise ValueError("Cost stress multipliers must be finite and at least one")
    # Bid chart inputs stay fixed; only execution spread and adverse costs change.
    stressed = [Tick(t.time_ms, t.bid, t.bid+(t.ask-t.bid)*multiplier) for t in ticks]
    costs = dc.replace(spec, commission_round_trip_per_lot=spec.commission_round_trip_per_lot*multiplier,
                       slippage_ticks=spec.slippage_ticks*multiplier,
                       carry_long_per_day_per_lot=max(spec.carry_long_per_day_per_lot, 0)*multiplier+min(spec.carry_long_per_day_per_lot, 0),
                       carry_short_per_day_per_lot=max(spec.carry_short_per_day_per_lot, 0)*multiplier+min(spec.carry_short_per_day_per_lot, 0))
    return stressed, costs


def strategy_from_json(value: dict) -> StrategyConfig:
    value = dict(value)
    value["model"] = ModelConfig(**value.get("model", {}))
    return StrategyConfig(**value)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("replay", "walk-forward"))
    parser.add_argument("--ticks", type=Path, required=True)
    parser.add_argument("--spec", type=Path, required=True)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--equities", default="100,250,749.99,750,1000")
    parser.add_argument("--library", type=Path)
    parser.add_argument("--train-days", type=int, default=90)
    parser.add_argument("--test-days", type=int, default=30)
    parser.add_argument("--minimum-trades", type=int, default=20)
    parser.add_argument("--holdout-days", type=int, default=30)
    parser.add_argument("--cost-multipliers", default="1,2")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--html", type=Path, help="Write an offline interactive research report")
    args = parser.parse_args()
    try:
        ticks = read_ticks(args.ticks)
        spec = BrokerSpec(**json.loads(args.spec.read_text()))
        settings = json.loads(args.config.read_text())
        policy = RiskPolicy(**settings["risk"])
        strategies = [strategy_from_json(c) for c in settings["candidates"]]
        if not strategies:
            raise ValueError("At least one candidate is required")
        native = NativeModel(args.library)
        results = {}
        for multiplier_text in args.cost_multipliers.split(","):
            scenario_ticks, scenario_spec = cost_stress(ticks, spec, float(multiplier_text))
            scenario = {}
            for raw in args.equities.split(","):
                equity = float(raw)
                if args.mode == "replay":
                    scenario[raw] = [replay(scenario_ticks, scenario_spec, s, policy, equity, native) for s in strategies]
                else:
                    if args.holdout_days <= 0:
                        raise ValueError("walk-forward CLI requires a positive untouched holdout window")
                    cut = scenario_ticks[-1].time_ms-args.holdout_days*DAY_MS
                    development = [t for t in scenario_ticks if t.time_ms < cut]
                    scenario[raw] = dict(
                        development=walk_forward(development, scenario_spec, strategies, policy, equity, native,
                                                 args.train_days, args.test_days, args.minimum_trades),
                        holdout=locked_holdout(scenario_ticks, scenario_spec, strategies, policy, equity, native,
                                               args.holdout_days, args.train_days, args.minimum_trades))
            results[multiplier_text] = scenario
        if __package__:
            from research.report import quality, render
        else:
            from report import quality, render
        report = dict(mode=args.mode, results=results, data_quality=quality(ticks),
                      input_sha256={name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in
                                    (("ticks", args.ticks), ("spec", args.spec), ("config", args.config))},
                      native_binary_sha256=hashlib.sha256(native.library_path.read_bytes()).hexdigest())
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(report, indent=2, sort_keys=True, allow_nan=False)+"\n")
        if args.html:
            render(report, args.html)
    except (ValueError, OSError, TypeError, KeyError, subprocess.SubprocessError) as exc:
        parser.exit(1, f"Backtest failed: {exc}\n")


if __name__ == "__main__":
    main()
