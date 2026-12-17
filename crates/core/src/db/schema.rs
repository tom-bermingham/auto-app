use rusqlite::Connection;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS system_state (
    key         TEXT PRIMARY KEY,
    value_json  TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    disabled_at   INTEGER
);

CREATE TABLE IF NOT EXISTS sessions (
    token_hash  TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('cookie', 'api_token')),
    label       TEXT,
    expires_at  INTEGER,
    revoked_at  INTEGER,
    created_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id                  TEXT PRIMARY KEY,
    name                TEXT NOT NULL,
    slug                TEXT NOT NULL UNIQUE,
    graph_rev           INTEGER NOT NULL DEFAULT 1,
    durability_override TEXT,
    retention_days      INTEGER NOT NULL DEFAULT 7,
    disk_quota_bytes    INTEGER NOT NULL DEFAULT 10737418240,
    created_at          INTEGER NOT NULL,
    archived_at         INTEGER
);

CREATE TABLE IF NOT EXISTS boxes (
    id                         TEXT PRIMARY KEY,
    project_id                 TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name                       TEXT NOT NULL,
    app_id                     TEXT NOT NULL,
    app_version                INTEGER NOT NULL DEFAULT 1,
    config_rev                 INTEGER NOT NULL DEFAULT 1,
    current_config_id          TEXT NOT NULL,
    pos_x                      REAL NOT NULL DEFAULT 0.0,
    pos_y                      REAL NOT NULL DEFAULT 0.0,
    enabled                    INTEGER NOT NULL DEFAULT 1,
    fan_in_policy              TEXT NOT NULL DEFAULT 'fifo' CHECK (fan_in_policy IN ('fifo', 'coalesce')),
    current_generation_id      TEXT,
    last_success_generation_id TEXT,
    fence                      INTEGER NOT NULL DEFAULT 0,
    deleted_at                 INTEGER
);

CREATE TABLE IF NOT EXISTS box_config_versions (
    id          TEXT PRIMARY KEY,
    box_id      TEXT NOT NULL REFERENCES boxes(id) ON DELETE CASCADE,
    revision    INTEGER NOT NULL,
    config_json TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE(box_id, revision)
);

CREATE TABLE IF NOT EXISTS edges (
    id                TEXT PRIMARY KEY,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    source_box_id     TEXT NOT NULL REFERENCES boxes(id),
    source_port       TEXT NOT NULL,
    dest_box_id       TEXT NOT NULL REFERENCES boxes(id),
    dest_port         TEXT NOT NULL,
    alias             TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('data', 'trigger')),
    ordinal           INTEGER NOT NULL DEFAULT 0,
    filename_filter   TEXT,
    media_type_filter TEXT,
    enabled           INTEGER NOT NULL DEFAULT 1,
    deleted_at        INTEGER
);

CREATE TABLE IF NOT EXISTS asset_drafts (
    id           TEXT PRIMARY KEY,
    box_id       TEXT NOT NULL REFERENCES boxes(id) ON DELETE CASCADE,
    display_name TEXT NOT NULL,
    op           TEXT NOT NULL CHECK (op IN ('upsert', 'delete')),
    media_type   TEXT NOT NULL DEFAULT 'application/octet-stream',
    byte_size    INTEGER NOT NULL DEFAULT 0,
    sha256       TEXT NOT NULL DEFAULT '',
    rel_path     TEXT NOT NULL DEFAULT '',
    meta_json    TEXT,
    uploaded_by  TEXT,
    created_at   INTEGER NOT NULL,
    UNIQUE(box_id, display_name)
);

