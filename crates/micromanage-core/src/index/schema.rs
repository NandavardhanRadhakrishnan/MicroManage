//! Tables and the schema version. A version change drops everything derived
//! from transcripts (they are re-parsed) and keeps the user's sign-offs.

use rusqlite::{Connection, OptionalExtension};

/// Bump when the stored shape changes. Everything but `signoff` is rebuilt.
pub const SCHEMA_VERSION: i64 = 7;

const DERIVED: &str = "
CREATE TABLE files (
    path        TEXT PRIMARY KEY,
    project     TEXT NOT NULL,
    session_id  TEXT NOT NULL,
    agent_id    TEXT,
    meta_path   TEXT,
    size        INTEGER NOT NULL,
    mtime_ms    INTEGER NOT NULL,
    unparsed    INTEGER NOT NULL,
    outcome     TEXT NOT NULL
);
CREATE INDEX files_session ON files(session_id);
CREATE TABLE messages (
    message_id  TEXT NOT NULL,
    path        TEXT NOT NULL,
    first_ts    INTEGER NOT NULL,
    file_end    INTEGER NOT NULL,
    PRIMARY KEY (message_id, path)
);
CREATE TABLE copies (
    message_id  TEXT NOT NULL,
    path        TEXT NOT NULL,
    PRIMARY KEY (message_id, path)
);
CREATE TABLE events (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL,
    line        INTEGER NOT NULL,
    session_id  TEXT NOT NULL,
    agent_id    TEXT,
    agent_type  TEXT NOT NULL,
    project     TEXT NOT NULL,
    kind        TEXT NOT NULL,
    tool        TEXT,
    target      TEXT,
    model       TEXT,
    origin      TEXT,
    ts          INTEGER NOT NULL,
    text        TEXT,
    message_id  TEXT,
    duration_ms INTEGER,
    is_error    TEXT,
    permission  TEXT,
    stop_reason TEXT,
    branch      TEXT,
    version     TEXT,
    result_chars      INTEGER,
    usage_input       INTEGER,
    usage_output      INTEGER,
    usage_cache_read  INTEGER,
    usage_cache_write INTEGER,
    usage_thinking    INTEGER,
    input       TEXT
);
CREATE INDEX events_path ON events(path);
CREATE INDEX events_ts ON events(ts);
";

const DROP_DERIVED: &str = "
DROP TABLE IF EXISTS files;
DROP TABLE IF EXISTS messages;
DROP TABLE IF EXISTS copies;
DROP TABLE IF EXISTS events;
";

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS signoff (session_id TEXT PRIMARY KEY, finished_at INTEGER NOT NULL);",
    )?;
    let current: Option<i64> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if current != Some(SCHEMA_VERSION) {
        conn.execute_batch(DROP_DERIVED)?;
        conn.execute_batch(DERIVED)?;
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
            [SCHEMA_VERSION],
        )?;
    }
    Ok(())
}
