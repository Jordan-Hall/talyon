-- Talyon trader platform, stage 2: shared chart markup, live and copy
-- (docs/superpowers/specs/2026-09-30-trader-platform-design.md).
--
-- Adds what the hub's SQLite store keeps for markup beyond 001_platform.surql,
-- so the two stay one model (gd-hub/src/db.rs migration 7, src/charts.rs).
-- Only additions: every statement is OVERWRITE and nothing here reshapes data.

-- A provider marks charts; the hub's users.provider. (user.role already
-- has 'provider'; this flag lets staff keep a member's hub role and make
-- them a provider too.)
DEFINE FIELD OVERWRITE provider ON user TYPE bool DEFAULT false;

-- Up by one on every change to the chart or its markup; a phone that sees a
-- gap refetches the chart.
DEFINE FIELD OVERWRITE version ON chart TYPE int DEFAULT 1 ASSERT $value >= 1;
-- The app's timeframes.
DEFINE FIELD OVERWRITE timeframe ON chart TYPE string DEFAULT 'H1'
    ASSERT $value IN ['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1'];

-- The drawing's id as the phone made it, unique within its chart.
DEFINE FIELD OVERWRITE drawing_id ON markup TYPE string
    ASSERT $value = /^[A-Za-z0-9_-]{1,64}$/;
DEFINE INDEX OVERWRITE markup_chart_drawing ON markup FIELDS chart, drawing_id UNIQUE;
-- geometry: {shape: 'hline' | 'hray' | 'trend_line' | 'ray' | 'rect' | 'text',
-- points: [[unix seconds, price], ...], width, alert, timeframe}. kind is
-- level (hline, hray), alert (an alerting hline or hray), trend (trend_line,
-- ray), zone (rect) or label (text).
DEFINE FIELD OVERWRITE geometry.shape ON markup TYPE 'hline' | 'hray' | 'trend_line' | 'ray' | 'rect' | 'text';
DEFINE FIELD OVERWRITE geometry.points ON markup TYPE array<array<number, 2>, 2>;
DEFINE FIELD OVERWRITE text ON markup TYPE string DEFAULT ''
    ASSERT string::len($value) <= 200;

-- user->copies->chart: a member mirroring a chart onto their own. The
-- phone draws the copy; the hub records it and streams the changes.
DEFINE TABLE OVERWRITE copies TYPE RELATION FROM user TO chart ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.id OR out.owner = $auth.id
        FOR create WHERE in = $auth.id AND out.brand = $auth.brand AND out.owner != $auth.id
        FOR delete WHERE in = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE created ON copies TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE copies_pair ON copies FIELDS in, out UNIQUE;
