CREATE TABLE runs(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    family TEXT NOT NULL,
    principal TEXT NOT NULL,
    operation TEXT NOT NULL,
    target TEXT NOT NULL,
    request_key TEXT NOT NULL,
    intent BLOB NOT NULL CHECK(length(intent)=32),
    state TEXT NOT NULL CHECK(state IN ('pending','uncertain','applied','restored','cancelled','unknown')),
    UNIQUE(principal,operation,target,request_key)
) STRICT;
CREATE UNIQUE INDEX active_target ON runs(target) WHERE state IN ('pending','uncertain');
INSERT INTO migrations(area,version) VALUES('ownership',4);
