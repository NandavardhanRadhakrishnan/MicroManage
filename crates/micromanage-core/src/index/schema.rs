//! Tables and the schema version. A version change drops everything derived
//! from transcripts (they are re-parsed) and keeps the user's sign-offs and the
//! tool output summaries, which are checked file by file.

use rusqlite::{Connection, OptionalExtension};

/// Bump when the stored shape changes. Everything but `signoff` and the
/// summary tables is rebuilt.
pub const SCHEMA_VERSION: i64 = 8;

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

/// Tool output summaries (T-59). Not part of `DERIVED`: a schema change keeps
/// them, because each row is redone on its own when its file's size or
/// modification time, or the rule's version, differs from what is stored.
/// Only the background pass and the Tool outputs view read them.
const OUTPUTS: &str = "
CREATE TABLE IF NOT EXISTS output_files (
    path         TEXT PRIMARY KEY,
    session_id   TEXT NOT NULL,
    agent_id     TEXT,
    agent_type   TEXT NOT NULL,
    size         INTEGER NOT NULL,
    mtime_ms     INTEGER NOT NULL,
    rule_version INTEGER NOT NULL,
    error        TEXT
);
CREATE TABLE IF NOT EXISTS tool_outputs (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL REFERENCES output_files(path) ON DELETE CASCADE,
    tool        TEXT NOT NULL,
    tool_use_id TEXT NOT NULL,
    step        INTEGER NOT NULL,
    ts          INTEGER NOT NULL,
    line        INTEGER NOT NULL,
    chars       INTEGER NOT NULL,
    new_values  INTEGER NOT NULL,
    referenced  INTEGER NOT NULL,
    outcome     TEXT NOT NULL,
    last_step   INTEGER
);
CREATE INDEX IF NOT EXISTS tool_outputs_path ON tool_outputs(path);
CREATE INDEX IF NOT EXISTS tool_outputs_tool ON tool_outputs(tool);
CREATE TABLE IF NOT EXISTS output_fields (
    output_id   INTEGER NOT NULL REFERENCES tool_outputs(id) ON DELETE CASCADE,
    field       TEXT NOT NULL,
    new_values  INTEGER NOT NULL,
    referenced  INTEGER NOT NULL,
    keys        INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (output_id, field)
);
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
    // The output tables gained `keys` (T-60). Their rows are redone file by
    // file anyway, so older tables are made again rather than altered.
    let old_fields: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'output_fields'
           AND NOT EXISTS (SELECT 1 FROM pragma_table_info('output_fields') WHERE name = 'keys')",
        [],
        |r| r.get(0),
    )?;
    if old_fields > 0 {
        conn.execute_batch(
            "DROP TABLE output_fields; DROP TABLE tool_outputs; DROP TABLE output_files;",
        )?;
    }
    conn.execute_batch(OUTPUTS)?;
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
