INSERT INTO enrollment_legacy_links(id,public_key)
  SELECT id,lower(json_extract(image,'$.public_key')) FROM machines
  WHERE json_extract(image,'$.state')='approved';

CREATE TRIGGER refuse_duplicate_link BEFORE INSERT ON invitation_keys
WHEN EXISTS(SELECT 1 FROM enrollment_legacy_links
            WHERE public_key=lower(hex(new.subject)) AND withdrawn=0)
  OR EXISTS(SELECT 1 FROM machines
            WHERE lower(json_extract(image,'$.public_key'))=lower(hex(new.subject))
              AND json_extract(image,'$.state')='revoked')
BEGIN
    SELECT RAISE(ABORT,'remove the existing machine before enrollment');
END;

-- Apply every kind of withdrawal in the same witnessed transaction as
-- the registry change. Keep tunnels until the provider confirms removal.
CREATE VIEW withdraw_link(id,public_key) AS SELECT NULL,NULL WHERE 0;
CREATE TRIGGER end_link INSTEAD OF INSERT ON withdraw_link
BEGIN
    UPDATE enrollment_legacy_links SET withdrawn=1 WHERE id=new.id;
    DELETE FROM enrollment_tokens WHERE node_id=new.id;
    DELETE FROM enrollment_codes WHERE node_id=new.id;
    UPDATE enrollment_grants SET state=CASE WHEN peer IS NULL THEN 'ended' ELSE 'cleanup' END
        WHERE state IN ('active','preparing') AND purpose='machine'
        AND hex(subject)=upper(new.public_key);
    UPDATE invitations SET invalidated=1 WHERE locator IN
        (SELECT locator FROM invitation_keys WHERE hex(subject)=upper(new.public_key))
        AND NOT EXISTS (SELECT 1 FROM enrollment_grants g
                        WHERE g.exchange=invitations.exchange AND g.purpose='device');
END;
CREATE TRIGGER withdraw_deleted_link AFTER DELETE ON machines
BEGIN
    INSERT INTO withdraw_link VALUES(old.id,json_extract(old.image,'$.public_key'));
END;
CREATE TRIGGER withdraw_changed_link AFTER UPDATE OF image ON machines
WHEN (json_extract(old.image,'$.state')='approved' AND json_extract(new.image,'$.state') IS NOT 'approved')
    OR lower(json_extract(old.image,'$.public_key')) IS NOT lower(json_extract(new.image,'$.public_key'))
BEGIN
    INSERT INTO withdraw_link VALUES(old.id,json_extract(old.image,'$.public_key'));
END;
CREATE TRIGGER withdraw_new_link AFTER INSERT ON machines
WHEN json_extract(new.image,'$.state')='revoked'
BEGIN
    INSERT INTO withdraw_link VALUES(new.id,json_extract(new.image,'$.public_key'));
END;
CREATE TRIGGER withdraw_revoked_link AFTER UPDATE OF image ON machines
WHEN json_extract(new.image,'$.state')='revoked' AND json_extract(old.image,'$.state') IS NOT 'approved'
BEGIN
    INSERT INTO withdraw_link VALUES(new.id,json_extract(new.image,'$.public_key'));
END;
