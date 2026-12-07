-- name: schema
CREATE TABLE IF NOT EXISTS supervision_accounts (
    account TEXT PRIMARY KEY,
    policy_json TEXT NOT NULL DEFAULT '{}',
    baseline_equity REAL NOT NULL CHECK(baseline_equity >= 0 AND baseline_equity < 1e100),
    equity REAL NOT NULL CHECK(equity >= 0 AND equity < 1e100),
    peak_equity REAL NOT NULL CHECK(peak_equity >= 0 AND peak_equity < 1e100),
    source_ms INTEGER NOT NULL CHECK(source_ms >= 0),
    clock_ms INTEGER NOT NULL CHECK(clock_ms >= 0),
    paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
    pause_reason TEXT NOT NULL DEFAULT '',
    hard_stop TEXT,
    revision INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS supervision_attempts (
    account TEXT NOT NULL REFERENCES supervision_accounts(account),
    mutation_id TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('house','provider','manual')),
    status TEXT NOT NULL CHECK(status IN ('prepared','accepted','rejected','unknown')),
    estimated_cost_cash REAL NOT NULL CHECK(estimated_cost_cash >= 0 AND estimated_cost_cash < 1e100),
    risk_cash REAL NOT NULL CHECK(risk_cash >= 0 AND risk_cash < 1e100),
    created_ms INTEGER NOT NULL CHECK(created_ms >= 0),
    completed_ms INTEGER,
    receipt_json TEXT,
    error TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(account, mutation_id)
);
CREATE INDEX IF NOT EXISTS supervision_attempt_time ON supervision_attempts(account, created_ms);
CREATE INDEX IF NOT EXISTS supervision_attempt_status ON supervision_attempts(account, status);
CREATE TABLE IF NOT EXISTS supervision_decisions (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    account TEXT NOT NULL REFERENCES supervision_accounts(account),
    mutation_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    reason TEXT NOT NULL,
    origin TEXT NOT NULL,
    estimated_cost_cash REAL NOT NULL,
    risk_cash REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS supervision_decision_account ON supervision_decisions(account, seq);

-- name: observe
INSERT INTO supervision_accounts(account, baseline_equity, equity, peak_equity, source_ms, clock_ms)
VALUES(:account, :equity, :equity, :equity, :source_ms, :now_ms)
ON CONFLICT(account) DO UPDATE SET
    equity = CASE WHEN excluded.source_ms >= source_ms THEN excluded.equity ELSE equity END,
    peak_equity = CASE WHEN excluded.source_ms >= source_ms THEN MAX(peak_equity, excluded.equity) ELSE peak_equity END,
    source_ms = MAX(source_ms, excluded.source_ms),
    clock_ms = MAX(clock_ms, excluded.clock_ms);

-- name: account
SELECT policy_json, baseline_equity, equity, peak_equity, source_ms, clock_ms,
       paused, pause_reason, hard_stop, revision
FROM supervision_accounts WHERE account=:account;

-- name: latch
UPDATE supervision_accounts SET hard_stop = CASE
    WHEN hard_stop IS NOT NULL THEN hard_stop
    WHEN :enabled=1 AND :max_loss IS NOT NULL AND baseline_equity-equity >= :max_loss THEN 'loss_limit'
    WHEN :enabled=1 AND :max_drawdown IS NOT NULL AND peak_equity>0
         AND (peak_equity-equity)*100.0/peak_equity >= :max_drawdown THEN 'drawdown_limit'
    ELSE NULL END
WHERE account=:account;

-- name: metrics
SELECT
    COALESCE(SUM(CASE WHEN status<>'rejected' THEN estimated_cost_cash ELSE 0 END),0) AS committed_total,
    COALESCE(SUM(CASE WHEN status IN ('prepared','unknown') OR
        (status='accepted' AND created_ms>:now_ms-3600000) THEN estimated_cost_cash ELSE 0 END),0) AS committed_hour,
    COALESCE(SUM(CASE WHEN status IN ('prepared','unknown') THEN estimated_cost_cash ELSE 0 END),0) AS unconfirmed_cost,
    COALESCE(SUM(CASE WHEN status IN ('prepared','unknown') THEN 1 ELSE 0 END),0) AS unresolved,
    COALESCE(SUM(CASE WHEN status IN ('accepted','rejected','unknown') AND completed_ms>:now_ms-:window_ms THEN 1 ELSE 0 END),0) AS recent_samples,
    COALESCE(SUM(CASE WHEN status IN ('rejected','unknown') AND completed_ms>:now_ms-:window_ms THEN 1 ELSE 0 END),0) AS recent_failures
FROM supervision_attempts WHERE account=:account;

-- name: gate
WITH m AS (
    SELECT
      COALESCE(SUM(CASE WHEN status<>'rejected' THEN estimated_cost_cash ELSE 0 END),0) AS cost_total,
      COALESCE(SUM(CASE WHEN status IN ('prepared','unknown') OR
        (status='accepted' AND created_ms>:now_ms-3600000) THEN estimated_cost_cash ELSE 0 END),0) AS cost_hour,
      COALESCE(SUM(CASE WHEN status IN ('prepared','unknown') THEN 1 ELSE 0 END),0) AS unresolved,
      COALESCE(SUM(CASE WHEN status IN ('accepted','rejected','unknown') AND completed_ms>:now_ms-:window_ms THEN 1 ELSE 0 END),0) AS samples,
      COALESCE(SUM(CASE WHEN status IN ('rejected','unknown') AND completed_ms>:now_ms-:window_ms THEN 1 ELSE 0 END),0) AS failures
    FROM supervision_attempts WHERE account=:account
)
SELECT CASE
    WHEN a.paused=1 THEN 'manual_pause'
    WHEN m.unresolved>0 THEN 'unresolved_entry'
    WHEN :scope=1 AND a.hard_stop IS NOT NULL THEN a.hard_stop
    WHEN :enforce=0 THEN 'allowed'
    WHEN :calibrated=0 AND (:max_cost_total IS NOT NULL OR :max_cost_hour IS NOT NULL OR :min_net_target IS NOT NULL) THEN 'cost_model_not_calibrated'
    WHEN :max_cost_total IS NOT NULL AND m.cost_total+:cost>:max_cost_total+1e-9 THEN 'total_cost_budget'
    WHEN :max_cost_hour IS NOT NULL AND m.cost_hour+:cost>:max_cost_hour+1e-9 THEN 'hourly_cost_budget'
    WHEN :max_failure_pct IS NOT NULL AND m.samples>=:min_samples
         AND m.failures*100.0/MAX(m.samples,1)>=:max_failure_pct THEN 'execution_failure_rate'
    WHEN :max_spread_ticks IS NOT NULL AND :spread_ticks>:max_spread_ticks+1e-9 THEN 'spread_limit'
    WHEN :min_net_target IS NOT NULL AND :net_target IS NULL THEN 'target_required_for_cost_check'
    WHEN :min_net_target IS NOT NULL AND :net_target<:min_net_target-1e-9 THEN 'target_cannot_cover_cost_floor'
    ELSE 'allowed' END
FROM supervision_accounts a CROSS JOIN m WHERE a.account=:account;

-- name: lookup
SELECT payload_json, status, receipt_json FROM supervision_attempts
WHERE account=:account AND mutation_id=:id;

-- name: prepare
INSERT INTO supervision_attempts(account, mutation_id, payload_json, origin, status, estimated_cost_cash, risk_cash, created_ms)
VALUES(:account, :id, :payload, :origin, 'prepared', :cost, :risk, :now_ms);

-- name: finish
UPDATE supervision_attempts SET status=:status, completed_ms=MAX(:now_ms, created_ms, (SELECT clock_ms FROM supervision_accounts WHERE account=:account)), receipt_json=:receipt, error=:error
WHERE account=:account AND mutation_id=:id AND status IN ('prepared','unknown');

-- name: decision
INSERT INTO supervision_decisions(account, mutation_id, at_ms, reason, origin, estimated_cost_cash, risk_cash)
VALUES(:account, :id, :now_ms, :reason, :origin, :cost, :risk);

-- name: recent
SELECT mutation_id, at_ms, reason, origin, estimated_cost_cash, risk_cash
FROM supervision_decisions WHERE account=:account ORDER BY seq DESC LIMIT 100;

-- name: unresolved
SELECT mutation_id, payload_json, created_ms, status FROM supervision_attempts
WHERE account=:account AND status IN ('prepared','unknown') ORDER BY created_ms;

-- name: policy
UPDATE supervision_accounts SET policy_json=:policy, revision=revision+1 WHERE account=:account;

-- name: pause
UPDATE supervision_accounts SET paused=1, pause_reason=:reason WHERE account=:account;

-- name: resume
UPDATE supervision_accounts SET paused=0, pause_reason='', hard_stop=NULL WHERE account=:account;
