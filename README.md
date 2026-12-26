# Pensum

A server that keeps tasks and the links between them for many agents at once. It speaks
[MCP](https://modelcontextprotocol.io) over HTTP and has no other way in: no command line and no web pages.

Work is kept as items of three kinds. An epic organises others, to any depth, and has no work of its own; a task is
something to be made or changed; a bug is something that is wrong. Each kind has its own fields, and an item refuses
those of another kind and names its own for the same thing. Every item has exactly one place: a task or a bug stands in
an epic, an epic in another or in its project. A link says what an item waits for. No circle can arise, neither in the
places nor in the order nor in both together.

What others wait for counts as urgent as the most urgent of them; that is worked out at each question and never stored.
The memories an epic or a project names hold for everything in it, and each item lists all that hold for it, with where
each comes from. Every change is kept in the history with its author, its time and its reason.

The kinds, their fields, the names of the links and states, the priorities and the gates, which say what an item must have, all
stand in one [settings file](config/pensum.yaml).

## Run

One server serves everybody, in a container of its own; [deploy](deploy/README.md) builds, starts, backs up and restores
it. Without a container:

```
cargo build --release
PENSUM_TOKEN=<secret> PENSUM_READ_ONLY_TOKEN=<another> target/release/pensum
```

It takes no arguments and answers MCP over HTTP at `http://127.0.0.1:8770/mcp`. Every request needs one of the two
tokens; without one nothing is answered. With the first everything can be done, with the second only what reads, and
only those tools are listed. An MCP client is told:

```json
{ "mcpServers": { "pensum": { "type": "http", "url": "http://127.0.0.1:8770/mcp",
                              "headers": { "Authorization": "Bearer ${PENSUM_TOKEN}",
                                           "Pensum-Runner": "${PENSUM_RUNNER}",
                                           "Pensum-Model": "${PENSUM_MODEL}",
                                           "Pensum-Conversation": "${PENSUM_CONVERSATION}" } } } }
```

The last three say who is calling, and a change without all of them is refused. They are given once for each agent, by
whoever starts it; an agent that another one starts gets its own. The runner is any text: only who starts the agents
knows what it stands for. A person gives `Pensum-Person` instead of the three.

One task makes all changes, in the order they come, and answers when a change is on the disk. Changes that wait at the
same time are written together, but each is made whole or not at all by itself. Questions are answered side by side, each
from one moment of the store, so a long list holds up nobody. The changes of a `bulk_update` take their turns with those
of others. Every request stands for itself: after a restart clients go on without connecting anew.

## Tools

| Tool | What it does |
|---|---|
| `projects` | Lists the projects with their memories |
| `create_project` | Makes a project: its name, the prefix of its ids, its memories |
| `update_project` | Changes the name or the memories of a project |
| `create` | Makes an item with its fields, place, links and memories |
| `get` | Reads one item whole, with the memories that hold for it and its comments |
| `list` | Lists items: what can start, what waits, what is claimed, what lacks something the gates ask for, or by kind, state, place, link and memory |
| `claim` | Takes an item to work on it, and returns it whole |
| `update` | Changes the fields, the place, the memories, the priority or the state of an item |
| `bulk_update` | Brings several items into one state |
| `scan` | Follows the links from an item: before, after, above, below |
| `summary` | Counts the items of a project in each state |
| `link` | Says that items wait for others |
| `unlink` | Takes that back |
| `comment` | Says something about an item, asks something, or answers |
| `activity` | Shows what a conversation holds, has said, and has asked without an answer yet |
| `search` | Finds items by the words in their titles, fields and comments |
| `history` | Shows what was changed, by whom, when and why |
| `export` | Writes the whole store into a file |
| `import` | Fills an empty store from an export |

The store gives every item its ids, a short one that everything shows and takes, and a long one. A part of a short id
does if it fits only one item. What can start comes by the nearest stage, then by the priority that counts. A stage is an
epic that waits for another epic or is waited for by one, and an item serves it by standing in it or by being needed for
it.

Every answer is JSON. An error has a `code` and a `message`. An argument a tool does not have, or one of another type,
is refused.

## Settings

[config/pensum.yaml](config/pensum.yaml) is built in and holds every default with its explanation. To change something,
name a file of your own in `PENSUM_CONFIG_PATH`; each section in it replaces the whole section of that name. The server
checks the settings when it starts, and with them what is in the store, and stops with the line and the reason if
something is wrong. A field added to a kind there is there after a restart, for that kind only.

## Data

The store is one SQLite database; its tables are in [src/db/schema.sql](src/db/schema.sql). A store with tables of
another version is refused. An export holds the whole store as JSON, and an `import` keeps the rules a change keeps.

## Origin and licence

See [NOTICE](NOTICE) and [LICENSE](LICENSE) (Apache-2.0).
