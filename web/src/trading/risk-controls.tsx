import type {Json} from '../api/trading';
import type {ReactNode} from 'react';
import {Problem} from '../api/http';

type Settings = {[key: string]: Json};
export type RiskField =
  | 'account_risk_cap_pct' | 'signal_daily_loss_pct' | 'currency_exposure_cap_pct' | 'account_max_leverage'
  | 'default_rules.breakeven.enabled' | 'default_rules.breakeven.trigger.unit'
  | 'default_rules.breakeven.trigger.value' | 'default_rules.breakeven.lock_pips'
  | 'default_rules.trailing.enabled' | 'default_rules.trailing.activate_after.unit'
  | 'default_rules.trailing.activate_after.value' | 'default_rules.trailing.distance_pips' | 'default_rules.trailing.step_pips'
  | 'daily_target.enabled' | 'daily_target.target_pct' | 'daily_target.mode'
  | 'daily_target.reduced_risk_pct' | 'daily_target.trail_pct' | 'daily_target.step_pct' | 'daily_target.lock_target'
  | 'default_rules.layering.enabled' | 'default_rules.layering.count' | 'default_rules.layering.mode'
  | 'close_in_profit.enabled' | 'close_in_profit.target_cash' | 'close_in_profit.target_pct'
  | 'drift_monitor.enabled' | 'allow_hedging';

function object(value: Json | undefined): Settings {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? value : {};
}
export function riskValue(settings: Settings, field: RiskField): Json | undefined {
  let value: Json | undefined = settings;
  for (const key of field.split('.')) value = object(value)[key];
  return value;
}
export function riskPatch(settings: Settings, field: RiskField, value: Json): Settings {
  function apply(current: Settings, keys: string[]): Settings {
    const [key, ...rest] = keys;
    if (key === undefined) return current;
    return {...current, [key]: rest.length ? apply(object(current[key]), rest) : value};
  }
  return apply(settings, field.split('.'));
}

/** The account's layering mode (gd-core settings.rs LayerMode); an older file without one is evenly spaced pullbacks of 20 pips. */
export function layerMode(settings: Settings): Settings {
  const mode = object(riskValue(settings, 'default_rules.layering.mode'));
  return typeof mode.mode === 'string' ? mode : {mode: 'pips', spacing_pips: 20};
}
/** The mode after choosing `kind`: the current one when it is already that kind, else that kind's defaults. */
export function chooseLayerMode(current: Settings, kind: 'with_trade' | 'pips' | 'levels'): Settings {
  if (current.mode === kind) return current;
  if (kind === 'with_trade') return {mode: 'with_trade', step_r: 1, max_adds: 2, require_protected: true};
  return kind === 'levels' ? {mode: 'levels', min_gap_pips: 10} : {mode: 'pips', spacing_pips: 20};
}

export function validateRiskSettings(settings: Settings): void {
  const limits: [RiskField, number][] = [
    ['account_risk_cap_pct', 100], ['signal_daily_loss_pct', 100],
    ['currency_exposure_cap_pct', 100], ['account_max_leverage', 500],
    ['daily_target.target_pct', 100], ['daily_target.reduced_risk_pct', 100],
    ['daily_target.trail_pct', 50], ['daily_target.step_pct', 50],
    ['close_in_profit.target_cash', Infinity], ['close_in_profit.target_pct', 100],
    ['default_rules.breakeven.trigger.value', Infinity], ['default_rules.breakeven.lock_pips', Infinity],
    ['default_rules.trailing.activate_after.value', Infinity], ['default_rules.trailing.distance_pips', Infinity], ['default_rules.trailing.step_pips', Infinity],
  ];
  for (const [field, max] of limits) {
    const value = riskValue(settings, field);
    if (value !== undefined && (typeof value !== 'number' || !Number.isFinite(value) || value < 0 || value > max)) throw new Problem(`Use a finite value between zero and ${Number.isFinite(max) ? max : 'the supported broker range'} for ${field.replaceAll('_', ' ').replaceAll('.', ' / ')}.`);
  }
  if (riskValue(settings, 'default_rules.trailing.enabled') === true && Number(riskValue(settings, 'default_rules.trailing.distance_pips')) <= 0) throw new Problem('Trailing distance must be above zero when trailing is enabled.');
  const layering = object(object(settings.default_rules).layering);
  if (layering.mode !== undefined) {
    const mode = object(layering.mode);
    const n = (v: Json | undefined) => typeof v === 'number' && Number.isFinite(v) ? v : NaN;
    if (mode.mode === 'with_trade') {
      const step = mode.step_r === undefined ? 1 : n(mode.step_r), adds = mode.max_adds === undefined ? 2 : n(mode.max_adds);
      if (!(step > 0 && step <= 20) || !Number.isInteger(adds) || adds < 1 || adds > 10) throw new Problem('Add with the trade needs a step above 0 and at most 20R, and 1 to 10 adds.');
      if (mode.lock_r !== undefined && mode.lock_r !== null && !(n(mode.lock_r) >= 0 && n(mode.lock_r) <= 10)) throw new Problem('Lock profit on every add: keep 0 to 10R.');
    } else if (mode.mode === 'pips') {
      if (layering.enabled === true && !(n(mode.spacing_pips) > 0)) throw new Problem('Evenly spaced pullbacks need a spacing above 0 pips.');
    } else if (mode.mode === 'levels') {
      if (!(n(mode.min_gap_pips) >= 0)) throw new Problem('The gap between support and resistance layers must be 0 pips or more.');
    }
  }
  if (layering.enabled === true && typeof layering.count === 'number' && layering.count < 1) throw new Problem('Allow at least 1 layer when layering is on.');
  if (riskValue(settings, 'daily_target.enabled') === true && (Number(riskValue(settings, 'daily_target.target_pct')) <= 0 || Number(riskValue(settings, 'daily_target.trail_pct')) <= 0)) throw new Problem('Daily target and target trailing distance must be above zero when the daily target is enabled.');
}

