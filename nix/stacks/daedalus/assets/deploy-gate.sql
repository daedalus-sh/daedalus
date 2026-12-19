-- Install as postgres after deploy-capture.sql. These tables are logged.
-- Reinstalling the capture, including after a crash, never resets the fence.
BEGIN;
DO $$ BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname='daedalus_deploy_transfer') THEN
        CREATE ROLE daedalus_deploy_transfer NOLOGIN NOINHERIT;
    END IF;
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname='daedalus_deploy_transfer'
        AND (rolcanlogin OR rolsuper OR rolcreaterole OR rolcreatedb OR rolbypassrls)) THEN
        RAISE EXCEPTION 'unexpected deploy transfer role';
    END IF;
    IF to_regclass('public.deploy_owner') IS NULL THEN
        CREATE TABLE public.deploy_owner (
            singleton boolean PRIMARY KEY CHECK (singleton),
            executor text NOT NULL CHECK (executor IN ('legacy','rust')),
            generation bigint NOT NULL CHECK (generation > 0),
            paused boolean NOT NULL,
            checkpoint text CHECK (checkpoint ~ '^[0-9a-f]{64}$'),
            CHECK (generation = 1 OR checkpoint IS NOT NULL)
        );
        INSERT INTO public.deploy_owner VALUES (true,'legacy',1,false,NULL);
        CREATE TABLE public.deploy_activity (
            id uuid PRIMARY KEY,
            generation bigint NOT NULL,
            kind text NOT NULL CHECK (kind ~ '^[a-z][a-z0-9.-]{0,63}$'),
            started_at timestamptz NOT NULL DEFAULT clock_timestamp()
        );
        CREATE TABLE public.deploy_reconciled (
            id uuid PRIMARY KEY, generation bigint NOT NULL, kind text NOT NULL,
            evidence text NOT NULL CHECK (evidence ~ '^[0-9a-f]{64}$'),
            settled_at timestamptz NOT NULL DEFAULT clock_timestamp()
        );
    END IF;
    PERFORM 1 FROM public.deploy_owner WHERE singleton;
    IF NOT FOUND THEN RAISE EXCEPTION 'missing deploy owner'; END IF;
END $$;

-- Do not redispatch an uncertain effect. Parallel requests for different
-- targets keep independent records. A timed-out tick must also drain first.
CREATE UNIQUE INDEX IF NOT EXISTS deploy_active_effect ON public.deploy_activity(kind)
    WHERE kind LIKE 'effect.%' OR kind IN ('scheduler','sweep');

-- Claim and commit BEFORE a side effect. A missing acknowledgement or a
-- crashed caller leaves a durable entry, never a time-based lease.
CREATE OR REPLACE FUNCTION deploy_history.enter_node(g bigint, k text, token uuid) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND executor='legacy'
        AND generation=g AND NOT paused FOR SHARE;
    IF NOT FOUND THEN RAISE EXCEPTION 'deploy writer fenced' USING ERRCODE='55000'; END IF;
    INSERT INTO public.deploy_activity(id,generation,kind) VALUES(token,g,k);
END $$;

CREATE OR REPLACE FUNCTION deploy_history.exit_node(g bigint, k text, token uuid) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND executor='legacy'
        AND generation=g AND NOT paused FOR SHARE;
    IF NOT FOUND THEN RAISE EXCEPTION 'deploy writer fenced'; END IF;
    DELETE FROM public.deploy_activity WHERE id=token AND generation=g AND kind=k;
    IF NOT FOUND THEN RAISE EXCEPTION 'deploy activity changed'; END IF;
END $$;

-- The detached root job, not the HTTP reply, owns this record. Use an
-- exclusive lock for admission to drain prior edits, then freeze the three
-- registry tables until the helper has actually returned.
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
        -- a retry may find nothing: an operation recorded before this gate,
        -- a release whose settle was lost, or a reviewed reconcile_node.
        DELETE FROM public.deploy_activity WHERE id=token AND generation=g AND kind='effect.registry';
    ELSE
        RAISE EXCEPTION 'invalid apply operation';
    END IF;
