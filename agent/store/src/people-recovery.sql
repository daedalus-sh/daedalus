CREATE TABLE recovery_keys(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    person INTEGER NOT NULL REFERENCES people(id),
    created_at INTEGER NOT NULL,
    ended_at INTEGER,
    ended_reason TEXT CHECK(ended_reason IN ('used','rotated','revoked','role','replaced')),
    CHECK((ended_at IS NULL) = (ended_reason IS NULL))
) STRICT;
CREATE UNIQUE INDEX recovery_keys_live ON recovery_keys(person) WHERE ended_at IS NULL;
CREATE TABLE console_codes(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at)
) STRICT;
INSERT INTO migrations(area,version) VALUES('recovery',1);