CREATE TABLE IF NOT EXISTS triggers (
    id                   TEXT PRIMARY KEY,
    project_id           TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    box_id               TEXT NOT NULL REFERENCES boxes(id),
    cause                TEXT NOT NULL CHECK (cause IN ('manual', 'upstream', 'timer', 'form_submit')),
    source_event_id      INTEGER,
    edge_id              TEXT,
    source_generation_id TEXT,
    dedupe_key           TEXT UNIQUE,
    idempotency_key      TEXT,
    trace_id             TEXT NOT NULL,
    causation_id         TEXT,
    payload_json         TEXT,
    state                TEXT NOT NULL,
    wait_deadline_at     INTEGER,
    created_at           INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS executions (
    id                TEXT PRIMARY KEY,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    box_id            TEXT NOT NULL REFERENCES boxes(id),
    trigger_id        TEXT NOT NULL REFERENCES triggers(id),
    config_version_id TEXT NOT NULL REFERENCES box_config_versions(id),
    state             TEXT NOT NULL CHECK (state IN (
        'waiting_inputs', 'queued', 'waiting_human', 'running',
        'succeeded', 'failed', 'cancelled', 'expired'
    )),
    trace_id          TEXT NOT NULL,
    causation_id      TEXT,
    queued_at         INTEGER NOT NULL,
    started_at        INTEGER,
    finished_at       INTEGER,
    error_code        TEXT,
    error_detail      TEXT
);

CREATE TABLE IF NOT EXISTS execution_inputs (
    execution_id         TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
    edge_id              TEXT NOT NULL,
    edge_alias           TEXT NOT NULL,
    port_alias           TEXT NOT NULL,
    source_generation_id TEXT NOT NULL,
    file_id              TEXT NOT NULL,
    ordinal              INTEGER NOT NULL,
    PRIMARY KEY (execution_id, edge_id, file_id)
);

CREATE TABLE IF NOT EXISTS attempts (
    id               TEXT PRIMARY KEY,
    execution_id     TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
    attempt_no       INTEGER NOT NULL,
    boot_id          TEXT NOT NULL,
    fence            INTEGER NOT NULL,
    lease_expires_at INTEGER NOT NULL,
    started_at       INTEGER NOT NULL,
    finished_at      INTEGER,
    duration_us      INTEGER,
    state            TEXT NOT NULL CHECK (state IN ('running', 'succeeded', 'failed', 'cancelled', 'lost')),
    error_code       TEXT,
    error_detail     TEXT,
    tokens_in        INTEGER NOT NULL DEFAULT 0,
    tokens_out       INTEGER NOT NULL DEFAULT 0,
    search_calls     INTEGER NOT NULL DEFAULT 0,
    cost_microusd    INTEGER NOT NULL DEFAULT 0,
    cache_hit        INTEGER NOT NULL DEFAULT 0,
    UNIQUE(execution_id, attempt_no)
);

CREATE TABLE IF NOT EXISTS generations (
    id              TEXT PRIMARY KEY,
    project_id      TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    box_id          TEXT NOT NULL REFERENCES boxes(id),
    execution_id    TEXT NOT NULL REFERENCES executions(id),
    gen_seq         INTEGER NOT NULL,
    file_count      INTEGER NOT NULL DEFAULT 0,
    total_bytes     INTEGER NOT NULL DEFAULT 0,
    rel_path        TEXT NOT NULL,
    manifest_sha256 TEXT NOT NULL,
    lifecycle       TEXT NOT NULL DEFAULT 'committed' CHECK (lifecycle IN ('committed', 'deleting', 'purged', 'corrupt')),
    created_at      INTEGER NOT NULL,
    UNIQUE(box_id, gen_seq)
);

CREATE TABLE IF NOT EXISTS files (
    id            TEXT PRIMARY KEY,
    generation_id TEXT NOT NULL REFERENCES generations(id) ON DELETE CASCADE,
    box_id        TEXT NOT NULL REFERENCES boxes(id),
    ordinal       INTEGER NOT NULL,
    display_name  TEXT NOT NULL,
    media_type    TEXT NOT NULL,
    byte_size     INTEGER NOT NULL,
    sha256        TEXT NOT NULL,
    rel_path      TEXT NOT NULL,
    meta_json     TEXT
);

CREATE TABLE IF NOT EXISTS outbox (
    id                   TEXT PRIMARY KEY,
    project_id           TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    source_event_id      INTEGER NOT NULL,
    source_box_id        TEXT NOT NULL,
    source_generation_id TEXT NOT NULL,
    edge_id              TEXT NOT NULL,
    dest_box_id          TEXT NOT NULL,
    dedupe_key           TEXT NOT NULL UNIQUE,
    state                TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'delivered', 'suppressed')),
    attempts             INTEGER NOT NULL DEFAULT 0,
    next_attempt_at      INTEGER NOT NULL,
    created_at           INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS timer_schedules (
    box_id           TEXT PRIMARY KEY REFERENCES boxes(id) ON DELETE CASCADE,
    schedule_version INTEGER NOT NULL DEFAULT 1,
    interval_ms      INTEGER NOT NULL CHECK (interval_ms >= 1000),
    offset_ms        INTEGER NOT NULL DEFAULT 0,
    anchor_utc_ms    INTEGER NOT NULL DEFAULT 0,
    misfire_policy   TEXT NOT NULL DEFAULT 'coalesce' CHECK (misfire_policy IN ('coalesce', 'skip', 'bounded_replay')),
    max_replay       INTEGER NOT NULL DEFAULT 5,
    next_due_ms      INTEGER NOT NULL,
    enabled          INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS timer_ticks (
    box_id           TEXT NOT NULL REFERENCES boxes(id) ON DELETE CASCADE,
    schedule_version INTEGER NOT NULL,
    scheduled_at_ms  INTEGER NOT NULL,
    actual_at_ms     INTEGER NOT NULL,
    missed_count     INTEGER NOT NULL DEFAULT 0,
    disposition      TEXT NOT NULL,
    UNIQUE(box_id, schedule_version, scheduled_at_ms)
);

CREATE TABLE IF NOT EXISTS capabilities (
    id               TEXT PRIMARY KEY,
    project_id       TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    box_id           TEXT NOT NULL REFERENCES boxes(id),
    kind             TEXT NOT NULL CHECK (kind IN ('publish_versioned', 'publish_stable', 'publish_directory', 'public_form')),
    token_hash       TEXT NOT NULL UNIQUE,
    token_ciphertext BLOB NOT NULL,
    token_nonce      BLOB NOT NULL,
    key_version      INTEGER NOT NULL DEFAULT 1,
    slots_json       TEXT NOT NULL DEFAULT '{}',
    max_uses         INTEGER,
    use_count        INTEGER NOT NULL DEFAULT 0,
    expires_at       INTEGER,
    revoked_at       INTEGER,
    created_at       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS secrets (
    id          TEXT PRIMARY KEY,
    project_id  TEXT,
    name        TEXT NOT NULL,
    ciphertext  BLOB NOT NULL,
    nonce       BLOB NOT NULL,
    key_version INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_secrets_scope_name
    ON secrets(COALESCE(project_id, ''), name);

CREATE TABLE IF NOT EXISTS events (
    seq           INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id    TEXT NOT NULL,
    box_id        TEXT,
    execution_id  TEXT,
    attempt_id    TEXT,
    actor_user_id TEXT,
    event_type    TEXT NOT NULL,
    trace_id      TEXT,
    causation_id  TEXT,
    detail_json   TEXT NOT NULL DEFAULT '{}',
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS file_pins (
    generation_id TEXT NOT NULL REFERENCES generations(id) ON DELETE CASCADE,
    holder_kind   TEXT NOT NULL CHECK (holder_kind IN ('execution', 'capability', 'backup')),
    holder_id     TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (generation_id, holder_kind, holder_id)
);

CREATE TABLE IF NOT EXISTS ai_cache (
    cache_key     TEXT PRIMARY KEY,
    box_id        TEXT NOT NULL REFERENCES boxes(id) ON DELETE CASCADE,
    generation_id TEXT NOT NULL REFERENCES generations(id) ON DELETE CASCADE,
    expires_at_ms INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL
);

-- Hot-path indexes
CREATE INDEX IF NOT EXISTS idx_boxes_project ON boxes(project_id) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_edges_project ON edges(project_id) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_edges_source ON edges(source_box_id) WHERE deleted_at IS NULL AND enabled = 1;
CREATE INDEX IF NOT EXISTS idx_edges_dest ON edges(dest_box_id) WHERE deleted_at IS NULL AND enabled = 1;
CREATE UNIQUE INDEX IF NOT EXISTS idx_edges_dest_alias ON edges(dest_box_id, alias) WHERE deleted_at IS NULL AND kind = 'data';
CREATE INDEX IF NOT EXISTS idx_triggers_box_idemp ON triggers(box_id, idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_executions_box_state ON executions(box_id, state, queued_at);
CREATE INDEX IF NOT EXISTS idx_executions_project_recent ON executions(project_id, queued_at DESC);
CREATE INDEX IF NOT EXISTS idx_outbox_pending ON outbox(state, next_attempt_at) WHERE state = 'pending';
CREATE INDEX IF NOT EXISTS idx_timer_due ON timer_schedules(enabled, next_due_ms) WHERE enabled = 1;
CREATE INDEX IF NOT EXISTS idx_events_project_seq ON events(project_id, seq DESC);
CREATE INDEX IF NOT EXISTS idx_generations_box_seq ON generations(box_id, gen_seq DESC);
CREATE INDEX IF NOT EXISTS idx_files_gen_ord ON files(generation_id, ordinal);
CREATE INDEX IF NOT EXISTS idx_capabilities_box ON capabilities(box_id) WHERE revoked_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_ai_cache_exp ON ai_cache(expires_at_ms);
"#;

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA_SQL)?;
    conn.execute_batch("
    CREATE TABLE IF NOT EXISTS project_state(project_id TEXT PRIMARY KEY,paused INTEGER NOT NULL DEFAULT 1,version INTEGER NOT NULL DEFAULT 1);
    CREATE TABLE IF NOT EXISTS views(project_id TEXT,id TEXT,name TEXT,definition TEXT,revision INTEGER,PRIMARY KEY(project_id,id));
    CREATE TABLE IF NOT EXISTS slot_versions(project_id TEXT,slot TEXT,version INTEGER,PRIMARY KEY(project_id,slot));
    CREATE TABLE IF NOT EXISTS slot_receipts(project_id TEXT,slot TEXT,version INTEGER,box_id TEXT,manifest TEXT,execution_id TEXT,created_at INTEGER,PRIMARY KEY(project_id,slot,version));
    CREATE TABLE IF NOT EXISTS review_decisions(execution_id TEXT PRIMARY KEY,slot TEXT,version INTEGER,manifest TEXT,actor TEXT,decision TEXT,comment TEXT,decided_at INTEGER);
    CREATE TABLE IF NOT EXISTS exceptions(box_id TEXT,version INTEGER,instant INTEGER,PRIMARY KEY(box_id,version,instant));
    CREATE TABLE IF NOT EXISTS receipts(scope TEXT,key TEXT,digest TEXT,status INTEGER,body BLOB,created_at INTEGER,PRIMARY KEY(scope,key));
    ")?;
    crate::prune::init(conn)?;
    crate::engine::init(conn)?;
    crate::history::init(conn)
}
