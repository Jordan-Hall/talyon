-- Talyon one-app platform: event booking (docs/HUB.md: Hubs and events).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 32;
-- src/meetups.rs, src/ics.rs). Only additions: every statement is OVERWRITE.
--
-- Apply this file before a hub with event booking deploys: event and
-- attends are SCHEMAFULL, so without the new fields every event write the
-- hub's mirror sends is refused.
--
-- What the mirror sends (surreal.rs meetup_sql): an event's kind, cut-off
-- and series; each attends edge's state (booked or waiting), queue order
-- and check-in time. Never sent: an online event's join link, members'
-- calendar feed links (only their hash is kept, and only in the hub), and
-- the reminders sent.

-- ---- events ----------------------------------------------------------------------

-- in_person (at a venue or location) or online (a join link, kept in the hub).
DEFINE FIELD OVERWRITE kind ON event TYPE 'in_person' | 'online' DEFAULT 'in_person';
-- Bookings close this many minutes before the start; NONE: when it ends.
DEFINE FIELD OVERWRITE cutoff_min ON event TYPE option<int> ASSERT $value = NONE OR ($value >= 0 AND $value <= 525600);
-- A weekly or monthly series: the first occurrence's hub id, on every occurrence.
DEFINE FIELD OVERWRITE series ON event TYPE option<int>;
DEFINE FIELD OVERWRITE repeat_every ON event TYPE option<'week' | 'month'>;
DEFINE INDEX OVERWRITE event_series ON event FIELDS brand, series;

-- ---- bookings --------------------------------------------------------------------

-- booked holds a place; waiting is in the queue, served in `seq` order.
-- The hub never books more than an event's capacity.
DEFINE FIELD OVERWRITE state ON attends TYPE 'booked' | 'waiting' DEFAULT 'booked';
DEFINE FIELD OVERWRITE seq ON attends TYPE int DEFAULT 0;
-- When staff checked the member in at the door.
DEFINE FIELD OVERWRITE attended ON attends TYPE option<datetime>;
