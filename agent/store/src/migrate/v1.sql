PRAGMA foreign_keys=OFF;
PRAGMA application_id=1145128260;
PRAGMA user_version=1;
BEGIN;
CREATE TABLE migrations (
            area TEXT NOT NULL, version INTEGER NOT NULL CHECK(version > 0),
            applied_at INTEGER NOT NULL DEFAULT(unixepoch()),
            PRIMARY KEY(area,version)) STRICT;
INSERT INTO "migrations" VALUES('core',1,1797968811);
INSERT INTO "migrations" VALUES('people',1,1797968811);
INSERT INTO "migrations" VALUES('people',2,1797968811);
INSERT INTO "migrations" VALUES('recovery',1,1797968811);
INSERT INTO "migrations" VALUES('ownership',2,1797968811);
INSERT INTO "migrations" VALUES('ownership',3,1797968811);
INSERT INTO "migrations" VALUES('machines',1,1797968811);
INSERT INTO "migrations" VALUES('machines',2,1797968811);
INSERT INTO "migrations" VALUES('machines',3,1797968811);
INSERT INTO "migrations" VALUES('game_history',1,1797968811);
INSERT INTO "migrations" VALUES('enrollment',1,1797968811);
INSERT INTO "migrations" VALUES('invitations',1,1797968811);
INSERT INTO "migrations" VALUES('enrollment_grants',1,1797968811);
INSERT INTO "migrations" VALUES('mcp_tokens',1,1797968811);
INSERT INTO "migrations" VALUES('updates',1,1797968811);
INSERT INTO "migrations" VALUES('draft',1,1797968811);
INSERT INTO "migrations" VALUES('preferences',1,1797968811);
INSERT INTO "migrations" VALUES('reports',1,1797968811);
INSERT INTO "migrations" VALUES('apply-ops',1,1797968811);
CREATE TABLE people(
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL CHECK(role IN ('owner','member','guest')),
    password TEXT NOT NULL CHECK(password LIKE '$argon2id$%'),
    created_at INTEGER NOT NULL,
    disabled_at INTEGER
) STRICT;
INSERT INTO "people" VALUES(1,'owner','owner','$argon2id$fixture',1790000000,NULL);
INSERT INTO "people" VALUES(2,'member','member','$argon2id$fixture',1790000001,NULL);
INSERT INTO "people" VALUES(3,'gone','guest','$argon2id$fixture',1790000002,1790000100);
CREATE TABLE sessions(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    person INTEGER NOT NULL REFERENCES people(id),
    created_at INTEGER NOT NULL,
    last_seen INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at),
    revoked_at INTEGER,
    revoked_reason TEXT
) STRICT;
INSERT INTO "sessions" VALUES(x'5555555555555555555555555555555555555555555555555555555555555555',1,1790000000,1790000500,4000000000,NULL,NULL);
INSERT INTO "sessions" VALUES(x'6666666666666666666666666666666666666666666666666666666666666666',3,1790000002,1790000003,4000000000,1790000100,'disabled');
CREATE TABLE setup_codes(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    purpose TEXT NOT NULL CHECK(purpose='first-owner'),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at)
) STRICT;
CREATE TABLE access_events(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    actor TEXT,
    kind TEXT NOT NULL,
    subject TEXT
) STRICT;
INSERT INTO "access_events" VALUES(1,1790000000,NULL,'first-owner','owner');
INSERT INTO "access_events" VALUES(2,1790000100,'owner','disabled','gone');
CREATE TABLE pocket_id_links(
    person INTEGER PRIMARY KEY REFERENCES people(id),
    subject TEXT NOT NULL UNIQUE CHECK(length(subject) BETWEEN 1 AND 64),
    linked_at INTEGER NOT NULL,
    linked_by TEXT NOT NULL
) STRICT;
INSERT INTO "pocket_id_links" VALUES(1,'subject-1',1790000200,'owner');
CREATE TABLE recovery_keys(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    person INTEGER NOT NULL REFERENCES people(id),
    created_at INTEGER NOT NULL,
    ended_at INTEGER,
    ended_reason TEXT CHECK(ended_reason IN ('used','rotated','revoked','role','replaced')),
    CHECK((ended_at IS NULL) = (ended_reason IS NULL))
) STRICT;
CREATE TABLE console_codes(
    digest BLOB PRIMARY KEY CHECK(length(digest)=32),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK(expires_at > created_at)
) STRICT;
CREATE TABLE owners(
    family TEXT PRIMARY KEY,
    epoch TEXT NOT NULL,
    executor TEXT NOT NULL CHECK(executor IN ('legacy','rust')),
    generation INTEGER NOT NULL CHECK(generation>0),
    paused INTEGER NOT NULL CHECK(paused IN (0,1)),
    checkpoint BLOB CHECK(length(checkpoint)=32)
) STRICT;
INSERT INTO "owners" VALUES('machines','machines-1','rust',2,0,x'18b136666ba9e833ed7f679401ffe5c1456b5eb40a5efb4c40d2b8d75f21c5f6');
INSERT INTO "owners" VALUES('enrollment','enrollment-v1-2-eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee','rust',2,0,x'f684bd0aaaddf7fcefc3330c9999e1adec132924707669966c966d719bfb0e25');
INSERT INTO "owners" VALUES('mcp_tokens','tokens-1','rust',2,0,x'0707070707070707070707070707070707070707070707070707070707070707');
INSERT INTO "owners" VALUES('updates','updates-1','rust',2,0,x'4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945');
INSERT INTO "owners" VALUES('deploy','deploy-1','rust',2,0,x'0808080808080808080808080808080808080808080808080808080808080808');
CREATE TABLE runs(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    family TEXT NOT NULL REFERENCES owners(family),
    generation INTEGER NOT NULL,
    principal TEXT NOT NULL,
    operation TEXT NOT NULL,
    target TEXT NOT NULL,
    request_key TEXT NOT NULL,
    intent BLOB NOT NULL CHECK(length(intent)=32),
    state TEXT NOT NULL CHECK(state IN ('pending','uncertain','applied','restored','cancelled','unknown')),
    UNIQUE(principal,operation,target,request_key)
) STRICT;
INSERT INTO "runs" VALUES(1,'machines',2,'owner','machines.revoke','3333333333333333','k1',x'0303030303030303030303030303030303030303030303030303030303030303','applied');
INSERT INTO "runs" VALUES(2,'machines',2,'owner','machines.create','4444444444444444','k2',x'0303030303030303030303030303030303030303030303030303030303030303','applied');
INSERT INTO "runs" VALUES(3,'machines',2,'owner','machines.forget','4444444444444444','k3',x'0303030303030303030303030303030303030303030303030303030303030303','applied');
INSERT INTO "runs" VALUES(4,'machines',2,'owner','machines.wake','1111111111111111','k4',x'0303030303030303030303030303030303030303030303030303030303030303','unknown');
INSERT INTO "runs" VALUES(5,'machines',2,'owner','machines.restart','1111111111111111','k5',x'0303030303030303030303030303030303030303030303030303030303030303','uncertain');
INSERT INTO "runs" VALUES(6,'machines',1,'node','machines.write.observed','1111111111111111','n1',x'0000000000000000000000000000000000000000000000000000000000000000','unknown');
INSERT INTO "runs" VALUES(7,'machines',1,'node','machines.write.observed','1111111111111111','n2',x'0000000000000000000000000000000000000000000000000000000000000000','unknown');
INSERT INTO "runs" VALUES(8,'machines',1,'node','machines.write.observed','1111111111111111','n3',x'0000000000000000000000000000000000000000000000000000000000000000','applied');
INSERT INTO "runs" VALUES(9,'machines',2,'route-writer','gateway.route','route:chat','r1',x'0000000000000000000000000000000000000000000000000000000000000000','uncertain');
INSERT INTO "runs" VALUES(10,'updates',2,'owner','engine-update','updates:engine','u1',x'd8568ca673202236855014b64bfe190a1f0e884b46bfcb766b3cc56ffac91e14','applied');
INSERT INTO "runs" VALUES(11,'updates',2,'owner','image-update','updates:image','u2',x'1af4815363d6e60762089dd9ef1dccb64486560b3795fdc65e0a9b314b64a55e','uncertain');
CREATE TABLE machines(
       id TEXT PRIMARY KEY,
       image TEXT NOT NULL CHECK(json_valid(image))
     ) STRICT;
