-- The deploy platform's change stream: wave 6.8.2's passive mirror reads it.
-- Applied by daedalus-deploy-capture (daedalus-deploy.nix) as the cluster's
-- superuser on every start; every statement is idempotent. Never by hand.
--
-- Node's six tables of area 6.8 (apps, app_env_vars, app_tasks, deployments,
-- builds, github_deliveries), and its deploy rows of `settings` (below), stay
-- authoritative and untouched; this adds a
-- `deploy_history` schema beside them. The protocol is the game history's
-- (history-capture.sql), with its own writer lock, so a deploy write never
-- waits on a game write or the other way round:
--
-- Every write to a captured table takes one writer lock
-- (deploy_history.head), so committed transactions get consecutive positions
-- in commit order, and each committed transaction leaves one complete batch
-- of row images: a new image per insert or update, a key tombstone per
-- delete or key change. A reader follows position by position under one
-- epoch; anything else is a gap and takes a snapshot.
--
-- Bounded: the newest 256 batches and 64 MiB of logical images, plus the
-- one being written. A batch over 64 MiB or 100,000 rows, or a row image
-- over 8 MiB, is dropped whole: the reader sees a gap. The queue tables are
-- UNLOGGED: a crash or a restore from a filesystem snapshot empties them,
-- which is a new epoch. A logical restore copies the queue with its old
-- epoch into a new table: the head remembers its own table's OID, and a head
-- whose OID is not its table's is rotated before any write or read uses it.
-- A TRUNCATE of a captured table rotates the epoch too. To force a reseed by
-- hand after any other repair: SELECT deploy_history.rotate();
SET client_min_messages = warning;
DO $$ BEGIN
    EXECUTE format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
END $$;
CREATE SCHEMA IF NOT EXISTS deploy_history AUTHORIZATION postgres;
REVOKE ALL ON SCHEMA deploy_history FROM PUBLIC;

CREATE UNLOGGED TABLE IF NOT EXISTS deploy_history.head (
    singleton boolean PRIMARY KEY CHECK (singleton),
    epoch uuid NOT NULL DEFAULT gen_random_uuid(),
    position bigint NOT NULL DEFAULT 0 CHECK (position >= 0),
    writer xid8,
    relid oid NOT NULL
);
CREATE UNLOGGED TABLE IF NOT EXISTS deploy_history.batch (
    position bigint PRIMARY KEY,
    start_bytes bigint NOT NULL,
    events integer NOT NULL DEFAULT 0,
    bytes bigint NOT NULL DEFAULT 0
);
CREATE UNLOGGED TABLE IF NOT EXISTS deploy_history.event (
    position bigint NOT NULL REFERENCES deploy_history.batch(position) ON DELETE CASCADE,
    ordinal bigint GENERATED ALWAYS AS IDENTITY,
    source text NOT NULL,
    removed boolean NOT NULL,
    image jsonb NOT NULL,
    PRIMARY KEY (position, ordinal)
);
REVOKE ALL ON ALL TABLES IN SCHEMA deploy_history FROM PUBLIC;

-- A new epoch at position 0 and an empty queue. Serialized with writers by
-- the head's row lock. Any cursor from before is refused from now on.
CREATE OR REPLACE FUNCTION deploy_history.rotate() RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE next_epoch uuid;
BEGIN
    INSERT INTO deploy_history.head(singleton, relid) VALUES (true, 'deploy_history.head'::regclass)
        ON CONFLICT (singleton) DO NOTHING;
    UPDATE deploy_history.head SET epoch = gen_random_uuid(), position = 0, writer = NULL,
           relid = 'deploy_history.head'::regclass
        WHERE singleton RETURNING epoch INTO STRICT next_epoch;
    DELETE FROM deploy_history.batch;
    RETURN next_epoch;
END $$;

-- The head after a crash (absent) or a logical restore (a foreign OID).
-- Never rotates a valid head.
CREATE OR REPLACE FUNCTION deploy_history.bootstrap() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    INSERT INTO deploy_history.head(singleton, relid) VALUES (true, 'deploy_history.head'::regclass)
        ON CONFLICT (singleton) DO NOTHING;
    PERFORM 1 FROM deploy_history.head WHERE singleton FOR UPDATE;
    IF NOT EXISTS (SELECT 1 FROM deploy_history.head
                   WHERE singleton AND relid = 'deploy_history.head'::regclass) THEN
        PERFORM deploy_history.rotate();
    END IF;
END $$;

