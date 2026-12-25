CREATE TABLE passkeys(
    id BLOB PRIMARY KEY CHECK(length(id) BETWEEN 1 AND 1023),
    person INTEGER NOT NULL REFERENCES people(id),
    key BLOB NOT NULL,
    count INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    used_at INTEGER
) STRICT;
CREATE INDEX passkeys_person ON passkeys(person);
INSERT INTO migrations(area,version) VALUES('passkeys',1);