END $$;

-- The transfer operator resolves an interrupted caller only after stopping
-- it and checking its actual effect. Keep the reviewed evidence hash.
CREATE OR REPLACE FUNCTION deploy_history.reconcile_node(g bigint,k text,token uuid,proof text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND (executor='legacy' OR k='effect.registry') AND generation=g FOR UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'stale deploy review'; END IF;
    IF EXISTS(SELECT 1 FROM public.deploy_reconciled WHERE id=token AND kind=k AND generation=g AND evidence=proof) THEN RETURN; END IF;
    DELETE FROM public.deploy_activity WHERE id=token AND kind=k AND generation=g;
    IF NOT FOUND THEN RAISE EXCEPTION 'unknown deploy activity'; END IF;
    INSERT INTO public.deploy_reconciled(id,generation,kind,evidence) VALUES(token,g,k,proof);
END $$;

-- Pause and resume use the same row lock as the transfer transaction.
-- Require a fresh external observation of all root jobs before transfer:
-- deployments contains completed results only.
CREATE OR REPLACE FUNCTION deploy_history.pause_writer(w text,g bigint) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    -- The next statement must see admissions which committed while we waited.
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'pause requires a fresh read committed transaction';
    END IF;
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND executor=w AND generation=g FOR UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'stale deploy pause'; END IF;
    IF EXISTS (SELECT 1 FROM public.deploy_activity) OR EXISTS (
        SELECT 1 FROM public.builds WHERE state NOT IN ('succeeded','failed','cancelled','superseded')
    ) THEN RAISE EXCEPTION 'deploy not drained' USING ERRCODE='55000'; END IF;
    UPDATE public.deploy_owner SET paused=true WHERE singleton AND NOT paused;
END $$;
CREATE OR REPLACE FUNCTION deploy_history.resume_writer(w text,g bigint,proof text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM 1 FROM public.deploy_owner WHERE singleton AND executor=w AND generation=g
        AND checkpoint=proof FOR UPDATE;
    IF NOT FOUND OR EXISTS (SELECT 1 FROM public.deploy_activity) OR EXISTS (
        SELECT 1 FROM public.builds WHERE state NOT IN ('succeeded','failed','cancelled','superseded')
    ) THEN RAISE EXCEPTION 'stale or undrained deploy resume'; END IF;
    UPDATE public.deploy_owner SET paused=false WHERE singleton AND paused;
END $$;

-- The role may record a transfer but may not bypass pause or resume.
CREATE OR REPLACE FUNCTION deploy_history.change_owner() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.generation <> OLD.generation OR NEW.executor <> OLD.executor OR NEW.checkpoint IS DISTINCT FROM OLD.checkpoint THEN
        IF NOT OLD.paused OR NOT NEW.paused OR NEW.generation <> OLD.generation+1 OR NEW.checkpoint IS NULL
            OR EXISTS(SELECT 1 FROM public.deploy_activity) THEN
            RAISE EXCEPTION 'invalid deploy transfer';
        END IF;
    ELSIF NEW.paused <> OLD.paused AND current_user <> 'postgres' THEN
        RAISE EXCEPTION 'use deploy pause or resume';
    END IF;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER deploy_change_owner BEFORE UPDATE ON public.deploy_owner
    FOR EACH ROW EXECUTE FUNCTION deploy_history.change_owner();

-- Guard every captured row, including cascades, setting-key changes and
-- writes through an older app. Unrelated settings are never gated.
CREATE OR REPLACE FUNCTION deploy_history.guard_row() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE
    owner public.deploy_owner;
BEGIN
    IF TG_OP='TRUNCATE' THEN RAISE EXCEPTION 'deploy truncate fenced'; END IF;
    IF TG_TABLE_NAME='settings' THEN
        IF (TG_OP='INSERT' OR NOT OLD.key=ANY(deploy_history.settings_keys())) AND
           (TG_OP='DELETE' OR NOT NEW.key=ANY(deploy_history.settings_keys())) THEN
            IF TG_OP='DELETE' THEN RETURN OLD; END IF;
            RETURN NEW;
        END IF;
    END IF;
    SELECT * INTO STRICT owner FROM public.deploy_owner WHERE singleton FOR SHARE;
    IF TG_TABLE_NAME IN ('apps','app_env_vars','app_tasks') AND
       (current_setting('transaction_isolation') <> 'read committed' OR
        EXISTS(SELECT 1 FROM public.deploy_activity WHERE kind='effect.registry')) THEN
        RAISE EXCEPTION 'registry publication in progress';
    END IF;
    IF current_setting('role')='daedalus_deploy_transfer' THEN
        IF NOT owner.paused OR owner.executor <> 'rust' THEN RAISE EXCEPTION 'reverse writer fenced'; END IF;
    ELSIF session_user <> 'daedalus' OR owner.paused OR owner.executor <> 'legacy'
        OR current_setting('daedalus.deploy_generation',true) IS DISTINCT FROM owner.generation::text THEN
        RAISE EXCEPTION 'legacy deploy writer fenced' USING ERRCODE='55000';
    END IF;
    IF TG_OP='DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
DO $$ DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['apps','app_env_vars','app_tasks','deployments','builds','github_deliveries','settings'] LOOP
        EXECUTE format('CREATE OR REPLACE TRIGGER deploy_guard BEFORE INSERT OR UPDATE OR DELETE
            ON public.%I FOR EACH ROW EXECUTE FUNCTION deploy_history.guard_row()',t);
        EXECUTE format('CREATE OR REPLACE TRIGGER deploy_no_truncate BEFORE TRUNCATE
            ON public.%I FOR EACH STATEMENT EXECUTE FUNCTION deploy_history.guard_row()',t);
    END LOOP;
END $$;
CREATE OR REPLACE VIEW deploy_history.transfer_settings WITH (security_barrier=true) AS
    SELECT key,value,updated_at FROM public.settings WHERE key=ANY(deploy_history.settings_keys())
    WITH LOCAL CHECK OPTION;
REVOKE ALL ON public.deploy_owner,public.deploy_activity,public.deploy_reconciled FROM PUBLIC,daedalus;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA deploy_history FROM PUBLIC;
DO $$ BEGIN EXECUTE format('GRANT TEMPORARY ON DATABASE %I TO daedalus_deploy_transfer',current_database()); END $$;
GRANT USAGE ON SCHEMA deploy_history TO daedalus,daedalus_deploy_transfer;
GRANT EXECUTE ON FUNCTION deploy_history.apply_gate(text,bigint,text,uuid) TO daedalus;
GRANT EXECUTE ON FUNCTION deploy_history.enter_node(bigint,text,uuid),deploy_history.exit_node(bigint,text,uuid) TO daedalus;
GRANT EXECUTE ON FUNCTION deploy_history.pause_writer(text,bigint),deploy_history.resume_writer(text,bigint,text),
    deploy_history.reconcile_node(bigint,text,uuid,text),deploy_history.current(),deploy_history.settings_keys(),
    deploy_history.settings_images() TO daedalus_deploy_transfer;
GRANT SELECT ON public.deploy_activity,public.deploy_reconciled TO daedalus_deploy_transfer;
GRANT SELECT,UPDATE ON public.deploy_owner TO daedalus_deploy_transfer;
GRANT SELECT,INSERT,UPDATE,DELETE ON public.apps,public.app_env_vars,public.app_tasks,public.builds,
    public.deployments,public.github_deliveries,deploy_history.transfer_settings TO daedalus_deploy_transfer;
COMMIT;