export function RiskControls({settings, disabled, onChange}: {settings: Settings; disabled: boolean; onChange: (field: RiskField, value: Json) => void}) {
  function amount(field: RiskField, label: string, max?: number, offWhenMissing = false) {
    const raw = riskValue(settings, field);
    // A cap an older settings file never had is off (gd-core's default 0), not blank.
    const value = raw === undefined && offWhenMissing ? 0 : raw;
    return <label key={field}>{label}<input type="number" min="0" max={max} step="any" required value={typeof value === 'number' ? value : ''} onChange={event => onChange(field, event.target.value === '' ? '' : Number(event.target.value))} /></label>;
  }
  function toggle(field: RiskField, label: string) {
    return <label className="risk-toggle"><input type="checkbox" checked={riskValue(settings, field) === true} onChange={event => onChange(field, event.target.checked)} />{label}</label>;
  }
  function trigger(unit: RiskField, value: RiskField, label: string) {
    return <><label>{label}: measured in<select value={riskValue(settings, unit) === 'cash' ? 'cash' : 'pips'} onChange={event => onChange(unit, event.target.value)}><option value="pips">Pips</option><option value="cash">Account currency</option></select></label>{amount(value, label)}</>;
  }
  return <fieldset disabled={disabled} className="risk-settings" aria-label="Account protection settings">
    <section className="trading-card"><h3>Account limits</h3><p className="trading-muted">How much this account may risk at once, and when signals stop for the day. 0 means off.</p><div className="trading-grid">{amount('account_risk_cap_pct', 'Risk cap %', 100)}{amount('signal_daily_loss_pct', 'Daily loss stop %', 100)}{amount('currency_exposure_cap_pct', 'Risk on one currency %', 100, true)}{amount('account_max_leverage', 'Largest total position (times equity)', 500, true)}</div><p className="trading-muted">Risk on one currency adds up every open trade that buys or sells it, such as the dollar across EURUSD and USDJPY. Largest total position caps everything open together as a multiple of equity.</p>{toggle('allow_hedging', 'Allow a buy and a sell on one market at once (hedging)')}</section>
    <section className="trading-card"><h3>Strategy checks</h3><p className="trading-muted">Compares each automatic strategy's live trades with its backtest. When live results fall well below what the backtest showed, the strategy switches to Alert and says why. Off by default.</p>{toggle('drift_monitor.enabled', 'Pause strategies that drift from their backtest')}</section>
    <section className="trading-card"><h3>Auto breakeven</h3><p className="trading-muted">Moves the stop to entry, plus the lock, once a trade is this far ahead. Applies to every market without its own rule.</p>{toggle('default_rules.breakeven.enabled', 'Auto breakeven on')}<div className="trading-grid">{trigger('default_rules.breakeven.trigger.unit', 'default_rules.breakeven.trigger.value', 'Move stop to entry after')}{amount('default_rules.breakeven.lock_pips', 'Lock in (pips beyond entry)')}</div></section>
    <section className="trading-card"><h3>Trailing stop</h3><p className="trading-muted">Once started, the stop follows price at this distance, in steps. It only ever tightens.</p>{toggle('default_rules.trailing.enabled', 'Trailing stop on')}<div className="trading-grid">{trigger('default_rules.trailing.activate_after.unit', 'default_rules.trailing.activate_after.value', 'Start trailing after')}{amount('default_rules.trailing.distance_pips', 'Distance behind price (pips)')}{amount('default_rules.trailing.step_pips', 'Step (pips)')}</div></section>
    <LayeringSection settings={settings} onChange={onChange} toggle={toggle} amount={amount} />
    <section className="trading-card"><h3>Close all when in profit</h3><p className="trading-muted">Close every open trade once together they are up this much, after swap and commission. 0 means not used; with both set, whichever comes first. Off by default.</p>{toggle('close_in_profit.enabled', 'Close all when in profit')}<div className="trading-grid">{amount('close_in_profit.target_cash', 'Target ($)', undefined, true)}{amount('close_in_profit.target_pct', 'Target (% of equity)', 100, true)}</div></section>
    <section className="trading-card"><h3>Daily target</h3><p className="trading-muted">Bank the day once it is up this much. It counts open profit, and once reached it holds for the rest of the broker day.</p>{toggle('daily_target.enabled', 'Daily target on')}<div className="trading-grid">{amount('daily_target.target_pct', 'Daily target %', 100)}<label>Once the target is reached<select value={typeof riskValue(settings, 'daily_target.mode') === 'string' ? String(riskValue(settings, 'daily_target.mode')) : 'stop'} onChange={event => onChange('daily_target.mode', event.target.value)}><option value="stop">Stop for today</option><option value="reduce">Trade smaller</option><option value="continue">Carry on</option></select></label>{amount('daily_target.reduced_risk_pct', 'Risk per automatic trade after the target %', 100)}{amount('daily_target.trail_pct', 'Trail behind price (% of price)', 50)}{amount('daily_target.step_pct', 'Step (% of price)', 50)}</div>{toggle('daily_target.lock_target', 'Lock in the target')}</section>
  </fieldset>;
}

