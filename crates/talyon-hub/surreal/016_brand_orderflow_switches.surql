-- The brand order-flow switches the hub's mirror sends (surreal.rs brand_upsert).
--
-- brand is SCHEMAFULL. These two fields were never defined here, so from the
-- day the hub started sending them every brand write was refused ("statement 2:
-- the query was not executed due to a failed transaction"). Apply before any
-- hub that sends a new brand switch.
--
-- orderflow: the brand's members may see Bitcoin order flow (off: the exchange
-- terms need a written licence first, docs/research/2026-11-16-exchange-data-terms.md).
-- orderflow_gold_hub: gold order flow from the brand's own hub feed.

DEFINE FIELD OVERWRITE switches.orderflow ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.orderflow_gold_hub ON brand TYPE bool DEFAULT false;
-- DEFAULT applies only to new records: brands made before these fields held
-- NONE and every write to them was still refused, so fill them in (22 Nov).
UPDATE brand SET switches.orderflow = switches.orderflow ?? false, switches.orderflow_gold_hub = switches.orderflow_gold_hub ?? false RETURN NONE;
