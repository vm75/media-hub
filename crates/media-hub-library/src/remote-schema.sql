-- Persist credential metadata only, never bearer secrets or playback commands.
CREATE TABLE IF NOT EXISTS remote_devices (
    id TEXT PRIMARY KEY NOT NULL,
    installation TEXT NOT NULL,
    label TEXT NOT NULL CHECK(length(label) BETWEEN 1 AND 128),
    owner_client TEXT NOT NULL,
    base_profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    owner_binding BLOB NOT NULL CHECK(length(owner_binding)=32),
    owner_session BLOB CHECK(owner_session IS NULL OR length(owner_session)=32),
    credential_digest BLOB NOT NULL UNIQUE CHECK(length(credential_digest)=32),
    generation INTEGER NOT NULL DEFAULT 1 CHECK(generation>0),
    created INTEGER NOT NULL DEFAULT(unixepoch()),
    last_seen INTEGER,
    revoked INTEGER
);
CREATE TABLE IF NOT EXISTS remote_agents (
    id TEXT PRIMARY KEY NOT NULL,
    label TEXT NOT NULL CHECK(length(label) BETWEEN 1 AND 128),
    credential_digest BLOB NOT NULL UNIQUE CHECK(length(credential_digest)=32),
    generation INTEGER NOT NULL DEFAULT 1 CHECK(generation>0),
    created INTEGER NOT NULL DEFAULT(unixepoch()),
    revoked INTEGER
);
CREATE TABLE IF NOT EXISTS remote_agent_grants (
    agent TEXT NOT NULL REFERENCES remote_agents(id) ON DELETE CASCADE,
    device TEXT NOT NULL REFERENCES remote_devices(id) ON DELETE CASCADE,
    profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    can_play INTEGER NOT NULL CHECK(can_play IN (0,1)),
    can_control INTEGER NOT NULL CHECK(can_control IN (0,1)),
    PRIMARY KEY(agent,device,profile)
);
PRAGMA user_version=22;
