-- An enrollment is identified by the signed exchange, never by an address
-- or a truncated key. Old invitations without a recorded key cannot enroll.
CREATE TABLE invitation_keys(
    locator BLOB PRIMARY KEY REFERENCES invitations(locator),
    subject BLOB NOT NULL CHECK(length(subject)=32)
) STRICT;
CREATE INDEX invitations_by_key ON invitation_keys(subject);
CREATE TABLE enrollment_grants(
    exchange BLOB PRIMARY KEY REFERENCES invitations(exchange),
    subject BLOB NOT NULL CHECK(length(subject)=32),
    purpose TEXT NOT NULL CHECK(purpose IN ('machine','device')),
    site TEXT NOT NULL,
    controller BLOB NOT NULL CHECK(length(controller)=32),
    epoch TEXT NOT NULL,
    generation INTEGER NOT NULL,
    peer TEXT UNIQUE,
    state TEXT NOT NULL CHECK(state IN ('preparing','active','cleanup','ended')),
    started INTEGER NOT NULL,
    activated INTEGER,
    CHECK(state!='active' OR activated IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX one_grant_per_key ON enrollment_grants(subject) WHERE state!='ended';
CREATE TABLE enrollment_device_operations(
    exchange BLOB NOT NULL REFERENCES enrollment_grants(exchange),
    operation TEXT NOT NULL,
    PRIMARY KEY(exchange,operation)
) STRICT;

-- A revoked key needs a new invitation. Neither a second invitation
-- issued before enrollment nor a spent proof waiting in another task
-- may restore it. No new invitation is issued while a grant is open.
CREATE TRIGGER supersede_invitations AFTER INSERT ON enrollment_grants BEGIN
    UPDATE invitations SET invalidated=1 WHERE exchange IS NOT new.exchange AND
      locator IN (SELECT locator FROM invitation_keys WHERE subject=new.subject);
END;
CREATE TRIGGER end_changed_grants AFTER UPDATE OF role,disabled_at ON people
WHEN old.role IS NOT new.role OR old.disabled_at IS NOT new.disabled_at
BEGIN
    UPDATE invitations SET invalidated=1 WHERE person=new.id OR
      (issuer_session IN (SELECT digest FROM sessions WHERE person=new.id)
       AND NOT EXISTS (SELECT 1 FROM enrollment_grants g
                       WHERE g.exchange=invitations.exchange AND g.state='active'));
    UPDATE enrollment_grants SET state=CASE WHEN peer IS NULL THEN 'ended' ELSE 'cleanup' END
      WHERE state IN ('preparing','active') AND exchange IN
        (SELECT exchange FROM invitations WHERE invalidated=1);
END;

-- Until a reverse adapter can represent the new grants, never hand back
-- a stale four-table copy with an outstanding grant or an unknown VPN effect.
CREATE TRIGGER drain_enrollment BEFORE UPDATE OF paused ON owners
WHEN new.family='enrollment' AND new.paused=1 AND
    EXISTS(SELECT 1 FROM enrollment_grants WHERE state!='ended')
BEGIN
    SELECT RAISE(ABORT,'reconcile enrollment grants before transfer');
END;
INSERT INTO migrations(area,version) VALUES('enrollment_grants',1);
