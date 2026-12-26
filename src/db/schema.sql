-- The tables of the store. A change here needs a new SCHEMA_VERSION in mod.rs.
--
-- The names of kinds, states and fields come from the settings and are checked against them when the store is opened.
-- An item is never deleted, so its number and its ids are never used again. All times are milliseconds since 1970.

-- Who made a change: an agent by where it runs, its model and its conversation, or a person by name.
CREATE TABLE authors (
    number INTEGER PRIMARY KEY,
    person TEXT NOT NULL,
    runner TEXT NOT NULL,
    model TEXT NOT NULL,
    conversation TEXT NOT NULL,
    UNIQUE (conversation, model, runner, person),
    CHECK (CASE person WHEN '' THEN runner <> '' AND model <> '' AND conversation <> ''
        ELSE runner = '' AND model = '' AND conversation = '' END)
);

CREATE TABLE projects (
    number INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    prefix TEXT NOT NULL UNIQUE -- of the ids of its items
);

CREATE TABLE items (
    number INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE, -- the short one, which everybody uses
    long_id TEXT NOT NULL UNIQUE,
    project INTEGER NOT NULL REFERENCES projects(number),
    place INTEGER REFERENCES items(number), -- the item it stands in; without one it stands in the project
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    state TEXT NOT NULL,
    priority INTEGER NOT NULL,
    holder INTEGER REFERENCES authors(number)
);
-- Every item with the name of its place, as everything that reads one takes it.
CREATE VIEW items_shown AS
    SELECT i.*, COALESCE(p.id, (SELECT name FROM projects WHERE number = i.project)) AS stands_in
    FROM items i LEFT JOIN items p ON p.number = i.place;

CREATE INDEX items_place ON items(place);
CREATE INDEX items_state ON items(state);
CREATE INDEX items_holder ON items(holder) WHERE holder IS NOT NULL;

-- The texts of an item. The words of a list stand one on each line.
CREATE TABLE fields (
    item INTEGER NOT NULL REFERENCES items(number),
    field TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (item, field)
) WITHOUT ROWID;

-- What an item waits for.
CREATE TABLE needs (
    item INTEGER NOT NULL REFERENCES items(number),
    needs INTEGER NOT NULL REFERENCES items(number),
    PRIMARY KEY (item, needs)
) WITHOUT ROWID;
CREATE INDEX needs_back ON needs(needs, item);

-- The memories an item or a project rests on; they hold for all that stands in it.
CREATE TABLE memories (
    number INTEGER PRIMARY KEY,
    item INTEGER REFERENCES items(number),
    project INTEGER REFERENCES projects(number),
    memory TEXT NOT NULL,
    UNIQUE (item, memory),
    UNIQUE (project, memory),
    CHECK ((item IS NULL) <> (project IS NULL))
);
CREATE INDEX memories_memory ON memories(memory);

CREATE TABLE comments (
    number INTEGER PRIMARY KEY,
    item INTEGER NOT NULL REFERENCES items(number),
    author INTEGER NOT NULL REFERENCES authors(number),
    at INTEGER NOT NULL,
    text TEXT NOT NULL,
    question INTEGER NOT NULL, -- 1 when it waits for an answer
    answers INTEGER REFERENCES comments(number)
);
CREATE INDEX comments_item ON comments(item);
CREATE INDEX comments_author ON comments(author);
CREATE INDEX comments_answers ON comments(answers) WHERE answers IS NOT NULL;

-- Every change of an item or a project: what was changed, from what, to what.
CREATE TABLE history (
    number INTEGER PRIMARY KEY,
    item INTEGER REFERENCES items(number),
    project INTEGER REFERENCES projects(number),
    author INTEGER NOT NULL REFERENCES authors(number),
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    old TEXT,
    new TEXT,
    reason TEXT,
    CHECK ((item IS NULL) <> (project IS NULL))
);
CREATE INDEX history_item ON history(item);
CREATE INDEX history_author ON history(author);
CREATE INDEX history_at ON history(at);
