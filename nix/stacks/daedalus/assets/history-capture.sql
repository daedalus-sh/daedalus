-- The game history change stream: wave 6.3.2's passive mirror reads it.
-- Applied by daedalus-history-capture (history.nix) as the cluster's
-- superuser on every start; every statement is idempotent. Never by hand.
--
-- Node's tables of area 6.3 (the seven game tables, `nodes`, the two
-- runner tables and the allowlisted `settings` rows) stay authoritative
-- and untouched; this adds a `history` schema beside them.
-- Every write to a captured table takes one
-- writer lock (history.head), so committed transactions get consecutive
-- positions in commit order, and each committed transaction leaves one
-- complete batch of row images: a new image per insert or update, a key
-- tombstone per delete or key change. A reader follows position by
-- position under one epoch; anything else is a gap and takes a snapshot.
--
-- Bounded: the newest 256 batches and 64 MiB of logical images, plus the
-- one being written. A batch over 64 MiB or 100,000 rows, or a row image
-- over 8 MiB, is dropped whole: the reader sees a gap. The queue tables
-- are UNLOGGED: no image is written twice to the WAL, and a crash or a
-- restore from a filesystem snapshot (a crash, to Postgres) empties them,
-- which is a new epoch. A logical restore copies the queue with its old
-- epoch into a new table: the head remembers its own table's OID, and a
-- head whose OID is not its table's is rotated before any write or read
-- uses it. A TRUNCATE of a game table rotates the epoch too. To force a
-- reseed by hand after any other repair: SELECT history.rotate();
SET client_min_messages = warning;
-- No role makes temporary tables here through PUBLIC: the reader can then
-- leave nothing behind in the app's database. The app's role owns the
-- database and keeps TEMP as its owner; no other role that connects
-- (daedalus_history, claude_ro) needs it. app-db's bootstrap revokes ALL
-- from PUBLIC already; this holds it for the reader whatever that does.
DO $$ BEGIN
    EXECUTE format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
END $$;
CREATE SCHEMA IF NOT EXISTS history AUTHORIZATION postgres;
REVOKE ALL ON SCHEMA history FROM PUBLIC;

CREATE UNLOGGED TABLE IF NOT EXISTS history.head (
    singleton boolean PRIMARY KEY CHECK (singleton),
    epoch uuid NOT NULL DEFAULT gen_random_uuid(),
    position bigint NOT NULL DEFAULT 0 CHECK (position >= 0),
    writer xid8,
    relid oid NOT NULL
);
-- A batch is usable only while its complete, ordered rows are present.
CREATE UNLOGGED TABLE IF NOT EXISTS history.batch (
    position bigint PRIMARY KEY,
    start_bytes bigint NOT NULL,
    events integer NOT NULL DEFAULT 0,
    bytes bigint NOT NULL DEFAULT 0
);
CREATE UNLOGGED TABLE IF NOT EXISTS history.event (
    position bigint NOT NULL REFERENCES history.batch(position) ON DELETE CASCADE,
    ordinal bigint GENERATED ALWAYS AS IDENTITY,
    source text NOT NULL,
    removed boolean NOT NULL,
    image jsonb NOT NULL,
    PRIMARY KEY (position, ordinal)
);
REVOKE ALL ON ALL TABLES IN SCHEMA history FROM PUBLIC;

-- The `settings` keys the copy holds: an allowlist, never the table, since
-- a settings row can hold anything the app keeps. The reader sees these
-- through history.settings and is granted nothing on public.settings;
-- agent/store's `SETTINGS` names the same keys and refuses any other.
CREATE OR REPLACE FUNCTION history.setting_keys() RETURNS text[]
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT ARRAY['providers.box']::text[]
$$;
-- Replaced at every start, so a column the app's migrations add is in it
-- before the reader's next snapshot.
CREATE OR REPLACE VIEW history.settings AS
    SELECT * FROM public.settings WHERE key = ANY (history.setting_keys());
