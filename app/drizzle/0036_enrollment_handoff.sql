-- No transaction stays open across a VPN request. A crashed writer leaves
-- its admission behind. Inspect the actual effects before clearing it.
CREATE SCHEMA enrollment_handoff;
--> statement-breakpoint
CREATE TABLE enrollment_handoff.gate (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    phase text NOT NULL CHECK (phase IN ('legacy','paused','rust','returning')),
    generation integer NOT NULL CHECK (generation > 0),
    attempt uuid,
    epoch text
);
--> statement-breakpoint
INSERT INTO enrollment_handoff.gate(phase,generation) VALUES ('legacy',1);
--> statement-breakpoint
CREATE TABLE enrollment_handoff.operations (
    id uuid PRIMARY KEY,
    operation text NOT NULL,
    started timestamptz NOT NULL DEFAULT clock_timestamp()
);
--> statement-breakpoint
-- Serialize transactions which still reach the tables directly against
-- pause as well. A machine deleted by the Rust mirror may only lose its
-- token via the existing foreign key cascade. It cannot gain a token.
CREATE FUNCTION enrollment_handoff.guard() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE state text;
BEGIN
    SELECT phase INTO STRICT state FROM enrollment_handoff.gate WHERE singleton FOR SHARE;
    IF state = 'legacy' OR (state='rust' AND TG_TABLE_NAME='node_tokens'
            AND TG_OP='DELETE' AND pg_trigger_depth()>1) THEN
        RETURN NULL;
    END IF;
    RAISE EXCEPTION 'enrollment writer paused';
END
$$;
--> statement-breakpoint
DO $$
DECLARE tab text;
BEGIN
    FOREACH tab IN ARRAY ARRAY['node_tokens','node_tunnels','node_pair_tickets','enroll_codes'] LOOP
        EXECUTE format('CREATE TRIGGER enrollment_guard BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION enrollment_handoff.guard()',tab);
    END LOOP;
END
$$;
--> statement-breakpoint
-- Never infer a transfer from the age of an admission. New writers take
-- FOR SHARE before admitting. This next statement sees all their commits.
CREATE FUNCTION enrollment_handoff.pause(expected text) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed'
        OR expected IS NULL OR length(expected) NOT BETWEEN 1 AND 256 THEN
        RAISE EXCEPTION 'invalid enrollment pause';
    END IF;
    PERFORM 1 FROM enrollment_handoff.gate WHERE singleton FOR UPDATE;
    IF EXISTS (SELECT FROM enrollment_handoff.operations) THEN
        RAISE EXCEPTION 'drain enrollment operations';
    END IF;
    UPDATE enrollment_handoff.gate SET phase='paused',epoch=expected,attempt=gen_random_uuid()
        WHERE singleton AND generation=1 AND (phase='legacy' OR (phase='paused' AND epoch=expected));
    IF NOT FOUND THEN RAISE EXCEPTION 'stale enrollment pause'; END IF;
END
$$;
--> statement-breakpoint
CREATE FUNCTION enrollment_handoff.snapshot(expected text, stage text) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE result jsonb;
BEGIN
    PERFORM 1 FROM enrollment_handoff.gate
       WHERE singleton AND epoch=expected AND phase=stage AND phase IN ('paused','rust','returning') FOR SHARE;
    IF NOT FOUND OR EXISTS (SELECT FROM enrollment_handoff.operations) THEN
        RAISE EXCEPTION 'not a paused enrollment snapshot';
    END IF;
