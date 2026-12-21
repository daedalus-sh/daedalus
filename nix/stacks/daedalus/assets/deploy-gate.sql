-- The deploy ownership gate (6.8.4), alone since 6.8.6. Install as postgres
-- with the psql variables `writer` (the Rust writer's generation) set.
--
-- Node's deploy tables, their change capture (6.8.2) and the reverse
-- transfer's roles are gone: what stays is the owner row the Rust Apply
-- fences on (deploy_history.apply_gate, called by the controller as the
-- machines role since wave 6.10.1; Node's `/api/controller/apply-inputs`
-- before) and the activity table its claims live in.
-- These tables are logged; reinstalling never resets the fence.
BEGIN;
SET LOCAL client_min_messages = warning;

-- What 6.8.2–6.8.5 installed and nothing reads now: the capture's queue,
-- head and functions, the guards on Node's tables (dropped with the
-- functions they call), the transfer view, and the old guard on the owner
-- row. The schema is made again below with the gate's one function.
DROP SCHEMA IF EXISTS deploy_history CASCADE;
CREATE SCHEMA deploy_history;

-- The passive copy's reader, the reverse transfer's role and the login the
-- handoff tool staged: each loses every privilege, then goes.
DO $$
DECLARE r text;
BEGIN
    FOREACH r IN ARRAY ARRAY['daedalus_deploy_history','daedalus_deploy_operator','daedalus_deploy_transfer'] LOOP
        IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
            EXECUTE format('REVOKE ALL ON DATABASE %I FROM %I', current_database(), r);
            EXECUTE format('DROP OWNED BY %I', r);
            EXECUTE format('DROP ROLE %I', r);
        END IF;
    END LOOP;
END $$;

-- The capture's guards on Node's six frozen tables went with its schema:
-- Node's role loses every write on them instead, until a migration drops
-- them. A table already dropped is skipped.
DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['apps','app_env_vars','app_tasks','deployments','builds','github_deliveries'] LOOP
        IF to_regclass('public.' || t) IS NOT NULL THEN
            EXECUTE format('REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON public.%I FROM daedalus', t);
        END IF;
    END LOOP;
END $$;

-- A site that never ran the transfer starts with the configured writer.
CREATE TABLE IF NOT EXISTS public.deploy_owner (
    singleton boolean PRIMARY KEY CHECK (singleton),
    executor text NOT NULL CHECK (executor IN ('legacy','rust')),
    generation bigint NOT NULL CHECK (generation > 0),
    paused boolean NOT NULL,
    checkpoint text CHECK (checkpoint ~ '^[0-9a-f]{64}$'),
    CHECK (generation = 1 OR checkpoint IS NOT NULL)
);
CREATE TABLE IF NOT EXISTS public.deploy_activity (
    id uuid PRIMARY KEY,
    generation bigint NOT NULL,
    kind text NOT NULL CHECK (kind ~ '^[a-z][a-z0-9.-]{0,63}$'),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
-- The reviewed settlements of 6.8.4 stay as the record they are.
CREATE TABLE IF NOT EXISTS public.deploy_reconciled (
    id uuid PRIMARY KEY, generation bigint NOT NULL, kind text NOT NULL,
    evidence text NOT NULL CHECK (evidence ~ '^[0-9a-f]{64}$'),
    settled_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
INSERT INTO public.deploy_owner
    SELECT true, 'rust', :'writer'::bigint, false, NULL
    WHERE NOT EXISTS (SELECT 1 FROM public.deploy_owner);

-- Do not redispatch an uncertain effect.
CREATE UNIQUE INDEX IF NOT EXISTS deploy_active_effect ON public.deploy_activity(kind)
    WHERE kind LIKE 'effect.%' OR kind IN ('scheduler','sweep');

-- The detached root job, not the HTTP reply, owns this record. Use an
-- exclusive lock for admission to drain prior edits; a claim stays until
-- the helper has actually returned.
CREATE OR REPLACE FUNCTION deploy_history.apply_gate(w text,g bigint,action text,token uuid) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'apply admission requires read committed';
    END IF;
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND executor=w
        AND generation=g AND NOT paused FOR UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'apply fenced'; END IF;
    IF action='claim' THEN
        INSERT INTO public.deploy_activity(id,generation,kind) VALUES(token,g,'effect.registry');
    ELSIF action='check' THEN
        PERFORM 1 FROM public.deploy_activity WHERE id=token AND generation=g AND kind='effect.registry';
        IF NOT FOUND THEN RAISE EXCEPTION 'apply claim changed'; END IF;
    ELSIF action='finish' THEN
        DELETE FROM public.deploy_activity WHERE id=token AND generation=g AND kind='effect.registry';
        IF NOT FOUND THEN RAISE EXCEPTION 'apply claim changed'; END IF;
    ELSIF action='release' THEN
        -- Settling a recorded Apply releases before the store settles it, so
        -- a retry may find nothing: a release whose settle was lost.
        DELETE FROM public.deploy_activity WHERE id=token AND generation=g AND kind='effect.registry';
    ELSE
        RAISE EXCEPTION 'invalid apply operation';
    END IF;
END $$;

-- Only postgres changes the owner row; the controller reaches it through the
-- gate, as the role its psql child logs in with (machines-writer.sh, which
-- grants the same two when it makes the role after this ran). Node's role
-- (`daedalus`) is granted nothing here since 6.10.1.
REVOKE ALL ON public.deploy_owner,public.deploy_activity,public.deploy_reconciled FROM PUBLIC,daedalus;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA deploy_history FROM PUBLIC;
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'daedalus_machines') THEN
        GRANT USAGE ON SCHEMA deploy_history TO daedalus_machines;
        GRANT EXECUTE ON FUNCTION deploy_history.apply_gate(text,bigint,text,uuid) TO daedalus_machines;
    END IF;
END $$;
COMMIT;