REVOKE ALL ON history.settings FROM PUBLIC;

-- A new epoch at position 0 and an empty queue. Serialized with writers by
-- the head's row lock. Any cursor from before is refused from now on.
CREATE OR REPLACE FUNCTION history.rotate() RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE next_epoch uuid;
BEGIN
    INSERT INTO history.head(singleton, relid) VALUES (true, 'history.head'::regclass)
        ON CONFLICT (singleton) DO NOTHING;
    UPDATE history.head SET epoch = gen_random_uuid(), position = 0, writer = NULL,
           relid = 'history.head'::regclass
        WHERE singleton RETURNING epoch INTO STRICT next_epoch;
    DELETE FROM history.batch;
    RETURN next_epoch;
END $$;

-- The head after a crash (absent) or a logical restore (a foreign OID).
-- Called by the unit at every start and by the writer lock. Never
-- rotates a valid head.
CREATE OR REPLACE FUNCTION history.bootstrap() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    INSERT INTO history.head(singleton, relid) VALUES (true, 'history.head'::regclass)
        ON CONFLICT (singleton) DO NOTHING;
    PERFORM 1 FROM history.head WHERE singleton FOR UPDATE;
    IF NOT EXISTS (SELECT 1 FROM history.head
                   WHERE singleton AND relid = 'history.head'::regclass) THEN
        PERFORM history.rotate();
    END IF;
END $$;

-- Taken before any game row changes, held to commit: one writer at a time,
-- so position N+1 can never commit before N. A statement that changes no
-- row locks but allocates no position.
CREATE OR REPLACE FUNCTION history.lock() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM 1 FROM history.head
        WHERE singleton AND relid = 'history.head'::regclass FOR UPDATE;
    IF NOT FOUND THEN
        PERFORM history.bootstrap();
    END IF;
    RETURN NULL;
END $$;

-- Keep whole recent batches only: the newest max_batches positions and
-- max_bytes of logical images. Byte offsets make it independent of the
-- number of rows. Returns where the next batch starts.
CREATE OR REPLACE FUNCTION history.trim(max_batches int, max_bytes bigint) RETURNS bigint
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    tip bigint;
    total bigint;
BEGIN
    SELECT position INTO STRICT tip FROM history.head WHERE singleton FOR UPDATE;
    SELECT start_bytes + bytes INTO total FROM history.batch ORDER BY position DESC LIMIT 1;
    IF NOT FOUND THEN RETURN 0; END IF;
    DELETE FROM history.batch
        WHERE position <= tip - max_batches OR start_bytes < total - max_bytes;
    RETURN total;
END $$;

-- One image per changed row, in the UTC rendering the snapshot uses.
CREATE OR REPLACE FUNCTION history.record() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp
    SET TimeZone = 'UTC' SET extra_float_digits = 1 AS $$
DECLARE
    p bigint;
    tx xid8 := pg_current_xact_id();
    old_key jsonb;
    image_new jsonb;
    image_bytes bigint := 0;
    batch_bytes bigint;
    batch_events int;
    keep_new boolean := TG_OP <> 'DELETE';
    keep_old boolean := TG_OP <> 'INSERT';
