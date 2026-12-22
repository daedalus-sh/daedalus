-- Every trigger of links.sql writes to the view `withdraw_link`.
CREATE TRIGGER end_link INSTEAD OF INSERT ON withdraw_link
BEGIN
    UPDATE enrollment_legacy_links SET withdrawn=1 WHERE id=new.id;
    DELETE FROM enrollment_tokens WHERE node_id=new.id;
    UPDATE enrollment_grants SET state=CASE WHEN peer IS NULL THEN 'ended' ELSE 'cleanup' END
        WHERE state IN ('active','preparing') AND purpose='machine'
        AND hex(subject)=upper(new.public_key);
    UPDATE invitations SET invalidated=1 WHERE locator IN
        (SELECT locator FROM invitation_keys WHERE hex(subject)=upper(new.public_key))
        AND NOT EXISTS (SELECT 1 FROM enrollment_grants g
                        WHERE g.exchange=invitations.exchange AND g.purpose='device');
END;
