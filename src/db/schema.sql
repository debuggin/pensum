-- The tables of the store. A change here needs a new SCHEMA_VERSION in mod.rs.
--
-- The names of kinds, states and fields come from the settings and are checked against them when the store is opened.
-- An item is never deleted, so its number and its ids are never used again. All times are milliseconds since 1970.
--
-- Every index is there for the questions named beside it; the test in tests.rs fails when a question reads a whole
-- table, and when an index is used by none. No statistics are kept: the questions are written so that they need none,
-- and are answered the same way in a store of any size.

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
) STRICT;

CREATE TABLE projects (
    number INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE CHECK (name <> ''),
    prefix TEXT NOT NULL UNIQUE CHECK (prefix <> '') -- of the ids of its items
) STRICT;

CREATE TABLE items (
    number INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE, -- the short one, which everybody uses
    long_id TEXT NOT NULL UNIQUE,
    project INTEGER NOT NULL REFERENCES projects(number),
    place INTEGER CHECK (place <> number), -- the item it stands in; without one it stands in the project
    kind TEXT NOT NULL,
    title TEXT NOT NULL CHECK (title <> ''),
    state TEXT NOT NULL,
    priority INTEGER NOT NULL,
    holder INTEGER REFERENCES authors(number),
    UNIQUE (project, number), -- the newest of a project
    FOREIGN KEY (project, place) REFERENCES items(project, number) -- the place is in the same project
) STRICT;
-- Every item with the name of its place, as everything that reads one takes it.
CREATE VIEW items_shown AS
    SELECT i.*, COALESCE(p.id, (SELECT name FROM projects WHERE number = i.project)) AS stands_in
    FROM items i LEFT JOIN items p ON p.number = i.place;

-- The items in some states, and how many; and all that has to be known of the unfinished ones to say what can start.
CREATE INDEX items_state ON items(project, state, number, kind, priority, place);
-- What stands in an item, and whether any of it is unfinished.
CREATE INDEX items_place ON items(place, state);
-- What somebody holds.
CREATE INDEX items_holder ON items(holder) WHERE holder IS NOT NULL;

-- The texts of an item. The words of a list stand one on each line.
CREATE TABLE fields (
    item INTEGER NOT NULL REFERENCES items(number),
    field TEXT NOT NULL,
    text TEXT NOT NULL CHECK (text <> ''),
    PRIMARY KEY (item, field)
) STRICT;

-- What an item waits for.
CREATE TABLE needs (
    item INTEGER NOT NULL REFERENCES items(number),
    needs INTEGER NOT NULL REFERENCES items(number),
    PRIMARY KEY (item, needs),
    CHECK (item <> needs)
) STRICT;
-- What waits for an item.
CREATE INDEX needs_back ON needs(needs, item);

-- The memories an item or a project rests on; they hold for all that stands in it.
CREATE TABLE memories (
    number INTEGER PRIMARY KEY,
    item INTEGER REFERENCES items(number),
    project INTEGER REFERENCES projects(number),
    memory TEXT NOT NULL CHECK (memory <> ''),
    UNIQUE (item, memory),
    UNIQUE (project, memory),
    CHECK ((item IS NULL) <> (project IS NULL))
) STRICT;
-- What names a memory.
CREATE INDEX memories_memory ON memories(memory);

CREATE TABLE comments (
    number INTEGER PRIMARY KEY,
    item INTEGER NOT NULL REFERENCES items(number),
    author INTEGER NOT NULL REFERENCES authors(number),
    at INTEGER NOT NULL,
    text TEXT NOT NULL CHECK (text <> ''),
    question INTEGER NOT NULL CHECK (question IN (0, 1)), -- 1 when it waits for an answer
    answers INTEGER CHECK (answers <> number),
    UNIQUE (item, number), -- the comments of an item
    FOREIGN KEY (item, answers) REFERENCES comments(item, number) -- the question is one about the same item
) STRICT;
-- The newest of an author, and the questions among them.
CREATE INDEX comments_author ON comments(author);
-- Whether a question is answered.
CREATE INDEX comments_answers ON comments(answers) WHERE answers IS NOT NULL;

-- Every change of an item or a project: what was changed, from what, to what.
CREATE TABLE history (
    number INTEGER PRIMARY KEY,
    project INTEGER NOT NULL REFERENCES projects(number),
    item INTEGER, -- without one it is a change of the project itself
    author INTEGER NOT NULL REFERENCES authors(number),
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    old TEXT,
    new TEXT,
    reason TEXT,
    FOREIGN KEY (project, item) REFERENCES items(project, number)
) STRICT;
-- The newest of each.
CREATE INDEX history_item ON history(item);
CREATE INDEX history_project ON history(project);
CREATE INDEX history_author ON history(author);