BEGIN
    -- `settings`: only the allowlisted keys exist for the reader. A row of
    -- any other key leaves no image and allocates no position; one renamed
    -- out of the allowlist is a deletion, one renamed into it an insert.
    IF TG_TABLE_NAME = 'settings' THEN
        IF keep_new THEN
            keep_new := NEW.key = ANY (history.setting_keys());
        END IF;
        IF keep_old THEN
            keep_old := OLD.key = ANY (history.setting_keys());
        END IF;
        IF NOT (keep_new OR keep_old) THEN
            RETURN NULL;
        END IF;
    END IF;
    SELECT position INTO p FROM history.head WHERE singleton AND writer = tx;
    IF NOT FOUND THEN
        UPDATE history.head SET writer = tx, position = position + 1
            WHERE singleton RETURNING position INTO STRICT p;
        -- The new head already counts towards the 256 positions.
        INSERT INTO history.batch(position, start_bytes)
            VALUES (p, history.trim(256, 67108864));
    ELSIF NOT EXISTS (SELECT 1 FROM history.batch WHERE position = p) THEN
        -- This transaction already went over a cap: it stays a gap.
        RETURN NULL;
    END IF;
    IF keep_new THEN
        image_new := to_jsonb(NEW);
        -- A frame carries its body's stored size, the figure Node's
        -- frameKeys sums (`pg_column_size`): the copy holds the text alone.
        -- Read back from the table (`league_frames_n` is unique), because
        -- NEW's body is already detoasted here: a body stored out of line
        -- measures its in-memory size, not the stored one the view reads.
        IF TG_TABLE_NAME = 'league_frames' THEN
            image_new := image_new || jsonb_build_object('body_bytes',
                (SELECT pg_column_size(f.body) FROM public.league_frames f
                 WHERE f.game_id = NEW.game_id AND f.n = NEW.n));
        END IF;
        image_bytes := octet_length(image_new::text);
        IF image_bytes > 8388608 THEN
            DELETE FROM history.batch WHERE position = p;
            RETURN NULL;
        END IF;
    END IF;
    -- A same-key update overwrites in place; only a deletion or a key
    -- change needs a tombstone for the old key.
    IF keep_old THEN
        CASE TG_TABLE_NAME
            WHEN 'league_games' THEN old_key := jsonb_build_object('game_id', OLD.game_id);
            WHEN 'league_frames' THEN old_key := jsonb_build_object('game_id', OLD.game_id, 'n', OLD.n);
            WHEN 'league_latest' THEN old_key := jsonb_build_object('node_id', OLD.node_id, 'kind', OLD.kind, 'key', OLD.key);
            WHEN 'aoe_clients' THEN old_key := jsonb_build_object('node_id', OLD.node_id);
            WHEN 'aoe_names' THEN old_key := jsonb_build_object('kind', OLD.kind, 'id', OLD.id);
            WHEN 'aoe_games' THEN old_key := jsonb_build_object('key', OLD.key);
            WHEN 'aoe_ops' THEN old_key := jsonb_build_object('key', OLD.key, 'first', OLD.first);
            WHEN 'nodes' THEN old_key := jsonb_build_object('id', OLD.id);
            WHEN 'runner_jobs' THEN old_key := jsonb_build_object('id', OLD.id);
            WHEN 'runners' THEN old_key := jsonb_build_object('name', OLD.name);
            WHEN 'settings' THEN old_key := jsonb_build_object('key', OLD.key);
        END CASE;
        IF image_new @> old_key THEN
            old_key := NULL;
        ELSE
            INSERT INTO history.event(position, source, removed, image)
                VALUES (p, TG_TABLE_NAME, true, old_key);
        END IF;
    END IF;
    IF image_new IS NOT NULL THEN
        INSERT INTO history.event(position, source, removed, image)
            VALUES (p, TG_TABLE_NAME, false, image_new);
    END IF;
    UPDATE history.batch SET
        events = events + num_nonnulls(old_key, image_new),
        bytes = bytes + coalesce(octet_length(old_key::text), 0) + image_bytes
        WHERE position = p RETURNING events, bytes INTO STRICT batch_events, batch_bytes;
    IF batch_bytes > 67108864 OR batch_events > 100000 THEN
        DELETE FROM history.batch WHERE position = p;
    END IF;
    RETURN NULL;
END $$;

-- TRUNCATE fires no row trigger: every cursor before it is void.
CREATE OR REPLACE FUNCTION history.truncated() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM history.rotate();
    RETURN NULL;
END $$;

