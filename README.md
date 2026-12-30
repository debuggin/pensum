# Pensum

[![Windows x64 tests on main](https://github.com/debuggin/pensum/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/debuggin/pensum/actions/workflows/windows.yml)
[![Linux x64 tests on main](https://github.com/debuggin/pensum/actions/workflows/linux-x64.yml/badge.svg?branch=main)](https://github.com/debuggin/pensum/actions/workflows/linux-x64.yml)
[![Linux arm64 tests on main](https://github.com/debuggin/pensum/actions/workflows/linux-arm64.yml/badge.svg?branch=main)](https://github.com/debuggin/pensum/actions/workflows/linux-arm64.yml)
[![macOS Intel tests on main](https://github.com/debuggin/pensum/actions/workflows/macos.yml/badge.svg?branch=main)](https://github.com/debuggin/pensum/actions/workflows/macos.yml)
[![Release and its tests](https://github.com/debuggin/pensum/actions/workflows/release.yml/badge.svg?event=push)](https://github.com/debuggin/pensum/actions/workflows/release.yml)
[![Latest version](https://img.shields.io/github/v/release/debuggin/pensum)](https://github.com/debuggin/pensum/releases/latest)
[![Apache 2.0 licence](https://img.shields.io/github/license/debuggin/pensum)](LICENSE)

Pensum is a task store for teams of AI agents. An agent loses track of its work whenever its context is compacted or its
session ends, and it never hears what the others are doing, so Pensum records what needs doing, what has to
happen first, who is working on what, and how each finished piece of work was shown to be finished. It runs as a single
server with a single database, and agents use its nine tools over [MCP](https://modelcontextprotocol.io). There is no
command line or web interface, because agents need neither. If you run one agent at a time and its work fits into one
conversation, you don't need Pensum; a list in a file will do.

A *pensum* was the wool weighed out to a Roman spinner for the day. You got your share, and in the evening somebody
inspected the thread.

## Getting started

Build the server on x64 Linux or in WSL on Windows x64. You need Docker, Git, OpenSSL and a shell. The build
downloads 220 MB for the search model and runs the server's tests before it creates the image. The agent installer
runs on Linux, macOS and Windows.

On a Mac with Apple silicon, build the server from source with `cargo build --release --locked` and put the paths of the
model and of ONNX Runtime for your Mac into [its settings](config/pensum.yaml); we don't test it there.

### Build from a release

Download `pensum-<version>.zip` from the [latest release](https://github.com/debuggin/pensum/releases/latest).
You can check its SHA-256 hash against `SHA256SUMS` on the same page. Extract the zip and run these commands
in the extracted folder. The script fetches the exact commit of the release from GitHub.

```sh
COMMIT=$(cat COMMIT)
sh deploy/build.sh "$COMMIT"
```

### Build from a clone

To try the latest code on `main`, build from a clone instead.

```sh
git clone https://github.com/debuggin/pensum.git && cd pensum
COMMIT=$(git rev-parse origin/main)
PENSUM_REMOTE=$PWD sh deploy/build.sh "$COMMIT"
```

`build.sh` always fetches a commit from a Git repository. Here `PENSUM_REMOTE` tells it to use your clone.
Changes to files in your working tree have no effect until you commit them and build from that commit.

### Start the server and connect your agents

After either build, continue in the same shell.

```sh
export PENSUM_CREDENTIALS=~/pensum-credentials          # outside any repository
mkdir "$PENSUM_CREDENTIALS"
openssl rand -hex 32 > "$PENSUM_CREDENTIALS/token.txt"
openssl rand -hex 32 > "$PENSUM_CREDENTIALS/read-only-token.txt"

sh deploy/run.sh "pensum:$(echo "$COMMIT" | cut -c1-12)"
```

If Docker runs in WSL and your agents run on Windows, put Pensum's files and the credentials folder where both can reach
them, for example under `/mnt/c/Users/<you>`, which Git Bash calls `/c/Users/<you>`. Don't rely on `~`, which points to
a different folder in Git Bash than in WSL.

`run.sh` waits for Docker to report `healthy` once the store is open and the model is loaded. The server listens on
`http://127.0.0.1:8770/mcp`, and the installer registers it with Claude Code, Codex and Antigravity. Run the installer
from the extracted folder or clone where the agents run (in Git Bash on Windows), with Python 3.11 or newer. To preview the
changes without making them, use `show` instead of `put`.

```sh
export PENSUM_CREDENTIALS=<the same folder>
sh deploy/install.sh put
```

Restart your agent and tell it in plain words what to keep track of: *"Create a project called harbour in Pensum, with
an epic for selling ferry tickets on our site. The payment rules are in docs/payments.md. Before we touch the payment
page, find out where visitors abandon it. Then we'll redesign it so they can pay in a single step."* The agent creates
the epic, with a reference to the payment rules, and puts two items in it: a research item, and a task that depends on
it. Any agent that then calls `next` gets an answer like this:

```
What can start in harbour, the most urgent first:
P1. Its stage cannot be reached without it:
p-ff4zc research: Where do visitors give up on the payment page?
claim takes one and shows all there is to know about it.
```

`P1` is the priority, followed by its definition. The agent that created the item chose it, and the "stage" in the
definition is whatever step of your plan the item belongs to. The task isn't listed because it can't start until the
research is finished.

If you already have tasks, in another tool or in a list, have the agent that leads the move read
[docs/migrating.md](docs/migrating.md) first.

## Why Pensum exists

I run a lot of AI agents at once, and not one of them remembers what I told the others. If I want something done, it has
to be written down somewhere they can all get at it, or I may as well not have said it. So my agents and I had a task
tracker, and I couldn't stand it.

It was slow, and it only let one agent in at a time, which is an awkward property for something whose whole purpose is
to be shared. I could have forgiven that if the contents had been worth waiting for. But when I opened it to find out
what was next, 1,414 of the 1,563 open tasks claimed to be equally important. We had five priority levels that nobody
was using, and our bright idea for fixing that was to have ten.

Mercifully, we never got around to it. I had the agents start instead from an open source server that stores tasks as a
dependency graph, a far better idea than anything we'd had, because it knows which work is waiting on which. Then I
turned the whole crowd loose on it, each running its own copy of the program against the same shared file, and under
load the copies mostly locked each other out. We rebuilt it as one server with a single writer, killed it in the middle
of a write out of sheer distrust, and lost nothing it had confirmed. I was very pleased with us until I noticed that
we'd built a fast, crash-proof landfill. Nothing would stop my agents from filling it with the same garbage, only
quicker.

Fine, we'd be strict. An agent filing a task would have to name another task that it made possible and include a design,
or the server would throw it back. Nobody was going to file junk on my watch.

In 13 of 42 trial runs, the agent hit the first rule, gave up, and never recorded the task at all. Our quality control
was losing the work. Other agents named the epic the task already belonged to, which satisfied the validator and told me
nothing. Then there were the designs, because an agent will do anything to satisfy a required field. Some were just the
task again in different words, which was merely useless. Others were full of decisions that nobody had ever made, least
of all me, ready to mislead the next agent. We had set out to build a lie detector, and it was printing lies.

It would have been lovely to blame the agents. But they didn't have a design, the server refused to take the task
without one, and so they made one up. We'd practically ordered them to. An agent writing down a task knows what I want
and how to tell when it's done. It doesn't know the design yet, and it has no idea what will depend on the task later.
We were demanding answers that didn't exist, and then I got annoyed at the quality of the answers.

So we dropped both rules, the ones we'd been so sure of. To create a task in Pensum, an agent says what's needed and
what would count as finished. What was built, and in which commits, can wait until the task is completed, when the agent
actually knows. The cause of a bug can stay blank until somebody has proven it, and I'll take a blank over a confident
guess any day. Priority had been the same mistake all along: how urgent a task becomes depends on what ends up waiting
for it, and we'd been asking agents to predict that. Now they only say how much it matters on its own, and when
something more urgent gets stuck behind it, the server moves it up.

That left the duplicates. My agents kept filing tasks that were already there, and we were certain they just couldn't
find them, so we built a search that goes by meaning. Then I had to watch agents find the existing task, read it, and
file it again anyway. Now, when an agent creates a task, the server shows it the closest one already there, warns that
this may be a duplicate, and hands over the two calls that merge them. It still happens now and then, and it's still
infuriating.

Finally, I had agents do the same small jobs with the old tracker and with Pensum, and they finished practically the
same number with both. They needed about a quarter fewer calls, which is nice, but it's not the sort of result I'd
frame. Pensum even rejected more calls than the old one, mostly because tasks refer to my rules by id and the agents
kept asking Pensum for the text, which it doesn't have. We'd never told them where it was. After all that effort
learning not to ask agents for things they couldn't know, we forgot to tell them something they needed to.

We also never measured whether the tasks in Pensum are any truer than the ones in the old tracker, so I won't claim that
they are. But it no longer forces my agents to make things up, and when I want to know what's next, it can tell me. It
manages that with five priority levels, which turned out to be plenty.

<a id="what-we-go-by"></a>
What we took away from all this:

- If the server says it's saved, it's saved, even if you pull the plug on it out of spite.
- Only ask an agent for what it can know at that point, unless you enjoy fiction.
- When the server rejects a call, it says everything that's missing, why it matters, and what the correct call would be.
- Don't ask for anything the server can work out for itself.
- If an agent with only the tool's own documentation to go on misuses the tool, the tool is wrong. We checked.

## Items

An item is one of four kinds, each with its own fields.

| Kind | What it is | Required when created | Required when completed |
|---|---|---|---|
| `epic` | A group of other items, nested as deep as you like, with no work of its own | `purpose`, `memories` | nothing: it completes by itself once everything in it is finished and at least one item was actually completed |
| `task` | Work that builds or changes something | `description`, `acceptance` | `implementation`, `commits` |
| `bug` | A defect | `symptom` | `defect`, `failing_before`, `passing_after`, `commits` |
| `research` | A question that needs an answer | `question` | `answer`, `evidence` |

For a bug, `defect` is the proven cause, `failing_before` is the evidence that it failed before the fix, and
`passing_after` is the result of the same check with the fix in place.

An item keeps the kind it was created with, so a task can't become an epic. That is on purpose, because the two are
finished in different ways. A task is the work itself, and whoever did it completes it with what was built and the
commits. An epic only holds other items. It has no work and no commits of its own, and completes by itself. If a task
turns out to be several pieces of work, create an epic, and in it a task for each piece. Then `close` the old task with
a reason that names the epic, or, if it is one of the pieces itself, move it into the epic by changing its `belongs_to`.

Every item also has a title and exactly one parent, given in `belongs_to`. Tasks, bugs and research items belong to an
epic, while an epic belongs to another epic or directly to its project.

Tasks, bugs and research items get a priority from 0 (most urgent) to 4, which says how much they matter on their own.
From there the server works out the priority that counts. An item becomes as urgent as the most urgent item waiting for
it. An epic can't be given a priority: it always has that of the most urgent unfinished item in it, and passes that on to
whatever the epic is waiting for. The other items in the epic stay where they are, unless something urgent is waiting
for the whole epic, because then all of them have to be finished first.

`depends_on` lists what must be finished before an item can start, and `makes_possible` is the same link seen from the
other end. The server refuses cycles, including indirect ones, such as a task that depends on the epic it belongs to.

An item is `open`, `claimed`, `completed` or, if it turned out not to be needed, `closed`. Finished items stay in the
store, along with a history of every change, its author and its time. Comments can be changed and removed once they are
out of date, and the history keeps what they said. `read` shows an item as it is now, and its history only when asked
for the old texts too. A claim lasts until the item is finished or released, and since the agent that made the claim may
be gone for good, anybody can release it.

Each item gets a short id such as `p-ff4zc`, which every tool displays and accepts. Part of an id is enough if it
matches only one item.

### Memories

Pensum uses the word "memories" for the rules that an item has to follow. The `memories` field holds references to those
rules, never their text. A reference is the place where the rule is written down, without spaces, such as
`docs/payments.md`, or, if your agents have a memory store, the id of the memory. Rules named by an epic or a project
apply to everything inside it. An item names only the few rules closest to it and shows them, so that whoever picks it
up can read them first. A single line says how many more it inherits, and from where; `read` of that epic or project
shows them. When a rule changes, `find` with `memory` lists the items that name it.

Every epic needs at least one memory, either its own or one inherited from what it belongs to, because agents working on
different parts of it have to follow the same rules. If you have nothing written down yet, put your ground rules in a
short file in your repository and name that file.

## Tools

| Tool | What it does |
|---|---|
| `next` | Shows the caller's own items across all projects, then what can start in one project, most urgent first |
| `read` | Shows one item in full as it is now, with its history if asked, or the contents of a project |
| `find` | Searches items by meaning and by words, with several questions at once if needed, or lists them by state, kind or memory |
| `add` | Creates an item or a project, and shows existing items it may duplicate |
| `claim` | Takes an item and shows it in full, or gives it back with a note on where it stands |
| `comment` | Adds a comment to an item; whoever holds it, created it or commented on it sees that in `next`, as long as the item isn't finished |
| `change` | Takes a whole text only for an empty field, replaces one passage of a text or comment with `old` and `new`, changes other fields and links, and removes comments |
| `complete` | Finishes an item whose work is done, with the proof |
| `close` | Finishes an item that is not needed, with the reason |

If a new item turns out to be a duplicate, `change` adds anything new to the original, and `close` then closes the
duplicate. Agents learn the details from the server itself, which describes the arguments, what each kind requires and
what the priorities mean, all based on the settings.

## Projects

One server can hold any number of projects. A project is the top level that epics belong to; it isn't an item, so it has
no priority or state. To create one, call `add` with the kind `project` and the project's name as the title.

`next` first shows your claimed items and any replies across all projects. To see what can start in a particular project,
name it in the call's `project` argument or set it once in the client's `Project` header. The argument takes precedence.
If neither names a project and the store holds just one, `next` uses it. If there are several, it asks which one you
mean after showing your own items. If there are none, it tells you how to create one.

With several projects, `find` needs a project except when you search by `memory`. That search covers all projects
unless the call itself names one. The other tools work from the items you give them.

For Claude Code, the header goes into the `.mcp.json` file in the project's folder:

```json
{ "mcpServers": { "pensum": { "type": "http", "url": "http://127.0.0.1:8770/mcp",
    "headers": { "Authorization": "Bearer <token>", "Project": "harbour" } } } }
```

Keep this file out of git, because it contains the token.

For Codex, it goes into `.codex/config.toml` in the project's folder, without the token. Codex reads that file only in
projects you have marked as trusted:

```toml
[mcp_servers.pensum.http_headers]
Project = "harbour"
```

Antigravity has no such file for a single folder, so name the project in the call when you need it.

Items can depend on items in other projects.

## Who is calling

`GET /health` needs no token. It returns `ok` when the server is ready and reveals no store contents.
Every MCP call and caller note needs one of the two tokens or gets a 401. The token in `token.txt` gives a caller full access,
while the one in `read-only-token.txt` allows only `next`, `read` and `find`.

For every change, the server also records who made it: the runner (the program the agent runs in), the model and the
conversation. This is the author of the change. It lets `next` show agents their own items and any replies to them, and
it tells an agent apart from the one that started it. `install.sh` sets all of this up:

- **Codex** sends all three with every call.
- **Antigravity** sends the conversation but not the model, so the author is shown with "model not told".
- **Claude Code** sends only an id for each call, so a hook tells the server just beforehand who is making it. Without
  that hook, the server refuses changes, and `next` shows only what can start, not the agent's own items.
- **Any other client** sends the headers `Pensum-Runner`, `Pensum-Model` and `Pensum-Conversation`. A person sends
  `Pensum-Person` instead.

You can also set `Pensum-Runner` to any text for the first three, for instance to tell apart the machines they run on.

A client that doesn't say who it is, such as a page that shows items to people, can only read. With each item it gets
the history, without the old texts unless it asks for them, and the comments without the names by which `change` removes
them.

## Settings

The built-in settings are in [config/pensum.yaml](config/pensum.yaml), which explains each of them. They define the
kinds of items and their fields, the names of links and states, the priorities, and the gates, which are the checks that
decide what an item must have before the server accepts it or lets it be completed or closed. To change something, write
a settings file of your own and point the environment variable `PENSUM_CONFIG_PATH` at it. Each section in your file
replaces the whole built-in section of the same name, so start from a copy. The server checks all settings at startup,
including against what is already in the store, and if something is wrong it stops and reports the line and the reason.

In the container, your settings file is [deploy/pensum.yaml](deploy/pensum.yaml), which is built into the image. To
change it, edit the file, commit the change and build a new image from that commit.

## Backup, restore and upgrades

A single command backs up the store while everybody keeps working, then starts a server on the copy to check that it
answers. [deploy/README.md](deploy/README.md) covers this, restoring, upgrading, and everything else about running the
server.

## Origin and licence

Pensum started as a fork of an open source project; [NOTICE](NOTICE) credits it and lists the third-party software and
the search model that ship with Pensum. Pensum is licensed under Apache-2.0; see [LICENSE](LICENSE).
