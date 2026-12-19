-- The MCP tokens move to the controller's store (wave 6.9.4), as 0036 moved
-- enrollment: a gate Node reads before it authenticates or writes a token,
-- a guard that refuses every write to mcp_tokens once the gate leaves
-- `legacy`, and the transfer role's functions (controller/mcp_handoff.rs).
-- Node never authenticates a table token unless the gate is `legacy`.
CREATE SCHEMA mcp_token_handoff;
--> statement-breakpoint
CREATE TABLE mcp_token_handoff.gate (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    phase text NOT NULL CHECK (phase IN ('legacy','paused','rust','returning')),
    generation integer NOT NULL CHECK (generation > 0),
    attempt uuid,
    epoch text
);
--> statement-breakpoint
INSERT INTO mcp_token_handoff.gate(phase,generation) VALUES ('legacy',1);
--> statement-breakpoint
-- Every statement that writes the table takes the gate FOR SHARE first, so
-- pause (FOR UPDATE) sees every earlier commit and no later one slips in.
CREATE FUNCTION mcp_token_handoff.guard() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE state text;
BEGIN
    SELECT phase INTO STRICT state FROM mcp_token_handoff.gate WHERE singleton FOR SHARE;
    IF state = 'legacy' THEN
        RETURN NULL;
    END IF;
    RAISE EXCEPTION 'the MCP tokens are held by the controller';
END
$$;
--> statement-breakpoint
CREATE TRIGGER mcp_token_guard BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE
    ON public.mcp_tokens FOR EACH STATEMENT EXECUTE FUNCTION mcp_token_handoff.guard();
--> statement-breakpoint
-- Node's read: true only while Node may authenticate a table token.
CREATE FUNCTION mcp_token_handoff.node_holds() RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
    SELECT coalesce((SELECT phase='legacy' FROM mcp_token_handoff.gate WHERE singleton), false)
$$;
--> statement-breakpoint
CREATE FUNCTION mcp_token_handoff.pause(expected text) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed'
        OR expected IS NULL OR length(expected) NOT BETWEEN 1 AND 256 THEN
        RAISE EXCEPTION 'invalid MCP token pause';
    END IF;
    PERFORM 1 FROM mcp_token_handoff.gate WHERE singleton FOR UPDATE;
    UPDATE mcp_token_handoff.gate SET phase='paused',epoch=expected,attempt=gen_random_uuid()
        WHERE singleton AND phase='legacy' AND generation IN (1,3);
    IF FOUND THEN RETURN; END IF;
    PERFORM 1 FROM mcp_token_handoff.gate WHERE singleton AND phase='paused' AND epoch=expected;
    IF NOT FOUND THEN RAISE EXCEPTION 'stale MCP token pause'; END IF;
END
$$;
--> statement-breakpoint
-- Every row, times in microseconds since the epoch, as the store keeps them.
CREATE FUNCTION mcp_token_handoff.snapshot(expected text, stage text) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE result jsonb;
BEGIN
    PERFORM 1 FROM mcp_token_handoff.gate
       WHERE singleton AND epoch=expected AND phase=stage AND phase IN ('paused','rust','returning') FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'not a paused MCP token snapshot';
    END IF;
    SELECT coalesce(jsonb_agg(jsonb_build_object(
        'id', t.id::text,
        'label', t.label,
        'scope', t.scope,
        'token_hash', t.token_hash,
        'created_at', (extract(epoch FROM t.created_at)*1000000)::bigint,
        'last_used_at', (extract(epoch FROM t.last_used_at)*1000000)::bigint,
        'revoked_at', (extract(epoch FROM t.revoked_at)*1000000)::bigint) ORDER BY t.id), '[]'::jsonb)
      INTO result FROM public.mcp_tokens t;
    RETURN result;
