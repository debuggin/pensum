# Pensum

A server that keeps tasks and the links between them for many agents at once. It speaks
[MCP](https://modelcontextprotocol.io) over HTTP and has no other way in: no command line and no web pages.

A task has a title, a description, a state, a priority from 0 to 10, tags, and what is attached to it. Links say what
waits for what and what belongs to what; no circle can arise, and a task has at most one parent. A worker claims a
task before it works on it, and nobody else changes it until it is let go. Every change of state is kept with its
time, its worker and its reason.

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
                              "headers": { "Authorization": "Bearer ${PENSUM_TOKEN}" } } } }
```

One task makes all changes, in the order they come, and answers when a change is on the disk. A change is made whole or
not at all. Questions are answered side by side, each from one moment of the store, so a long list holds up nobody. The
changes of a `bulk_update` or a `link` of several tasks take their turns with those of others. Every request stands for
itself: after a restart clients go on without connecting anew.

## Tools

| Tool | What it does |
|---|---|
| `connect` | Registers a worker and returns its id, the states and the types of links |
| `disconnect` | Takes a worker out and lets go of its tasks |
| `list_agents` | Lists the workers and how many tasks each is at work on |
| `create` | Makes a task |
| `create_tree` | Makes a task with its children, and theirs, in one change |
| `get` | Reads one task with what it waits for and a list of its attachments |
| `list_tasks` | Lists tasks: what can start, what waits, what is claimed, or by state, holder, parent and tags |
| `claim` | Takes a task and starts on it |
| `update` | Changes the fields or the state of a task, or gives it to another worker |
| `bulk_update` | Brings several tasks into one state |
| `delete` | Marks a task as deleted, or takes it out for good |
| `scan` | Follows the links from a task: before, after, above, below |
| `status_summary` | Counts the tasks in each state |
| `link` | Links tasks |
| `unlink` | Removes links |
| `relink` | Removes links and makes others in one change |
| `attach` | Keeps a note, a commit or a result with a task |
| `attachments` | Reads attachments with their contents |
| `detach` | Deletes the attachments of a type |
| `search` | Finds tasks by the words in them and in their attachments |
| `task_history` | Shows every state a task was in, and the time spent in each |
| `project_history` | Shows the changes of state of all tasks in a span of time |
| `export` | Writes the whole store into a file |
| `import` | Fills an empty store from an export |

Every answer is JSON. An error has a `code`, a `message` and, where there is one, a `suggestion`. An argument a tool
does not have is refused.

## Settings

[config/pensum.yaml](config/pensum.yaml) is built in and holds every default with its explanation: the address,
where the data goes, the states and the ways between them, the types of links, the gates, and the types of attachments. To change
something, name a file of your own in `PENSUM_CONFIG_PATH`; each section in it replaces the whole section of that name.
The server checks the settings when it starts and stops with the reason if something is wrong.

## Data

The store is one SQLite database; its tables are in [src/db/schema.sql](src/db/schema.sql). A store with tables of
another version is refused. To move to another one, `export` from the old and `import` into the new. Attachments are kept
in the database too.

## Origin and licence

See [NOTICE](NOTICE) and [LICENSE](LICENSE) (Apache-2.0).
