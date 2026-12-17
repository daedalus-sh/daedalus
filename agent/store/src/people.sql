CREATE TABLE people(
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL CHECK(role IN ('owner','member','guest')),
    password TEXT NOT NULL CHECK(password LIKE '$argon2id$%'),
    created_at INTEGER NOT NULL,
    disabled_at INTEGER
) STRICT;
CREATE TABLE sessions(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    person INTEGER NOT NULL REFERENCES people(id),
    created_at INTEGER NOT NULL,
    last_seen INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at),
    revoked_at INTEGER,
    revoked_reason TEXT
) STRICT;
CREATE INDEX sessions_person ON sessions(person) WHERE revoked_at IS NULL;
CREATE TABLE setup_codes(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    purpose TEXT NOT NULL CHECK(purpose='first-owner'),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at)
) STRICT;
CREATE TABLE access_events(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    actor TEXT,
    kind TEXT NOT NULL,
    subject TEXT
) STRICT;
INSERT INTO migrations(area,version) VALUES('people',1);