INSERT INTO "machines" VALUES('1111111111111111','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"desk","id":"1111111111111111","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"macos","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"1111111111111111111111111111111111111111111111111111111111111111","revoked_at":null,"state":"approved"}');
INSERT INTO "machines" VALUES('2222222222222222','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"phone","id":"2222222222222222","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"ios","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"2222222222222222222222222222222222222222222222222222222222222222","revoked_at":null,"state":"approved"}');
INSERT INTO "machines" VALUES('3333333333333333','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"old","id":"3333333333333333","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"linux","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"3333333333333333333333333333333333333333333333333333333333333333","revoked_at":"2026-11-01T00:00:00Z","state":"revoked"}');
CREATE TABLE machine_journal(
       seq INTEGER PRIMARY KEY AUTOINCREMENT,
       generation INTEGER NOT NULL,
       run INTEGER NOT NULL REFERENCES runs(id),
       id TEXT NOT NULL,
       image TEXT CHECK(image IS NULL OR json_valid(image))
     ) STRICT;
INSERT INTO "machine_journal" VALUES(1,2,1,'3333333333333333','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"old","id":"3333333333333333","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"linux","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"3333333333333333333333333333333333333333333333333333333333333333","revoked_at":"2026-11-01T00:00:00Z","state":"revoked"}');
INSERT INTO "machine_journal" VALUES(2,2,2,'4444444444444444','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"lab","id":"4444444444444444","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"linux","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"4444444444444444444444444444444444444444444444444444444444444444","revoked_at":null,"state":"pending"}');
INSERT INTO "machine_journal" VALUES(3,2,3,'4444444444444444',NULL);
INSERT INTO "machine_journal" VALUES(4,1,6,'1111111111111111','{"agent_version":"0.41.0","approved_at":"2026-10-01T10:01:00+00:00","approved_by":"owner","arch":"x86_64","device":null,"first_seen_at":"2026-10-01T10:00:00.123456+00:00","hostname":"desk","id":"1111111111111111","lan_ip":null,"last_seen_at":"2026-12-22T10:00:00.5+00:00","mac":null,"os":"macos","policy":{"alertLinkDown":true,"claudeRemoteControl":false},"policy_changed_at":null,"policy_changed_by":null,"public_key":"1111111111111111111111111111111111111111111111111111111111111111","revoked_at":null,"state":"approved"}');
CREATE TABLE machine_mirror(
       one INTEGER PRIMARY KEY CHECK(one=1),
       acked INTEGER NOT NULL CHECK(acked>=0)
     ) STRICT;
