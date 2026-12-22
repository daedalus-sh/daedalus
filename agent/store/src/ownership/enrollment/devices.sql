-- What an owner chose for a phone when they approved it, written with its
-- invitation and in force only while that invitation's grant is active.
-- `seen` is when the phone last used its credential: shown, never trusted.
CREATE TABLE IF NOT EXISTS enrollment_devices(
    locator BLOB PRIMARY KEY REFERENCES invitations(locator),
    level TEXT NOT NULL CHECK(level IN ('look','act')),
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
    seen INTEGER
) STRICT;
