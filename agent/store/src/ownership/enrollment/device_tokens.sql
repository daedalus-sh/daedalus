-- A device proof binds the digest, never a bearer. Older grants cannot
-- acquire credentials from unverified payloads or legacy token rows.
CREATE TABLE IF NOT EXISTS enrollment_device_tokens(
    exchange BLOB PRIMARY KEY REFERENCES enrollment_grants(exchange),
    digest BLOB UNIQUE NOT NULL CHECK(length(digest)=32)
) STRICT;
CREATE TRIGGER IF NOT EXISTS revoke_device_token AFTER UPDATE OF state ON enrollment_grants
WHEN new.state IN ('cleanup','ended')
BEGIN
    DELETE FROM enrollment_device_tokens WHERE exchange=new.exchange;
END;