INSERT INTO "machine_mirror" VALUES(1,0);
CREATE TABLE routes(
       alias TEXT PRIMARY KEY,
       gateway TEXT NOT NULL,
       node TEXT,
       model TEXT,
       revision INTEGER NOT NULL CHECK(revision>0),
       CHECK((node IS NULL)=(model IS NULL))
     ) STRICT;
INSERT INTO "routes" VALUES('chat','litellm','1111111111111111/lemonade','m',3);
CREATE TABLE route_observed(
       alias TEXT PRIMARY KEY REFERENCES routes(alias),
       revision INTEGER NOT NULL,
       node TEXT,
       model TEXT,
       binding INTEGER,
       at TEXT NOT NULL
     ) STRICT;
INSERT INTO "route_observed" VALUES('chat',3,'1111111111111111/lemonade','m',3,'2026-12-22T00:00:00Z');
CREATE TABLE route_leases(
       node TEXT PRIMARY KEY,
       alias TEXT NOT NULL,
       revision INTEGER NOT NULL,
       step TEXT NOT NULL,
       run INTEGER NOT NULL REFERENCES runs(id)
     ) STRICT;
INSERT INTO "route_leases" VALUES('1111111111111111/lemonade','chat',3,'put',9);
CREATE TABLE machine_doubts(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       step TEXT CHECK(step IS NULL OR json_valid(step)),
       since TEXT NOT NULL,
       landed INTEGER NOT NULL CHECK(landed IN (0,1))
     ) STRICT;
INSERT INTO "machine_doubts" VALUES(4,'{"verb":"wake"}','2026-12-01T00:00:00Z',0);
INSERT INTO "machine_doubts" VALUES(5,'{"verb":"restart"}','2026-12-22T00:00:00Z',1);
CREATE TABLE game_history_rows(
                source TEXT NOT NULL,
                identity TEXT NOT NULL,
                image TEXT NOT NULL,
                PRIMARY KEY(source,identity)
             ) STRICT, WITHOUT ROWID;
