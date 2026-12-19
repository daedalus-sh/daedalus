#!/usr/bin/env bash
# Run with the path to the controller-feature library test executable.
# Everything here is synthetic. Accept no database or connection settings.
# The MCP token handoff (wave 6.9.4) against 0037 on a private cluster.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
bin=$(dirname "$(command -v initdb)")
export DAEDALUS_FIXTURE_DIR="$tmp" DAEDALUS_FIXTURE_PSQL="$bin/psql"
env -i "$bin/initdb" --no-locale --encoding=UTF8 --auth-local=trust --auth-host=reject -D "$tmp/db" >/dev/null
env -i "$bin/pg_ctl" -D "$tmp/db" -l "$tmp/log" -o "-c listen_addresses='' -c unix_socket_directories=$tmp" -w start >/dev/null
trap 'env -i "$bin/pg_ctl" -D "$tmp/db" -m fast -w stop >/dev/null && rm -rf "$tmp"' EXIT
pg() { env -i "$bin/psql" -X -h "$tmp" -d postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
sed 's/--> statement-breakpoint//' app/drizzle/0013_petite_adam_destine.sql | pg
pg -c "ALTER TABLE mcp_tokens ADD CONSTRAINT mcp_tokens_scope_check CHECK (scope IN ('read','write'))"
sed 's/--> statement-breakpoint//' app/drizzle/0037_mcp_token_handoff.sql | pg
pg <<'SQL'
INSERT INTO mcp_tokens(id,label,scope,token_hash,created_at,last_used_at)
  VALUES ('00000000-0000-4000-8000-000000000001',' live ','write',encode(sha256('dmcp_fixture_live'),'hex'),
          timestamptz 'epoch' + interval '1797636672258123 microseconds', to_timestamp(5));
INSERT INTO mcp_tokens(id,label,scope,token_hash,created_at,revoked_at)
  VALUES ('00000000-0000-4000-8000-000000000002','gone','read',encode(sha256('dmcp_fixture_gone'),'hex'),
          to_timestamp(2), to_timestamp(3));
DO $$ BEGIN ASSERT mcp_token_handoff.node_holds(); END $$;
SQL
"$@" --ignored --exact controller::mcp_handoff::tests::disposable_postgres_handoff
pg <<'SQL'
DO $$ BEGIN
    ASSERT (SELECT phase='legacy' AND generation=3 FROM mcp_token_handoff.gate);
    ASSERT mcp_token_handoff.node_holds();
    ASSERT (SELECT count(*)=3 FROM mcp_tokens);
    -- The live row was revoked by the store, the minted one carried with its stamp.
    ASSERT (SELECT revoked_at IS NOT NULL FROM mcp_tokens WHERE id='00000000-0000-4000-8000-000000000001');
    ASSERT (SELECT label=' live ' AND extract(epoch FROM created_at)*1000000=1797636672258123
              FROM mcp_tokens WHERE id='00000000-0000-4000-8000-000000000001');
    ASSERT (SELECT extract(epoch FROM last_used_at)*1000000=1797636672999999 AND revoked_at IS NULL
              FROM mcp_tokens WHERE id='00000000-0000-4000-8000-000000000007');
END $$;
-- Node writes again once the gate is legacy.
UPDATE mcp_tokens SET last_used_at=now() WHERE id='00000000-0000-4000-8000-000000000007';
SQL
# While the controller holds them, Node can neither write nor find a token.
pg <<'SQL'
UPDATE mcp_token_handoff.gate SET phase='rust';
DO $$ BEGIN
  ASSERT NOT mcp_token_handoff.node_holds();
  BEGIN
    UPDATE mcp_tokens SET last_used_at=now();
    RAISE EXCEPTION 'a write slipped past the guard';
  EXCEPTION WHEN raise_exception THEN
    IF SQLERRM <> 'the MCP tokens are held by the controller' THEN RAISE; END IF;
  END;
END $$;
SQL
echo "MCP token handoff round trip: ok"
