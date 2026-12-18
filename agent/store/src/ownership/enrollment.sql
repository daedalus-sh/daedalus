CREATE TABLE enrollment_tokens(
    node_id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL, last_used_at INTEGER
) STRICT;
-- Keep tunnel records after a machine disappears until cleanup succeeds.
CREATE TABLE enrollment_tunnels(
    node_id TEXT PRIMARY KEY, client_id INTEGER NOT NULL UNIQUE,
    address TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE enrollment_tickets(
    ticket_hash TEXT PRIMARY KEY, client_id INTEGER NOT NULL UNIQUE,
    address TEXT NOT NULL, created_by TEXT NOT NULL, expires_at INTEGER NOT NULL,
    spent_at INTEGER, created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE enrollment_codes(
    code_hash TEXT PRIMARY KEY, node_id TEXT NOT NULL, client_id INTEGER NOT NULL,
    challenge TEXT NOT NULL, controller_pin TEXT NOT NULL,
    controller_address TEXT NOT NULL, expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
INSERT INTO migrations(area,version) VALUES('enrollment',1);
