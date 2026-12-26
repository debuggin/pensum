-- The tables of the store. A change here needs a new SCHEMA_VERSION in mod.rs.

CREATE TABLE workers (
    id TEXT PRIMARY KEY,
    max_claims INTEGER NOT NULL,
    registered_at INTEGER NOT NULL
);

-- All times are milliseconds since 1970, all tags one JSON array.
CREATE TABLE tasks (
    number INTEGER PRIMARY KEY, -- the row of the task in tasks_fts
    id TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    description TEXT,
    status TEXT NOT NULL,
    priority INTEGER NOT NULL,
    tags TEXT NOT NULL DEFAULT '[]',
    worker_id TEXT REFERENCES workers(id),
    claimed_at INTEGER,
    started_at INTEGER,
    completed_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER,
    deleted_by TEXT,
    deleted_reason TEXT
);
-- The tasks that are not deleted. Every question about tasks reads from here; only what writes them, and the export,
-- goes to the table itself.
CREATE VIEW live_tasks AS SELECT * FROM tasks WHERE deleted_at IS NULL;

CREATE INDEX idx_tasks_worker_status ON tasks(worker_id, status);
CREATE INDEX idx_tasks_status ON tasks(status);

CREATE TABLE dependencies (
    from_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    to_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    dep_type TEXT NOT NULL,
    PRIMARY KEY (from_task_id, to_task_id, dep_type)
);
CREATE INDEX idx_dependencies_to ON dependencies(to_task_id, dep_type);
CREATE INDEX idx_dependencies_type ON dependencies(dep_type);

CREATE TABLE attachments (
    number INTEGER PRIMARY KEY, -- the row of the attachment in attachments_fts
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    attachment_type TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (task_id, attachment_type, sequence)
);

-- Every state each task was in. The open entry, without an end, is the state it is in now.
CREATE TABLE task_sequence (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    worker_id TEXT,
    status TEXT NOT NULL,
    reason TEXT,
    timestamp INTEGER NOT NULL,
    end_timestamp INTEGER
);
CREATE INDEX idx_task_sequence_task ON task_sequence(task_id, id);
CREATE INDEX idx_task_sequence_time ON task_sequence(timestamp);

-- The text that search looks through, kept in step by the triggers. A row is found by its number: SQLite looks through
-- the whole table for one with a certain task_id.
CREATE VIRTUAL TABLE tasks_fts USING fts5(task_id UNINDEXED, title, description);

CREATE TRIGGER tasks_fts_insert AFTER INSERT ON tasks BEGIN
    INSERT INTO tasks_fts(rowid, task_id, title, description)
    VALUES (NEW.number, NEW.id, NEW.title, COALESCE(NEW.description, ''));
END;
CREATE TRIGGER tasks_fts_update AFTER UPDATE OF title, description ON tasks BEGIN
    DELETE FROM tasks_fts WHERE rowid = OLD.number;
    INSERT INTO tasks_fts(rowid, task_id, title, description)
    VALUES (NEW.number, NEW.id, NEW.title, COALESCE(NEW.description, ''));
END;
CREATE TRIGGER tasks_fts_delete AFTER DELETE ON tasks BEGIN
    DELETE FROM tasks_fts WHERE rowid = OLD.number;
END;

CREATE VIRTUAL TABLE attachments_fts USING fts5(
    task_id UNINDEXED, attachment_type UNINDEXED, sequence UNINDEXED, name, content
);

CREATE TRIGGER attachments_fts_insert AFTER INSERT ON attachments WHEN NEW.mime_type LIKE 'text/%' BEGIN
    INSERT INTO attachments_fts(rowid, task_id, attachment_type, sequence, name, content)
    VALUES (NEW.number, NEW.task_id, NEW.attachment_type, NEW.sequence, NEW.name, NEW.content);
END;
CREATE TRIGGER attachments_fts_delete AFTER DELETE ON attachments BEGIN
    DELETE FROM attachments_fts WHERE rowid = OLD.number;
END;