END
$$;
--> statement-breakpoint
CREATE FUNCTION mcp_token_handoff.activate(expected text, target text) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF target='legacy' THEN
        UPDATE mcp_token_handoff.gate SET phase='legacy',generation=3,attempt=NULL,epoch=NULL
          WHERE singleton AND epoch=expected AND phase='returning' AND generation=2;
    ELSIF target LIKE 'abort:%' THEN
        UPDATE mcp_token_handoff.gate SET phase='legacy',attempt=NULL,epoch=NULL
          WHERE singleton AND epoch=expected AND phase='paused'
            AND target='abort:'||attempt::text;
    ELSE
        UPDATE mcp_token_handoff.gate SET phase='rust',generation=2
          WHERE singleton AND epoch=expected AND phase='paused'
            AND target='rust:'||attempt::text;
    END IF;
    IF NOT FOUND THEN RAISE EXCEPTION 'stale MCP token transfer'; END IF;
END
$$;
--> statement-breakpoint
-- The way back. The caller holds this transaction through a snapshot
-- comparison and commits only a match. A row the store minted is inserted;
-- a known row takes its stamp and revocation; nothing is deleted, rebound
-- or un-revoked. The plan is base64 JSON: a label is free text.
CREATE FUNCTION mcp_token_handoff.reconcile(expected text, plan text) RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
DECLARE item jsonb; rows jsonb; n integer;
BEGIN
    rows := convert_from(decode(plan, 'base64'), 'UTF8')::jsonb;
    IF jsonb_typeof(rows) <> 'array' THEN
        RAISE EXCEPTION 'invalid MCP token reconciliation';
    END IF;
    UPDATE mcp_token_handoff.gate SET phase='legacy'
       WHERE singleton AND epoch=expected AND generation=2 AND phase='rust';
    IF NOT FOUND THEN RAISE EXCEPTION 'stale MCP token reconciliation'; END IF;
    FOR item IN SELECT jsonb_array_elements(rows) LOOP
        INSERT INTO public.mcp_tokens(id,label,scope,token_hash,created_at,last_used_at,revoked_at)
        VALUES ((item->>'id')::uuid, item->>'label', item->>'scope', item->>'token_hash',
            timestamptz 'epoch' + ((item->>'created_at')::bigint::text || ' microseconds')::interval,
            timestamptz 'epoch' + ((item->>'last_used_at')::bigint::text || ' microseconds')::interval,
            timestamptz 'epoch' + ((item->>'revoked_at')::bigint::text || ' microseconds')::interval)
        ON CONFLICT (id) DO UPDATE SET last_used_at=excluded.last_used_at, revoked_at=excluded.revoked_at
          WHERE mcp_tokens.label=excluded.label AND mcp_tokens.scope=excluded.scope
            AND mcp_tokens.token_hash=excluded.token_hash AND mcp_tokens.created_at=excluded.created_at
            AND (mcp_tokens.revoked_at IS NULL OR excluded.revoked_at IS NOT NULL);
        GET DIAGNOSTICS n = ROW_COUNT;
        IF n <> 1 THEN RAISE EXCEPTION 'MCP token identity or revocation conflict'; END IF;
    END LOOP;
    IF (SELECT count(*) FROM public.mcp_tokens) <> jsonb_array_length(rows) THEN
        RAISE EXCEPTION 'MCP token rows the store does not hold';
    END IF;
    UPDATE mcp_token_handoff.gate SET phase='returning' WHERE singleton;
END
$$;
--> statement-breakpoint
CREATE FUNCTION mcp_token_handoff.state(expected text) RETURNS text LANGUAGE sql
    SECURITY DEFINER SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE WHEN phase IN ('paused','rust') THEN phase||':'||attempt::text ELSE phase END
      FROM mcp_token_handoff.gate WHERE singleton AND (epoch=expected OR epoch IS NULL)
$$;
--> statement-breakpoint
-- No other role: the app's own (the owner) runs the handoff, and every
-- function is SECURITY DEFINER over the gate alone.
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA mcp_token_handoff FROM PUBLIC;
