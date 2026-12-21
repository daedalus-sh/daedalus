CREATE TABLE pocket_id_links(
    person INTEGER PRIMARY KEY REFERENCES people(id),
    subject TEXT NOT NULL UNIQUE CHECK(length(subject) BETWEEN 1 AND 64),
    linked_at INTEGER NOT NULL,
    linked_by TEXT NOT NULL
) STRICT;
INSERT INTO migrations(area,version) VALUES('people',2);
