-- The hub store's rules for live calls, hubs and events (meetups), trader profiles and follows: SQLite's CHECKs and triggers as
-- SurrealDB events. Store database only, applied after 010 and 011 (see there).
--
-- Events run inside the writing transaction, after the change: a THROW undoes
-- the write, as SQLite's BEFORE … RAISE(ABORT) and a failed CHECK did. A
-- brand rule fires when a row is made, and again whenever an update moves
-- the keys it checks.

-- ---- follows ---------------------------------------------------------------------------
-- follows_one_brand: a follow never crosses brands.
DEFINE EVENT OVERWRITE follows_one_brand ON TABLE follows WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.follower_id != $after.follower_id OR $before.provider_id != $after.provider_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.follower_id))
        != (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.provider_id)) THEN {
    THROW "a follow never crosses brands";
};
-- CHECK (follower_id <> provider_id)
DEFINE EVENT OVERWRITE follows_checks ON TABLE follows WHEN $event IN ["CREATE", "UPDATE"] AND $after.follower_id = $after.provider_id THEN {
    THROW "CHECK constraint failed: follower_id <> provider_id";
};

-- ---- live calls ---------------------------------------------------------------------------
-- live_sessions_educator_insert / _update: an educator belongs to the call's brand.
DEFINE EVENT OVERWRITE live_sessions_educator ON TABLE live_sessions WHEN $event IN ["CREATE", "UPDATE"]
    AND $after.educator_id != NONE
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.educator_id)) != $after.tenant_id THEN {
    THROW "an educator belongs to the call's brand";
};
DEFINE EVENT OVERWRITE live_sessions_checks ON TABLE live_sessions WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.title) < 1 OR string::len($after.title) > 120
    OR string::len($after.description) > 2000
    OR $after.duration_min < 1 OR $after.duration_min > 720
    OR $after.members_only NOT IN [0, 1]
    OR $after.status NOT IN ['scheduled', 'cancelled']
) THEN {
    THROW "CHECK constraint failed: live_sessions";
};

-- ---- hubs (venues) and events (meetups) -----------------------------------------------------
DEFINE EVENT OVERWRITE venues_checks ON TABLE venues WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.name) < 1 OR string::len($after.name) > 80
    OR string::len($after.city) > 80
    OR string::len($after.address) > 300
    OR string::len($after.description) > 2000
    OR $after.members_only NOT IN [0, 1]
) THEN {
    THROW "CHECK constraint failed: venues";
};

-- meetups_venue_insert / _update: a hub belongs to the event's brand.
DEFINE EVENT OVERWRITE meetups_venue ON TABLE meetups WHEN $event IN ["CREATE", "UPDATE"]
    AND $after.venue_id != NONE
    AND (SELECT VALUE tenant_id FROM ONLY type::record('venues', $after.venue_id)) != $after.tenant_id THEN {
    THROW "a hub belongs to the event's brand";
};
DEFINE EVENT OVERWRITE meetups_checks ON TABLE meetups WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.title) < 1 OR string::len($after.title) > 120
    OR string::len($after.description) > 4000
    OR string::len($after.location) > 300
    OR ($after.capacity != NONE AND $after.capacity <= 0)
    OR $after.members_only NOT IN [0, 1]
    OR $after.status NOT IN ['scheduled', 'cancelled']
    OR $after.kind NOT IN ['in_person', 'online']
    OR string::len($after.join_url) > 500
    OR ($after.cutoff_min != NONE AND ($after.cutoff_min < 0 OR $after.cutoff_min > 525600))
    OR ($after.repeat_every != NONE AND $after.repeat_every NOT IN ['week', 'month'])
    OR $after.ends_ms <= $after.starts_ms
) THEN {
    THROW "CHECK constraint failed: meetups";
};
-- meetups_series: SQLite's partial index (series_id) WHERE series_id IS NOT NULL. Not unique, so a plain index serves.
DEFINE INDEX OVERWRITE meetups_series ON meetups FIELDS series_id;

-- meetup_rsvps_one_brand: an RSVP never crosses brands.
DEFINE EVENT OVERWRITE meetup_rsvps_one_brand ON TABLE meetup_rsvps WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.user_id != $after.user_id OR $before.meetup_id != $after.meetup_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.user_id))
        != (SELECT VALUE tenant_id FROM ONLY type::record('meetups', $after.meetup_id)) THEN {
    THROW "an RSVP never crosses brands";
};
-- meetup_rsvps_capacity_insert / _update: never more booked than the capacity, whatever writes the row.
-- The event runs after the write, so the row itself is left out of the count (SQLite counted before it).
-- Like SQLite's trigger it binds the booking as it is made, not the stored state: staff may lower a capacity
-- below the places already booked, so a copy (`$gd_copying`) brings such rows across as they are.
DEFINE EVENT OVERWRITE meetup_rsvps_capacity ON TABLE meetup_rsvps WHEN !$gd_copying AND $after.state = 'booked'
    AND ($event = "CREATE" OR ($event = "UPDATE" AND $before.state != 'booked')) THEN {
    LET $cap = (SELECT VALUE capacity FROM ONLY type::record('meetups', $after.meetup_id));
    IF $cap != NONE AND count(SELECT VALUE id FROM meetup_rsvps WHERE meetup_id = $after.meetup_id AND state = 'booked' AND id != $after.id) >= $cap {
        THROW "this event is full";
    };
};
-- CHECK (state IN ('booked', 'waiting'))
DEFINE EVENT OVERWRITE meetup_rsvps_checks ON TABLE meetup_rsvps WHEN $event IN ["CREATE", "UPDATE"] AND $after.state NOT IN ['booked', 'waiting'] THEN {
    THROW "CHECK constraint failed: state IN ('booked', 'waiting')";
};

-- ---- trader profiles ---------------------------------------------------------------------------
-- trader_profiles_in_tenant: a profile belongs to its trader's brand.
DEFINE EVENT OVERWRITE trader_profiles_in_tenant ON TABLE trader_profiles WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.user_id != $after.user_id OR $before.tenant_id != $after.tenant_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.user_id)) != $after.tenant_id THEN {
    THROW "a profile belongs to its trader's brand";
};
DEFINE EVENT OVERWRITE trader_profiles_checks ON TABLE trader_profiles WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.headline) > 120
    OR string::len($after.bio) > 4000
    OR string::len($after.learning_notes) > 8000
) THEN {
    THROW "CHECK constraint failed: trader_profiles";
};
DEFINE EVENT OVERWRITE trader_path_checks ON TABLE trader_path WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.position < 0
    OR $after.kind NOT IN ['course', 'lesson', 'link', 'note']
    OR string::len($after.title) < 1 OR string::len($after.title) > 120
    OR string::len($after.note) > 1000
) THEN {
    THROW "CHECK constraint failed: trader_path";
};