function LayeringSection({settings, onChange, toggle, amount}: {
  settings: Settings; onChange: (field: RiskField, value: Json) => void;
  toggle: (field: RiskField, label: string) => ReactNode; amount: (field: RiskField, label: string, max?: number) => ReactNode;
}) {
  const mode = layerMode(settings);
  const kind = mode.mode === 'with_trade' ? 'with_trade' : mode.mode === 'levels' ? 'levels' : 'pips';
  const set = (key: string, value: Json) => onChange('default_rules.layering.mode', {...mode, [key]: value});
  const field = (key: string, label: string, fallback: number, attrs: {min?: number; max?: number; step?: string} = {}) => (
    <label key={key}>{label}<input type="number" min={attrs.min ?? 0} max={attrs.max} step={attrs.step ?? 'any'} required
      value={typeof mode[key] === 'number' ? mode[key] as number : fallback}
      onChange={event => set(key, event.target.value === '' ? '' : Number(event.target.value))} /></label>
  );
  return <section className="trading-card"><h3>Layering</h3>
    <p className="trading-muted">Adds more trades to a position, one of two ways. Applies to every market without its own rule.</p>
    {toggle('default_rules.layering.enabled', 'Layering on')}
    <fieldset className="risk-choice"><legend>How it adds</legend>
      <label><input type="radio" name="layer-mode" checked={kind === 'with_trade'} onChange={() => onChange('default_rules.layering.mode', chooseLayerMode(mode, 'with_trade'))} />Add with the trade
        <span className="trading-muted"> · adds only while the trade is winning, each time it moves further your way.</span></label>
      <label><input type="radio" name="layer-mode" checked={kind !== 'with_trade'} onChange={() => onChange('default_rules.layering.mode', chooseLayerMode(mode, 'pips'))} />Add on pullbacks (against the move)
        <span className="trading-muted"> · adds as price comes back against the trade, averaging into it.</span></label>
    </fieldset>
    {kind === 'with_trade'
      ? <div className="trading-grid">
          {field('step_r', 'Add every (R)', 1, {max: 20})}
          {field('max_adds', 'Most adds', 2, {min: 1, max: 10, step: '1'})}
          <label className="risk-toggle"><input type="checkbox" checked={typeof mode.lock_r === 'number'} onChange={event => set('lock_r', event.target.checked ? 0 : null)} />Lock profit on every add
            <span className="trading-muted"> · Each add moves every stop to where the whole trade still makes at least this much, so an add never turns a winner into a loser. No break-even needed first.</span></label>
          {typeof mode.lock_r === 'number'
            ? field('lock_r', 'Keep at least (R, 0 = break-even)', 0, {max: 10})
            : <label className="risk-toggle"><input type="checkbox" checked={mode.require_protected !== false} onChange={event => set('require_protected', event.target.checked)} />Only after break-even</label>}
        </div>
      : <div className="trading-grid">
          <label>Where<select value={kind} onChange={event => onChange('default_rules.layering.mode', chooseLayerMode(mode, event.target.value === 'levels' ? 'levels' : 'pips'))}>
            <option value="pips">Evenly spaced</option><option value="levels">At support and resistance</option>
          </select></label>
          {kind === 'pips' ? field('spacing_pips', 'Spacing (pips)', 20) : field('min_gap_pips', 'Least gap between layers (pips)', 10)}
          {amount('default_rules.layering.count', 'Most layers')}
        </div>}
  </section>;
}