-- The reader's head: 'epoch:position', or 'none' while there is no valid
-- head (after a crash, before the first write or the unit's bootstrap).
CREATE OR REPLACE FUNCTION history.current() RETURNS text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT coalesce((SELECT replace(epoch::text, '-', '') || ':' || position
                     FROM history.head
                     WHERE singleton AND relid = 'history.head'::regclass), 'none')
$$;

-- 'events|bytes' of the batch at a position, or 'gap' when it is not kept.
CREATE OR REPLACE FUNCTION history.meta(at_position bigint) RETURNS text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT coalesce((SELECT events || '|' || bytes FROM history.batch
                     WHERE position = at_position), 'gap')
$$;

-- The batch after a cursor, one 'source<TAB>0|1<TAB>image' line per row in
-- order, from one snapshot. Never a prefix of a transaction: an absent or
-- incomplete batch, a foreign epoch or an impossible cursor is an error.
CREATE OR REPLACE FUNCTION history.next(expected uuid, cursor_position bigint) RETURNS SETOF text
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    h history.head;
    b history.batch;
BEGIN
    SELECT * INTO h FROM history.head WHERE singleton AND relid = 'history.head'::regclass;
    IF NOT FOUND OR expected IS DISTINCT FROM h.epoch OR cursor_position IS NULL
       OR cursor_position NOT BETWEEN 0 AND h.position THEN
        RAISE EXCEPTION 'snapshot required';
    END IF;
    IF cursor_position = h.position THEN RETURN; END IF;
    SELECT * INTO b FROM history.batch WHERE position = cursor_position + 1;
    IF NOT FOUND OR b.events NOT BETWEEN 1 AND 100000 OR b.bytes NOT BETWEEN 1 AND 67108864 THEN
        RAISE EXCEPTION 'snapshot required';
    END IF;
    IF NOT (SELECT count(*) = b.events AND sum(octet_length(image::text)) = b.bytes
                   AND max(octet_length(image::text)) <= 8388608
            FROM history.event WHERE position = b.position) THEN
        RAISE EXCEPTION 'incomplete batch';
    END IF;
    RETURN QUERY SELECT source || E'\t' || (CASE WHEN removed THEN '1' ELSE '0' END) || E'\t' || image::text
        FROM history.event WHERE position = b.position ORDER BY ordinal;
END $$;

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA history FROM PUBLIC;

-- A table captured for the first time holds rows no batch ever carried:
-- the epoch rotates once, so the reader takes a snapshot that has them.
DO $$
DECLARE
    name text;
    added boolean := false;
BEGIN
    -- The frames as the reader snapshots them, each with its body's stored
    -- size as history.record() writes it. New, it is a new image shape: the
    -- epoch rotates once so the copy reseeds with it. Replaced at every
    -- start; the size comes first so a column the app adds goes after it.
    added := added OR to_regclass('history.league_frames') IS NULL;
    CREATE OR REPLACE VIEW history.league_frames AS
        SELECT pg_column_size(f.body) AS body_bytes, f.* FROM public.league_frames f;
    REVOKE ALL ON history.league_frames FROM PUBLIC;
    FOREACH name IN ARRAY ARRAY['league_games', 'league_frames', 'league_latest',
                                'aoe_clients', 'aoe_names', 'aoe_games', 'aoe_ops', 'nodes',
                                'settings', 'runner_jobs', 'runners']
    LOOP
        added := added OR NOT EXISTS (SELECT 1 FROM pg_trigger
            WHERE tgrelid = format('public.%I', name)::regclass AND tgname = 'history_record');
        EXECUTE format('CREATE OR REPLACE TRIGGER history_truncate AFTER TRUNCATE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION history.truncated()', name);
        EXECUTE format('CREATE OR REPLACE TRIGGER history_lock BEFORE INSERT OR UPDATE OR DELETE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION history.lock()', name);
        EXECUTE format('CREATE OR REPLACE TRIGGER history_record AFTER INSERT OR UPDATE OR DELETE
            ON public.%I FOR EACH ROW EXECUTE FUNCTION history.record()', name);
    END LOOP;
    IF added THEN
        PERFORM history.rotate();
    END IF;
END $$;

SELECT history.bootstrap();
