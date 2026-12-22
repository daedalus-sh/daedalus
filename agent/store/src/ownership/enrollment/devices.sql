-- What an owner chose for a phone when they approved it, written with its
-- invitation and in force only while that invitation's grant is active.
-- `seen` is when the phone last used its credential: shown, never trusted.
CREATE TABLE IF NOT EXISTS enrollment_devices(
    locator BLOB PRIMARY KEY REFERENCES invitations(locator),
    level TEXT NOT NULL CHECK(level IN ('look','act')),
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
    seen INTEGER
) STRICT;
-- What a phone last said of itself, in the controller's own words (JSON): it
-- is what its page shows while the phone is away. It decides nothing, and
-- goes with the grant however that ends.
CREATE TABLE IF NOT EXISTS enrollment_device_facts(
    exchange BLOB PRIMARY KEY REFERENCES enrollment_grants(exchange),
    facts TEXT NOT NULL CHECK(json_valid(facts) AND length(facts)<=16384)
) STRICT;
CREATE TRIGGER IF NOT EXISTS forget_device_facts AFTER UPDATE OF state ON enrollment_grants
WHEN new.state IN ('cleanup','ended')
BEGIN
    DELETE FROM enrollment_device_facts WHERE exchange=new.exchange;
END;