-- Taken before any captured row changes, held to commit: one writer at a
-- time, so position N+1 can never commit before N.
CREATE OR REPLACE FUNCTION deploy_history.lock() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM 1 FROM deploy_history.head
        WHERE singleton AND relid = 'deploy_history.head'::regclass FOR UPDATE;
    IF NOT FOUND THEN
        PERFORM deploy_history.bootstrap();
    END IF;
    RETURN NULL;
END $$;

-- Keep whole recent batches only. Returns where the next batch starts.
CREATE OR REPLACE FUNCTION deploy_history.trim(max_batches int, max_bytes bigint) RETURNS bigint
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    tip bigint;
    total bigint;
BEGIN
    SELECT position INTO STRICT tip FROM deploy_history.head WHERE singleton FOR UPDATE;
    SELECT start_bytes + bytes INTO total FROM deploy_history.batch ORDER BY position DESC LIMIT 1;
    IF NOT FOUND THEN RETURN 0; END IF;
    DELETE FROM deploy_history.batch
        WHERE position <= tip - max_batches OR start_bytes < total - max_bytes;
    RETURN total;
END $$;

-- The `settings` rows the deploy platform keeps (lib/repo/settings.ts): the
-- build sweep's and reporter's records and the GitHub App's creation and
-- pending Apply (sops ciphertext and the App's public identity). Only these
-- rows are captured, and the reader sees only these: every other key, the
-- local session secret among them, stays out.
CREATE OR REPLACE FUNCTION deploy_history.settings_keys() RETURNS text[]
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT ARRAY['builds.lastSweep', 'builds.reportFailures', 'github.app.creation',
                 'github.app.pendingApply']
$$;

-- The snapshot's and the verify's read of those rows, for a role granted
-- nothing on `settings` itself.
CREATE OR REPLACE FUNCTION deploy_history.settings_images() RETURNS SETOF text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp
    SET TimeZone = 'UTC' SET extra_float_digits = 1 AS $$
    SELECT to_jsonb(s)::text FROM public.settings s
        WHERE s.key = ANY (deploy_history.settings_keys())
$$;

-- One image per changed row, in the UTC rendering the snapshot uses. Every
-- captured table is keyed by its `id` alone, but `settings`, by its `key`
-- (and only its deploy rows: a write to any other key leaves no batch).
CREATE OR REPLACE FUNCTION deploy_history.record() RETURNS trigger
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
    key_column text := CASE WHEN TG_TABLE_NAME = 'settings' THEN 'key' ELSE 'id' END;
    keep_old boolean := TG_OP <> 'INSERT';
    keep_new boolean := TG_OP <> 'DELETE';
BEGIN
    IF TG_TABLE_NAME = 'settings' THEN
        -- Each record is read only where it exists (OLD in an INSERT is not).
        IF keep_old THEN
            keep_old := OLD.key = ANY (deploy_history.settings_keys());
        END IF;
        IF keep_new THEN
            keep_new := NEW.key = ANY (deploy_history.settings_keys());
        END IF;
        IF NOT (keep_old OR keep_new) THEN
            RETURN NULL;
        END IF;
    END IF;
    SELECT position INTO p FROM deploy_history.head WHERE singleton AND writer = tx;
    IF NOT FOUND THEN
        UPDATE deploy_history.head SET writer = tx, position = position + 1
            WHERE singleton RETURNING position INTO STRICT p;
        INSERT INTO deploy_history.batch(position, start_bytes)
            VALUES (p, deploy_history.trim(256, 67108864));
    ELSIF NOT EXISTS (SELECT 1 FROM deploy_history.batch WHERE position = p) THEN
        -- This transaction already went over a cap: it stays a gap.
        RETURN NULL;
    END IF;
    IF keep_new THEN
        image_new := to_jsonb(NEW);
        image_bytes := octet_length(image_new::text);
        IF image_bytes > 8388608 THEN
            DELETE FROM deploy_history.batch WHERE position = p;
            RETURN NULL;
        END IF;
    END IF;
    -- A same-key update overwrites in place; only a deletion or a key
    -- change needs a tombstone for the old key.
    IF keep_old THEN
        old_key := jsonb_build_object(key_column, to_jsonb(OLD) -> key_column);
        IF image_new @> old_key THEN
            old_key := NULL;
        ELSE
            INSERT INTO deploy_history.event(position, source, removed, image)
                VALUES (p, TG_TABLE_NAME, true, old_key);
        END IF;
    END IF;
    IF image_new IS NOT NULL THEN
        INSERT INTO deploy_history.event(position, source, removed, image)
            VALUES (p, TG_TABLE_NAME, false, image_new);
    END IF;
    UPDATE deploy_history.batch SET
        events = events + num_nonnulls(old_key, image_new),
        bytes = bytes + coalesce(octet_length(old_key::text), 0) + image_bytes
        WHERE position = p RETURNING events, bytes INTO STRICT batch_events, batch_bytes;
    IF batch_bytes > 67108864 OR batch_events > 100000 THEN
        DELETE FROM deploy_history.batch WHERE position = p;
    END IF;
    RETURN NULL;
END $$;

-- TRUNCATE fires no row trigger: every cursor before it is void.
CREATE OR REPLACE FUNCTION deploy_history.truncated() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM deploy_history.rotate();
    RETURN NULL;
END $$;

-- The reader's head: 'epoch:position', or 'none' while there is no valid head.
CREATE OR REPLACE FUNCTION deploy_history.current() RETURNS text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT coalesce((SELECT replace(epoch::text, '-', '') || ':' || position
                     FROM deploy_history.head
                     WHERE singleton AND relid = 'deploy_history.head'::regclass), 'none')
$$;

-- 'events|bytes' of the batch at a position, or 'gap' when it is not kept.
CREATE OR REPLACE FUNCTION deploy_history.meta(at_position bigint) RETURNS text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT coalesce((SELECT events || '|' || bytes FROM deploy_history.batch
                     WHERE position = at_position), 'gap')
$$;

-- The batch after a cursor, one 'source<TAB>0|1<TAB>image' line per row in
-- order, from one snapshot. Never a prefix of a transaction.
CREATE OR REPLACE FUNCTION deploy_history.next(expected uuid, cursor_position bigint) RETURNS SETOF text
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    h deploy_history.head;
    b deploy_history.batch;
BEGIN
    SELECT * INTO h FROM deploy_history.head
        WHERE singleton AND relid = 'deploy_history.head'::regclass;
    IF NOT FOUND OR expected IS DISTINCT FROM h.epoch OR cursor_position IS NULL
       OR cursor_position NOT BETWEEN 0 AND h.position THEN
        RAISE EXCEPTION 'snapshot required';
    END IF;
    IF cursor_position = h.position THEN RETURN; END IF;
    SELECT * INTO b FROM deploy_history.batch WHERE position = cursor_position + 1;
    IF NOT FOUND OR b.events NOT BETWEEN 1 AND 100000 OR b.bytes NOT BETWEEN 1 AND 67108864 THEN
        RAISE EXCEPTION 'snapshot required';
    END IF;
    IF NOT (SELECT count(*) = b.events AND sum(octet_length(image::text)) = b.bytes
                   AND max(octet_length(image::text)) <= 8388608
            FROM deploy_history.event WHERE position = b.position) THEN
        RAISE EXCEPTION 'incomplete batch';
    END IF;
    RETURN QUERY SELECT source || E'\t' || (CASE WHEN removed THEN '1' ELSE '0' END) || E'\t' || image::text
        FROM deploy_history.event WHERE position = b.position ORDER BY ordinal;
END $$;

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA deploy_history FROM PUBLIC;

-- A table captured for the first time holds rows no batch ever carried:
-- the epoch rotates once, so the reader takes a snapshot that has them.
DO $$
DECLARE
    name text;
    added boolean := false;
BEGIN
    FOREACH name IN ARRAY ARRAY['apps', 'app_env_vars', 'app_tasks', 'deployments', 'builds',
                                'github_deliveries', 'settings']
    LOOP
        added := added OR NOT EXISTS (SELECT 1 FROM pg_trigger
            WHERE tgrelid = format('public.%I', name)::regclass AND tgname = 'deploy_history_record');
        EXECUTE format('CREATE OR REPLACE TRIGGER deploy_history_truncate AFTER TRUNCATE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION deploy_history.truncated()', name);
        EXECUTE format('CREATE OR REPLACE TRIGGER deploy_history_lock BEFORE INSERT OR UPDATE OR DELETE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION deploy_history.lock()', name);
        EXECUTE format('CREATE OR REPLACE TRIGGER deploy_history_record AFTER INSERT OR UPDATE OR DELETE
            ON public.%I FOR EACH ROW EXECUTE FUNCTION deploy_history.record()', name);
    END LOOP;
    IF added THEN
        PERFORM deploy_history.rotate();
    END IF;
END $$;

SELECT deploy_history.bootstrap();