WITH images AS (
  SELECT 'node_tokens' AS name, to_jsonb(t) AS row FROM public.node_tokens t
  UNION ALL SELECT 'node_tunnels', to_jsonb(t) FROM public.node_tunnels t
  UNION ALL SELECT 'node_pair_tickets', to_jsonb(t) FROM public.node_pair_tickets t
  UNION ALL SELECT 'enroll_codes', to_jsonb(t) FROM public.enroll_codes t
), normalized AS (
  SELECT name, (SELECT jsonb_object_agg(key, CASE
    WHEN key IN ('created_at','last_used_at','expires_at','spent_at')
    THEN to_jsonb((extract(epoch FROM (value #>> '{}')::timestamptz)*1000000)::bigint)
    ELSE value END) FROM jsonb_each(row)) AS image FROM images
)
SELECT jsonb_build_object(
  'node_tokens', coalesce(jsonb_agg(image) FILTER (WHERE name='node_tokens'),'[]'),
  'node_tunnels', coalesce(jsonb_agg(image) FILTER (WHERE name='node_tunnels'),'[]'),
  'node_pair_tickets', coalesce(jsonb_agg(image) FILTER (WHERE name='node_pair_tickets'),'[]'),
  'enroll_codes', coalesce(jsonb_agg(image) FILTER (WHERE name='enroll_codes'),'[]'))
INTO result FROM normalized;
    RETURN result;
END
$$;
--> statement-breakpoint
-- Transition only after the controller compared independent snapshots.
CREATE FUNCTION enrollment_handoff.activate(expected text, target text) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF target='legacy' THEN
        UPDATE enrollment_handoff.gate SET phase='legacy',generation=3,attempt=NULL
          WHERE singleton AND epoch=expected AND phase='returning' AND generation=2;
    ELSIF target LIKE 'abort:%' THEN
        UPDATE enrollment_handoff.gate SET phase='legacy',attempt=NULL,epoch=NULL
          WHERE singleton AND epoch=expected AND phase='paused' AND generation=1
            AND target='abort:'||attempt::text;
    ELSE
        UPDATE enrollment_handoff.gate SET phase='rust',generation=2
          WHERE singleton AND epoch=expected AND phase='paused' AND generation=1
            AND target='rust:'||attempt::text;
    END IF;
    IF NOT FOUND THEN RAISE EXCEPTION 'stale enrollment transfer'; END IF;
END
$$;
--> statement-breakpoint
-- The caller holds this transaction through a second snapshot comparison
-- and commits only a match. No insertion, profile update, unspend, token
-- recreation or reassignment is representable. The temporary legacy phase
-- is private to the transaction holding the exclusive row lock.
CREATE FUNCTION enrollment_handoff.reconcile(expected text, plan jsonb) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE item jsonb;
BEGIN
    IF plan IS NULL OR jsonb_typeof(plan)!='object' OR NOT
      (plan ?& ARRAY['remove_tokens','remove_tunnels','remove_codes','spent']) THEN
        RAISE EXCEPTION 'invalid enrollment reconciliation';
    END IF;
    UPDATE enrollment_handoff.gate SET phase='legacy'
       WHERE singleton AND epoch=expected AND generation=2 AND phase='rust';
    IF NOT FOUND THEN RAISE EXCEPTION 'stale enrollment reconciliation'; END IF;
    DELETE FROM public.node_tokens WHERE node_id IN (SELECT jsonb_array_elements_text(plan->'remove_tokens'));
    DELETE FROM public.node_tunnels WHERE node_id IN (SELECT jsonb_array_elements_text(plan->'remove_tunnels'));
    WITH numbered AS (
      SELECT code_hash,row_number() OVER (ORDER BY code_hash COLLATE "C") AS position FROM public.enroll_codes
    )
    DELETE FROM public.enroll_codes WHERE code_hash IN
      (SELECT code_hash FROM numbered WHERE position IN
      (SELECT jsonb_array_elements_text(plan->'remove_codes')::bigint));
    FOR item IN SELECT jsonb_array_elements(plan->'spent') LOOP
        UPDATE public.node_pair_tickets
            SET spent_at=timestamptz 'epoch' + ((item->>1)::bigint::text || ' microseconds')::interval
            WHERE client_id=(item->>0)::integer AND spent_at IS NULL;
        IF NOT FOUND THEN RAISE EXCEPTION 'spent ticket conflict'; END IF;
    END LOOP;
    UPDATE enrollment_handoff.gate SET phase='returning' WHERE singleton;
END
$$;
--> statement-breakpoint
CREATE FUNCTION enrollment_handoff.state(expected text) RETURNS text LANGUAGE sql
    SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE WHEN generation=3 THEN 'returned' WHEN phase IN ('paused','rust') THEN phase||':'||attempt::text ELSE phase END
      FROM enrollment_handoff.gate WHERE singleton AND (epoch=expected OR (generation=1 AND epoch IS NULL))
$$;
--> statement-breakpoint
-- Only the one-shot transfer role needs these operations. It receives
-- neither table access nor authority over any other application data.
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA enrollment_handoff FROM PUBLIC;
