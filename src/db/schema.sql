-- The tables of the store. A change here needs a new step in moves.rs, which brings a store in use to it.
--
-- The names of kinds, states and fields come from the settings and are checked against them when the store is opened.
-- An item is never deleted, so its number and its ids are never used again. All times are milliseconds since 1970.
--
-- Every index is there for the questions named beside it; the test in tests.rs fails when a question reads a whole
-- table, and when an index is used by none. No statistics are kept: the questions are written so that they need none,
-- and are answered the same way in a store of any size.

-- Who made a change: an agent by where it runs, its model, if that was told, and its conversation, or a person by name.
CREATE TABLE authors (
    number INTEGER PRIMARY KEY,
    person TEXT NOT NULL,
    runner TEXT NOT NULL,
    model TEXT NOT NULL,
    conversation TEXT NOT NULL,
    UNIQUE (conversation, model, runner, person),
    CHECK (CASE person WHEN '' THEN runner <> '' AND conversation <> ''
        ELSE runner = '' AND model = '' AND conversation = '' END)
) STRICT;

CREATE TABLE projects (
    number INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE CHECK (name <> '')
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
    priority INTEGER, -- what organises others has none: it is worked out from what it holds
    holder INTEGER REFERENCES authors(number),
    UNIQUE (project, number), -- the newest of a project
    -- The place is in the same project; an item that goes to another takes along all that stands in it.
    FOREIGN KEY (project, place) REFERENCES items(project, number) ON UPDATE CASCADE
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
    UNIQUE (item, number) -- the comments of an item
) STRICT;
-- The items somebody spoke in.
CREATE INDEX comments_author ON comments(author, item);

-- What an item means, as the numbers the model makes from its title and texts, and the way they were made.
CREATE TABLE vectors (
    item INTEGER PRIMARY KEY REFERENCES items(number),
    way INTEGER NOT NULL,
    vector BLOB NOT NULL
) STRICT;

-- The items whose vector is still to be made, or to be made anew.
CREATE TABLE unread (
    item INTEGER PRIMARY KEY REFERENCES items(number)
) STRICT;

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
    FOREIGN KEY (project, item) REFERENCES items(project, number) ON UPDATE CASCADE
) STRICT;
-- The changes of an item.
CREATE INDEX history_item ON history(item);
-- What somebody made.
CREATE INDEX history_author ON history(author);