INSERT INTO "game_history_rows" VALUES('aoe_games','["g"]','{"key":"g","started_at":"2026-12-02T00:00:00Z"}');
INSERT INTO "game_history_rows" VALUES('league_frames','[9,1]','{"game_id":9,"n":1}');
INSERT INTO "game_history_rows" VALUES('league_games','[9]','{"frames":2,"game_id":9,"started_at":"2026-12-01T00:00:00Z"}');
INSERT INTO "game_history_rows" VALUES('runner_jobs','[23]','{"id":23,"status":"queued"}');
INSERT INTO "game_history_rows" VALUES('runners','["r1"]','{"name":"r1"}');
INSERT INTO "game_history_rows" VALUES('settings','["providers.box"]','{"key":"providers.box","value":{"a":1}}');
CREATE TABLE enrollment_tokens(
    node_id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL, last_used_at INTEGER
) STRICT;
INSERT INTO "enrollment_tokens" VALUES('2222222222222222','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',1790000000000000,1790000000000001);
CREATE TABLE enrollment_tunnels(
    node_id TEXT PRIMARY KEY, client_id INTEGER NOT NULL UNIQUE,
    address TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;
INSERT INTO "enrollment_tunnels" VALUES('2222222222222222',7,'192.0.2.7',1);
INSERT INTO "enrollment_tunnels" VALUES('3333333333333333',8,'192.0.2.8',2);
CREATE TABLE enrollment_tickets(
    ticket_hash TEXT PRIMARY KEY, client_id INTEGER NOT NULL UNIQUE,
    address TEXT NOT NULL, created_by TEXT NOT NULL, expires_at INTEGER NOT NULL,
    spent_at INTEGER, created_at INTEGER NOT NULL
) STRICT;
INSERT INTO "enrollment_tickets" VALUES('cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc',9,'192.0.2.9','owner',20,NULL,1);
CREATE TABLE enrollment_codes(
    code_hash TEXT PRIMARY KEY, node_id TEXT NOT NULL, client_id INTEGER NOT NULL,
    challenge TEXT NOT NULL, controller_pin TEXT NOT NULL,
    controller_address TEXT NOT NULL, expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE invitations(
          locator BLOB PRIMARY KEY CHECK(length(locator)=32),
          binding BLOB NOT NULL CHECK(length(binding)=32),
          issuer_session BLOB NOT NULL CHECK(length(issuer_session)=32),
          person INTEGER NOT NULL REFERENCES people(id),
          role TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL,
          exchange BLOB UNIQUE CHECK(length(exchange)=32),
          spent INTEGER, revoked INTEGER, invalidated INTEGER NOT NULL DEFAULT 0
        ) STRICT;
INSERT INTO "invitations" VALUES(x'7777777777777777777777777777777777777777777777777777777777777777',x'7777777777777777777777777777777777777777777777777777777777777777',x'5555555555555555555555555555555555555555555555555555555555555555',1,'owner',1790000300,1790000900,x'9999999999999999999999999999999999999999999999999999999999999999',1790000310,NULL,0);
INSERT INTO "invitations" VALUES(x'8888888888888888888888888888888888888888888888888888888888888888',x'8888888888888888888888888888888888888888888888888888888888888888',x'5555555555555555555555555555555555555555555555555555555555555555',1,'owner',1790000300,1790000900,x'0000000000000000000000000000000000000000000000000000000000000000',1790000310,NULL,0);
CREATE TABLE invitation_keys(
    locator BLOB PRIMARY KEY REFERENCES invitations(locator),
    subject BLOB NOT NULL CHECK(length(subject)=32)
) STRICT;
INSERT INTO "invitation_keys" VALUES(x'7777777777777777777777777777777777777777777777777777777777777777',x'dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd');
INSERT INTO "invitation_keys" VALUES(x'8888888888888888888888888888888888888888888888888888888888888888',x'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee');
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
INSERT INTO "enrollment_grants" VALUES(x'9999999999999999999999999999999999999999999999999999999999999999',x'dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd','device','site.example',x'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc','enrollment-v1-2-eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee',2,NULL,'active',1790000310,1790000311);
INSERT INTO "enrollment_grants" VALUES(x'0000000000000000000000000000000000000000000000000000000000000000',x'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee','machine','site.example',x'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc','enrollment-v1-2-eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee',2,'peer-e','cleanup',1790000310,1790000311);
CREATE TABLE enrollment_device_tokens(
    exchange BLOB PRIMARY KEY REFERENCES enrollment_grants(exchange),
    digest BLOB UNIQUE NOT NULL CHECK(length(digest)=32)
) STRICT;
INSERT INTO "enrollment_device_tokens" VALUES(x'9999999999999999999999999999999999999999999999999999999999999999',x'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff');
CREATE TABLE enrollment_devices(
    locator BLOB PRIMARY KEY REFERENCES invitations(locator),
    level TEXT NOT NULL CHECK(level IN ('look','act')),
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
    seen INTEGER
) STRICT;
INSERT INTO "enrollment_devices" VALUES(x'7777777777777777777777777777777777777777777777777777777777777777','act','New phone',1790000400);
CREATE TABLE enrollment_witness(
            id INTEGER PRIMARY KEY CHECK(id=1), stamp BLOB NOT NULL CHECK(length(stamp)=32)
        ) STRICT;
INSERT INTO "enrollment_witness" VALUES(1,x'7ee63fc8d3df69a47ae2a37768a62c2bb2dd86729b5e39dc8b74fea728d7f647');
CREATE TABLE enrollment_legacy_links(
        id TEXT PRIMARY KEY, public_key TEXT NOT NULL UNIQUE CHECK(length(public_key)=64),
        withdrawn INTEGER NOT NULL DEFAULT 0 CHECK(withdrawn IN (0,1))
    ) STRICT;
INSERT INTO "enrollment_legacy_links" VALUES('1111111111111111','1111111111111111111111111111111111111111111111111111111111111111',0);
INSERT INTO "enrollment_legacy_links" VALUES('2222222222222222','2222222222222222222222222222222222222222222222222222222222222222',0);
INSERT INTO "enrollment_legacy_links" VALUES('3333333333333333','3333333333333333333333333333333333333333333333333333333333333333',1);
CREATE TABLE enrollment_legacy_peers(
          node_id TEXT PRIMARY KEY, identity BLOB UNIQUE NOT NULL CHECK(length(identity)=32),
          client_id INTEGER UNIQUE NOT NULL,address TEXT UNIQUE NOT NULL,
          peer BLOB UNIQUE NOT NULL CHECK(length(peer)=32),created_at INTEGER NOT NULL
        ) STRICT;
INSERT INTO "enrollment_legacy_peers" VALUES('2222222222222222',x'2222222222222222222222222222222222222222222222222222222222222222',7,'192.0.2.7',x'7272727272727272727272727272727272727272727272727272727272727272',1);
INSERT INTO "enrollment_legacy_peers" VALUES('3333333333333333',x'3333333333333333333333333333333333333333333333333333333333333333',8,'192.0.2.8',x'8383838383838383838383838383838383838383838383838383838383838383',2);
CREATE TABLE mcp_tokens(
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                scope TEXT NOT NULL CHECK(scope IN ('read','write')),
                token_hash TEXT NOT NULL UNIQUE CHECK(length(token_hash)=64 AND token_hash NOT GLOB '*[^0-9a-f]*'),
                created_at INTEGER NOT NULL,
                last_used_at INTEGER,
                revoked_at INTEGER
            ) STRICT;
INSERT INTO "mcp_tokens" VALUES('00000000-0000-4000-8000-000000000001','laptop','write','5555555555555555555555555555555555555555555555555555555555555555',1790000000000001,1790000000000009,NULL);
INSERT INTO "mcp_tokens" VALUES('00000000-0000-4000-8000-000000000002','lost','read','6666666666666666666666666666666666666666666666666666666666666666',1790000000000002,NULL,1790000000000010);
CREATE TABLE update_queue(
       one INTEGER PRIMARY KEY CHECK(one=1),
       revision INTEGER NOT NULL CHECK(revision>=0),
       queue TEXT NOT NULL CHECK(json_valid(queue) AND json_type(queue)='array'),
       actor TEXT
     ) STRICT;
INSERT INTO "update_queue" VALUES(1,2,'[{"container":"grafana","toTag":"2","tag":"1","lockstep":[],"ceremony":null,"typed":""},{"container":"loki","toTag":"2","tag":"1","lockstep":[],"ceremony":null,"typed":""}]','owner');
CREATE TABLE update_runs(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       kind TEXT NOT NULL CHECK(kind IN('image','version','engine','claude-code')),
       request TEXT NOT NULL CHECK(json_valid(request)),
       claim TEXT CHECK(claim IS NULL OR json_valid(claim)),
       session TEXT,
       unit TEXT,
       lost INTEGER NOT NULL DEFAULT 0 CHECK(lost IN(0,1)),
       phase TEXT NOT NULL DEFAULT '',
       outcome TEXT CHECK(outcome IS NULL OR json_valid(outcome)),
       updated_at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
INSERT INTO "update_runs" VALUES(10,'engine','{}',NULL,'life-1','unit-1',0,'','{"state":"done"}',1797968811);
INSERT INTO "update_runs" VALUES(11,'image','{}','[{"container":"grafana","toTag":"2","tag":"1","lockstep":[],"ceremony":null,"typed":""},{"container":"loki","toTag":"2","tag":"1","lockstep":[],"ceremony":null,"typed":""}]','life-1','unit-2',0,'',NULL,1797968811);
CREATE TABLE update_lists(
       name TEXT PRIMARY KEY CHECK(name IN('updates.pending','versions.pending','images.freshness')),
       body TEXT NOT NULL CHECK(json_valid(body)),
       checked_at INTEGER NOT NULL
     ) STRICT;
INSERT INTO "update_lists" VALUES('updates.pending','{"rows":[1]}',1790000000000);
CREATE TABLE site_draft(
       site TEXT PRIMARY KEY CHECK(site='site'),
       owner TEXT NOT NULL CHECK(owner IN('legacy','moving-in','store','moving-out')),
       generation INTEGER NOT NULL CHECK(generation>=0),
       revision INTEGER NOT NULL CHECK(revision>=0),
       document BLOB CHECK(document IS NULL OR length(document)<=262144),
       actor TEXT,
       imported TEXT,
       released TEXT,
       updated_at INTEGER NOT NULL DEFAULT(unixepoch()),
       CHECK(document IS NULL OR owner='store' OR owner='moving-out')
     ) STRICT;
INSERT INTO "site_draft" VALUES('site','store',2,1,x'7b226964656e74697479223a7b7d7d','owner','abc','def',1797968811);
CREATE TABLE preferences(
       key TEXT PRIMARY KEY CHECK(key IN('ui.theme','site.commit')),
       value BLOB NOT NULL CHECK(length(value)<=16384),
       actor TEXT NOT NULL,
       updated_at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
INSERT INTO "preferences" VALUES('ui.theme',x'7b227072657365744964223a22736c617465222c22736368656d65223a226461726b227d','owner',1797968811);
CREATE TABLE preferences_carried(
       id INTEGER PRIMARY KEY CHECK(id=1),
       keys INTEGER NOT NULL CHECK(keys>=0),
       at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
CREATE TABLE observations(
                node TEXT PRIMARY KEY,enrollment INTEGER NOT NULL,sequence INTEGER NOT NULL DEFAULT 0,
                observed_at INTEGER, connected INTEGER, ready INTEGER) STRICT;
INSERT INTO "observations" VALUES('1111111111111111',1,0,NULL,NULL,NULL);
CREATE TABLE module_actions_v1(
            id INTEGER PRIMARY KEY, actor TEXT NOT NULL, request TEXT NOT NULL,
            unit TEXT NOT NULL, digest BLOB UNIQUE NOT NULL, started INTEGER NOT NULL,
            finished INTEGER, outcome TEXT CHECK(outcome IN ('done','failed','refused')),
            UNIQUE(actor,request)
        ) STRICT;
INSERT INTO "module_actions_v1" VALUES(1,'owner','req','podman-x.service',x'0404040404040404040404040404040404040404040404040404040404040404',1797968811,NULL,NULL);
CREATE TABLE apply_operations(
       seq INTEGER PRIMARY KEY,
       operation TEXT NOT NULL UNIQUE CHECK(length(operation)=16),
       digest BLOB NOT NULL CHECK(length(digest)=32),
       base TEXT NOT NULL CHECK(length(base)<=512),
       actor TEXT NOT NULL CHECK(length(actor) BETWEEN 1 AND 200),
       run TEXT CHECK(run IS NULL OR length(run)=16),
       state TEXT NOT NULL CHECK(state IN('intent','started','applied','failed','not-applied','committed')),
       outcome_commit TEXT CHECK(outcome_commit IS NULL OR length(outcome_commit) BETWEEN 4 AND 64),
       resumed INTEGER NOT NULL DEFAULT 0 CHECK(resumed IN(0,1)),
       created_at INTEGER NOT NULL DEFAULT(unixepoch()),
       settled_at INTEGER
     ) STRICT;
INSERT INTO "apply_operations" VALUES(1,'00112233445566aa',x'0505050505050505050505050505050505050505050505050505050505050505','base','owner','00112233445566ab','committed','abcdef12',0,1797968811,1797968811);
CREATE TABLE deploy_builds (
  id TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  app TEXT NOT NULL,
  lane TEXT NOT NULL CHECK (lane IN ('main','pr')),
  pr_number INTEGER,
  sha TEXT NOT NULL,
  strategy TEXT NOT NULL CHECK (strategy IN ('auto','railpack','dockerfile')),
  resolved_strategy TEXT CHECK (resolved_strategy IN ('railpack','dockerfile')),
  publish TEXT NOT NULL CHECK (publish IN ('live','candidate')),
  requested_by TEXT NOT NULL CHECK (requested_by IN ('webhook','sweep','operator')),
  actor TEXT,
  delivery_id TEXT,
  state TEXT NOT NULL CHECK (state IN ('queued','cloning','detecting','checking','building',
    'publishing','succeeded','failed','cancelled','superseded')),
  phase TEXT NOT NULL DEFAULT '',
  error TEXT,
  detected TEXT,
  warnings TEXT,
  facts TEXT,
  checks TEXT,
  digest TEXT,
  image_ref TEXT,
  size_bytes REAL,
  timings TEXT NOT NULL DEFAULT '{}',
  check_run_id INTEGER,
  deployment_id INTEGER,
  reported INTEGER NOT NULL DEFAULT 0 CHECK (reported IN (0,1)),
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO "deploy_builds" VALUES('b1','a1','widget','main',NULL,'aaaa','auto',NULL,'live','webhook',NULL,NULL,'succeeded','',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,'{}',NULL,NULL,0,1790000000123,NULL,1790000009123);
INSERT INTO "deploy_builds" VALUES('b2','a1','widget','main',NULL,'bbbb','auto',NULL,'live','operator',NULL,NULL,'failed','building',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,'{}',NULL,NULL,0,1790000100000,NULL,1790000109000);
CREATE TABLE deploy_deliveries (
  id TEXT PRIMARY KEY,
  event TEXT NOT NULL,
  action TEXT,
  outcome TEXT NOT NULL,
  received_at INTEGER NOT NULL,
  -- A push's move of its branch, kept to order a late delivery (older_than_live).
  repo_id INTEGER,
  git_ref TEXT,
  before_sha TEXT,
  after_sha TEXT
) STRICT;
INSERT INTO "deploy_deliveries" VALUES('h1','push',NULL,'queued:b1',1790000000123,4242,'refs/heads/main','0000','aaaa');
CREATE TABLE deploy_delivery_receipts (
  id TEXT PRIMARY KEY,
  intent BLOB NOT NULL CHECK(length(intent)=32),
  answer TEXT NOT NULL
) STRICT;
INSERT INTO "deploy_delivery_receipts" VALUES('h1',x'0000000000000000000000000000000000000000000000000000000000000000','{}');
CREATE TABLE deploy_requests (
  principal TEXT NOT NULL,
  operation TEXT NOT NULL,
  target TEXT NOT NULL,
  key TEXT NOT NULL,
  intent TEXT NOT NULL,
  outcome TEXT,
  at INTEGER NOT NULL,
  PRIMARY KEY (principal, operation, target, key)
) STRICT;
INSERT INTO "deploy_requests" VALUES('owner','build.now','widget','q1','{}','{}',1790000000000);
CREATE TABLE deploy_deployments (
  id TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  digest TEXT NOT NULL,
  previous_digest TEXT,
  result TEXT NOT NULL,
  http_code TEXT,
  started_at INTEGER NOT NULL,
  finished_at INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL,
  revision TEXT,
  source_url TEXT,
  image_created_at INTEGER
) STRICT;
INSERT INTO "deploy_deployments" VALUES('d1','a1','sha256:1',NULL,'ok','200',1790000000123,1790000001123,1000,'aaaa',NULL,NULL);
INSERT INTO "deploy_deployments" VALUES('d2','a1','sha256:2','sha256:1','ok','200',1790000200000,1790000201000,1000,'bbbb',NULL,NULL);
CREATE TABLE deploy_locks (
  name TEXT PRIMARY KEY,
  holder TEXT NOT NULL,
  taken_at INTEGER NOT NULL
) STRICT;
CREATE TABLE deploy_dispatch (
  slot INTEGER PRIMARY KEY CHECK(slot=1),
  build_id TEXT NOT NULL REFERENCES deploy_builds(id),
  started INTEGER NOT NULL,
  run TEXT UNIQUE
) STRICT;
CREATE TABLE deploy_setup(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 epoch TEXT NOT NULL, generation INTEGER NOT NULL,
 register_sha256 BLOB, setup_apply TEXT
) STRICT;
INSERT INTO "deploy_setup" VALUES(1,'deploy-1',2,x'0000000000000000000000000000000000000000000000000000000000000000','{"id":"run","apps":["widget"]}');
CREATE TABLE deploy_origin(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 epoch BLOB NOT NULL, position INTEGER NOT NULL, digest BLOB NOT NULL
) STRICT;
INSERT INTO "deploy_origin" VALUES(1,x'00000000000000000000000000000000',41,x'0000000000000000000000000000000000000000000000000000000000000000');
CREATE TABLE deploy_source(
 name TEXT NOT NULL, id TEXT NOT NULL, image TEXT NOT NULL, projected TEXT,
 PRIMARY KEY(name,id)
) STRICT;
INSERT INTO "deploy_source" VALUES('apps','a1','{"auth_allowed_groups":null,"auth_bypass_rule":null,"auth_health_path":null,"auth_isolated":false,"auth_mode":"none","awaiting_image":false,"build_on_box":true,"build_publish":"live","build_strategy":"auto","deploy_enable":true,"description":"","egress_container":null,"egress_host_port":null,"github_repo_id":4242,"hostname":null,"id":"a1","image":null,"limit_cpus":null,"limit_memory_mb":null,"limit_pids":null,"litellm":false,"mail":false,"managed_in_nix":false,"name":"widget","notes":{},"object_storage":false,"postgres":false,"prometheus":false,"railpack_env":{},"source_mode":"registry","stage":"live","updated_at":"2026-11-19T14:00:00.000Z"}',NULL);
INSERT INTO "deploy_source" VALUES('settings','builds.lastSweep','{"key":"builds.lastSweep","updated_at":"2026-12-01T00:00:00.000Z","value":{"at":"2026-12-01T00:00:00.000Z","enqueued":[],"pinned":[],"skipped":null}}',NULL);
INSERT INTO "deploy_source" VALUES('builds','b1','{"actor":null,"app_id":"a1","check_run_id":null,"checks":null,"created_at":"2026-09-21T13:33:20.123456+00:00","delivery_id":null,"deployment_id":null,"detected":null,"digest":null,"error":null,"facts":null,"id":"b1","image_ref":null,"lane":"main","phase":null,"pr_number":null,"publish":"live","reported":false,"requested_by":"webhook","resolved_strategy":null,"sha":"aaaa","size_bytes":null,"started_at":null,"state":"succeeded","strategy":"auto","timings":null,"updated_at":"2026-09-21T14:13:29.123Z","warnings":null}','{"actor":null,"app_id":"a1","check_run_id":null,"checks":null,"created_at":"2026-09-21T14:13:20.123Z","delivery_id":null,"deployment_id":null,"detected":null,"digest":null,"error":null,"facts":null,"id":"b1","image_ref":null,"lane":"main","phase":"","pr_number":null,"publish":"live","reported":false,"requested_by":"webhook","resolved_strategy":null,"sha":"aaaa","size_bytes":null,"started_at":null,"state":"succeeded","strategy":"auto","timings":{},"updated_at":"2026-09-21T14:13:29.123Z","warnings":null}');
INSERT INTO "deploy_source" VALUES('deployments','d1','{"app_id":"a1","digest":"sha256:1","duration_ms":1000,"finished_at":"2026-09-21T14:13:21.123Z","http_code":"200","id":"d1","image_created_at":null,"previous_digest":null,"result":"ok","revision":"aaaa","source_url":null,"started_at":"2026-09-21T13:33:20.123456+00:00"}','{"app_id":"a1","digest":"sha256:1","duration_ms":1000,"finished_at":"2026-09-21T14:13:21.123Z","http_code":"200","id":"d1","image_created_at":null,"previous_digest":null,"result":"ok","revision":"aaaa","source_url":null,"started_at":"2026-09-21T14:13:20.123Z"}');
INSERT INTO "deploy_source" VALUES('github_deliveries','h1','{"action":null,"event":"push","id":"h1","outcome":"queued:b1","received_at":"2026-09-21T13:33:20.123456+00:00"}','{"action":null,"event":"push","id":"h1","outcome":"queued:b1","received_at":"2026-09-21T14:13:20.123Z"}');
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('access_events',2);
INSERT INTO sqlite_sequence VALUES('machine_journal',4);
INSERT INTO sqlite_sequence VALUES('runs',11);
CREATE INDEX sessions_person ON sessions(person) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX recovery_keys_live ON recovery_keys(person) WHERE ended_at IS NULL;
CREATE UNIQUE INDEX active_target ON runs(target) WHERE state IN ('pending','uncertain');
CREATE TRIGGER invalidate_invitations AFTER UPDATE OF role,disabled_at ON people
        WHEN old.role IS NOT new.role OR old.disabled_at IS NOT new.disabled_at
        BEGIN
          UPDATE invitations SET invalidated=1 WHERE spent IS NULL AND
            (person=new.id OR issuer_session IN (SELECT digest FROM sessions WHERE person=new.id));
        END;
CREATE INDEX invitations_by_key ON invitation_keys(subject);
CREATE UNIQUE INDEX one_grant_per_key ON enrollment_grants(subject) WHERE state!='ended';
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
CREATE TRIGGER drain_enrollment BEFORE UPDATE OF paused ON owners
WHEN new.family='enrollment' AND new.paused=1 AND
    EXISTS(SELECT 1 FROM enrollment_grants WHERE state!='ended')
BEGIN
    SELECT RAISE(ABORT,'reconcile enrollment grants before transfer');
END;
CREATE TRIGGER revoke_device_token AFTER UPDATE OF state ON enrollment_grants
WHEN new.state IN ('cleanup','ended')
BEGIN
    DELETE FROM enrollment_device_tokens WHERE exchange=new.exchange;
END;
CREATE TRIGGER refuse_duplicate_link BEFORE INSERT ON invitation_keys
WHEN EXISTS(SELECT 1 FROM enrollment_legacy_links
            WHERE public_key=lower(hex(new.subject)) AND withdrawn=0)
  OR EXISTS(SELECT 1 FROM machines
            WHERE lower(json_extract(image,'$.public_key'))=lower(hex(new.subject))
              AND json_extract(image,'$.state')='revoked')
BEGIN
    SELECT RAISE(ABORT,'remove the existing machine before enrollment');
END;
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
CREATE TRIGGER fixed_peer BEFORE UPDATE ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'fixed peer'); END;
CREATE TRIGGER keep_peer BEFORE DELETE ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'fixed peer'); END;
CREATE TRIGGER seal_peers BEFORE INSERT ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'sealed peers'); END;
CREATE UNIQUE INDEX module_action_busy ON module_actions_v1(unit) WHERE finished IS NULL;
CREATE UNIQUE INDEX apply_operations_one_unsettled ON apply_operations((1))
       WHERE state IN('intent','started');
CREATE UNIQUE INDEX deploy_builds_one_queued_per_lane
  ON deploy_builds (app_id, lane) WHERE state = 'queued';
CREATE INDEX deploy_builds_app_lane ON deploy_builds (app_id, lane, created_at);
CREATE INDEX deploy_deliveries_branch ON deploy_deliveries (repo_id, git_ref);
CREATE INDEX deploy_deployments_app ON deploy_deployments (app_id, started_at);
COMMIT;
