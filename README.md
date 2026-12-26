# Pensum

A server that keeps tasks and the links between them for many agents at once. It speaks
[MCP](https://modelcontextprotocol.io) over HTTP and has no other way in: no command line and no web pages.

Work is kept as items of four kinds. An epic organises others, to any depth, and has no work of its own; a task is
something to be made or changed; a bug is something that is wrong; research is something to be found out. Each kind has its own fields, and an item refuses
those of another kind and names its own for the same thing. Every item has exactly one place: work stands in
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
                              "headers": { "Authorization": "Bearer ${PENSUM_TOKEN}" } } } }
```

### Who is calling

Every change has an author: a runner, a model and a conversation. The program an agent runs in tells them by itself, so
nobody sets anything for a single agent, and an agent that another one started is another author.
[deploy/install.sh](deploy/README.md#put-it-into-the-agents) puts all that follows into the settings of each.

- **Codex** sends all of it with each call. It shows an agent the tools from the start only with this in its
  `config.toml`: `[features.code_mode]` and below it `direct_only_tool_namespaces = ["mcp__pensum"]`.
- **Antigravity** sends the conversation, not the model; the author then says "model not told".
- **Claude Code** sends only a number for each call. A hook tells the rest just before the call; it stands once in the
  `settings.json` of each account. Without it a change is refused, and what only reads works.

```json
{ "hooks": { "PreToolUse": [ { "matcher": "mcp__pensum__.*", "hooks": [
    { "type": "http", "url": "http://127.0.0.1:8770/caller",
      "headers": { "Authorization": "Bearer $PENSUM_TOKEN" }, "allowedEnvVars": ["PENSUM_TOKEN"] } ] } ] } }
```

Of what the hook sends, the numbers of the call, the session and the subagent and the model are kept, in memory and for
an hour. The runner is `claude-code`, `codex` or `antigravity`, unless the header `Pensum-Runner` names another: any text,
which only who starts the agents has to understand.

An agent of any other make gives all three in the headers `Pensum-Runner`, `Pensum-Model` and `Pensum-Conversation`, and
a person gives `Pensum-Person` instead. The header `Project` names the project the caller works in; without it a call
names it, unless there is only one.

One task makes all changes, in the order they come, and answers when a change is on the disk. Changes that wait at the
same time are written together, but each is made whole or not at all by itself. Questions are answered side by side, each
from one moment of the store, so a long list holds up nobody. Every request stands for itself: after a restart clients go on without connecting anew.

## Tools

| Tool | What it does |
|---|---|
| `next` | Shows what of the caller's own lies, and what can start, the most urgent first, each with why |
| `read` | Shows one item whole, with the memories that hold for it, its comments and its history, or what is in a project |
| `find` | Finds items by what a question means and by the words in their titles, texts and comments, several questions at once, or lists them by state, kind or memory |
| `add` | Makes an item with its fields, place, links and memories, or a project; shows the nearest item there is, and how one of the two is left when they are the same |
| `claim` | Takes an item to work on it and shows it whole, or gives it back |
| `comment` | Says something about an item |
| `change` | Changes any field or link of an item, or one passage of a text; links, memories and lists are added to |
| `complete` | Finishes an item that is done, with what shows it |
| `close` | Finishes an item that is not needed, with the reason |

The store gives every item its ids, a short one that everything shows and takes, and a long one. A part of a short id
does if it fits only one item. What can start comes by the priority that counts, then by the nearest stage, then by age.
A stage is an epic that waits for another epic or is waited for by one, and an item serves it by standing in it or by
being needed for it.

Every answer is text. A refused call changes nothing; the refusal names all that is missing or wrong, and the call that
would be right. Whoever has claimed an item, everybody can change, complete or close it; the history has the author, and
the answer says who held it.

## Finding

`find` puts two orders into one: by the words of the question, and by its meaning. For the second a model on the
processor, EmbeddingGemma, turns the title and the beginning of the texts of an item, about 200 words, into a vector, and the
question too; items whose vectors lie near to it are near in meaning. An id, a hash of a commit or its beginning, or a
single word comes first where it stands. The vectors are in the store and are made after a change is on the disk, so no
change waits for the model; until then an item is found by its words. Without one, as in a new store from an export or
after another way of making them, they are made when the server starts.

The model is three files and a library, 220 MB together; `deploy/Dockerfile` names them with their hashes, and the settings
say where they lie. One test asks the model itself: `cargo test -- --include-ignored` with `PENSUM_CONFIG_PATH` naming
settings that say where it lies.

## Settings

[config/pensum.yaml](config/pensum.yaml) is built in and holds every default with its explanation. To change something,
name a file of your own in `PENSUM_CONFIG_PATH`; each section in it replaces the whole section of that name. The server
checks the settings when it starts, and with them what is in the store, and stops with the line and the reason if
something is wrong. A field added to a kind there is there after a restart, for that kind only.

## Data

The store is one SQLite database; its tables are in [src/db/schema.sql](src/db/schema.sql). A store with older
tables is copied and brought to the new ones when the server starts ([src/db/moves.rs](src/db/moves.rs)); one with newer
tables is refused. The library can write the whole store as JSON and fill an empty one from it; that keeps the rules
a change keeps.

## Origin and licence

See [NOTICE](NOTICE) and [LICENSE](LICENSE) (Apache-2.0).
