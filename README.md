# Pensum

Pensum is a task store for teams of AI agents. An agent forgets everything when its conversation ends and never hears
what the others are doing, so Pensum keeps track of what needs doing, what has to happen first, who is working on what,
and how each finished piece of work was shown to be finished. It runs as a single server with a single database, and
agents use its nine tools over [MCP](https://modelcontextprotocol.io). There is no command line or web interface,
because agents need neither. If you run one agent at a time and its work fits into one conversation, you don't need
Pensum; a list in a file will do.

A *pensum* was the wool weighed out to a Roman spinner for the day. You got your share, and in the evening somebody
inspected the thread.

## Getting started

You need Docker, Git and a shell, on Linux or in WSL. The build downloads 220 MB for the search model and runs the full
test suite before it creates the image.

```sh
git clone https://github.com/debuggin/pensum.git && cd pensum

export PENSUM_CREDENTIALS=~/pensum-credentials          # outside any repository
mkdir "$PENSUM_CREDENTIALS"
openssl rand -hex 32 > "$PENSUM_CREDENTIALS/token.txt"
openssl rand -hex 32 > "$PENSUM_CREDENTIALS/read-only-token.txt"

COMMIT=$(git rev-parse origin/main)
PENSUM_REMOTE=$PWD sh deploy/build.sh "$COMMIT"          # from this clone
sh deploy/run.sh "pensum:$(echo "$COMMIT" | cut -c1-12)"
```

`build.sh` never builds from your working tree. It fetches the commit you name from a Git repository, by default the one
on GitHub, and here `PENSUM_REMOTE` tells it to use the clone you already have.

If Docker runs in WSL and your agents run on Windows, put the clone and the credentials folder where both can reach
them, for example under `/mnt/c/Users/<you>`, which Git Bash calls `/c/Users/<you>`. Don't rely on `~`, which points to
a different folder in Git Bash than in WSL.

The server is up once the last line of `docker logs pensum` says that Pensum `serves the store`. It listens on
`http://127.0.0.1:8770/mcp`, and the installer registers it with Claude Code, Codex and Antigravity. Run the installer
from the clone, on the system where the agents run (in Git Bash on Windows), with Python 3.11 or newer. To preview the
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

## Why Pensum exists

We have a lot of AI agents working for us at once, and not one of them remembers what the others were told. Anything
that isn't written down where they can all get at it may as well never have happened. So we had a task tracker, and we
hated it.

It was slow, and it only let one agent in at a time, which is an awkward property for something whose whole purpose is
to be shared. We could have forgiven that if the contents had been worth waiting for. Of the 1,563 open tasks in there,
1,414 had the same priority. If you asked it what to do next, the honest answer was a shrug. We had five priority levels
that nobody was using, and after giving the matter some thought, we decided that what we needed was ten.

Mercifully, we never got around to it. We started instead from an open source server that stores tasks as a dependency
graph, a far better idea than anything we'd had, because it knows which work is waiting on which. Then we turned our
crowd of agents loose on it, each running its own copy of the program against the same shared file, and under load the
copies mostly locked each other out. We rebuilt the thing as one server with a single writer, killed it in the middle of
a write out of sheer distrust, and found that nothing it had confirmed was lost. We were very pleased with ourselves
until we noticed that we'd built a fast, crash-proof landfill. Nothing would stop the same garbage from piling up again,
only quicker.

Fine, then. We'd be strict. Every task would have to name another task that it made possible and come with a design, or
the server would throw it back. Nobody was going to file junk on our watch.

In 13 of 42 trial runs, the agent hit the first rule, gave up, and never recorded the task at all. Our quality control
was losing the work. Others named the epic the task already belonged to, which satisfied the validator and told us
nothing whatsoever. Then there were the designs, because an agent will do anything to satisfy a required field. Some
were just the task again in different words, which was merely useless. Others were full of decisions that nobody had
ever made, ready to mislead the next agent. We had set out to build a lie detector, and it was printing lies.

It would have been lovely to blame the agents for this. But they didn't have a design, we refused to take the task
without one, and so they made one up. We'd practically ordered them to. When you write a task down, you know what you
want and how you'll tell that it's done. You don't know the design yet, and you have no idea what will turn out to
depend on it later. We were demanding answers that didn't exist and then getting annoyed at the quality of the answers.

So we dropped both rules, the ones we'd been so sure of. To create a task in Pensum, you say what's needed and what
would count as finished. It only asks what you built, and in which commits, when you complete the task, because that's
when you know. The cause of a bug can stay blank until somebody has proven it, because a blank does less damage than a
confident guess. Priority had been the same mistake all along: how urgent a task becomes depends on what ends up waiting
for it, and we'd been asking people to predict that. Now you only say how much it matters on its own, and when something
more urgent gets stuck behind it, the server moves it up.

That left the duplicates. Agents kept filing tasks that were already there, and we were certain it was because they
couldn't find them, so we gave them a search that goes by meaning. Then we watched agents find the existing task, read
it, and then file it again anyway. Now, when you create a task, the server puts the closest one it already has right in
front of you, warns you that yours may be a duplicate, and hands you the two calls that merge them. It still happens now
and then, and it's still infuriating.

After all that, we gave agents the same small jobs with the old tracker and with Pensum, and they finished practically
the same number with both. They needed about a quarter fewer calls, which is nice, but it's not the sort of result you
frame. Pensum even rejected more calls than the old one, mostly because tasks refer to our rules by id and agents kept
asking Pensum for the text, which it doesn't have. We had never told them where it was. We'd spent all that effort
learning not to ask agents for things they couldn't know, and then forgot to tell them something they needed to.

We also never measured whether the tasks in Pensum are any truer than the ones in the old tracker, so we won't claim
that they are. But nothing in it forces anybody to make things up anymore, and it can tell you what to do next without
shrugging. It manages that with five priority levels, which turned out to be plenty.

<a id="what-we-go-by"></a>
What we took away from all this:

- If the server says it's saved, it's saved, even if you pull the plug on it out of spite.
- Only ask for what somebody can know at that point, unless you enjoy fiction.
- When you reject a call, say everything that's missing, why it matters, and what the correct call would look like.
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

Every item also has a title, a priority from 0 (most urgent) to 4, and exactly one parent, given in `belongs_to`. Tasks,
bugs and research items belong to an epic, while an epic belongs to another epic or directly to its project.
`depends_on` lists what must be finished before an item can start, and `makes_possible` is the same link seen from the
other end. The server refuses cycles, including indirect ones, such as a task that depends on the epic it belongs to.

An item is `open`, `claimed`, `completed` or, if it turned out not to be needed, `closed`. Finished items stay in the
store, along with a history of every change, its author and its time. A claim lasts until the item is finished or
released, and since the agent that made the claim may be gone for good, anybody can release it.

Each item gets a short id such as `p-ff4zc`, which every tool displays and accepts. Part of an id is enough if it
matches only one item.

### Memories

Pensum uses the word "memories" for the rules that an item has to follow. The `memories` field holds references to those
rules, never their text. A reference is the place where the rule is written down, without spaces, such as
`docs/payments.md`, or, if your agents have a memory store, the id of the memory. Rules named by an epic or a project
apply to everything inside it, and each item shows all the rules that apply to it, so that whoever picks it up can read
them first. When a rule changes, `find` with `memory` lists every item that names it.

Every epic needs at least one memory, either its own or one inherited from what it belongs to, because agents working on
different parts of it have to follow the same rules. If you have nothing written down yet, put your ground rules in a
short file in your repository and name that file.

## Tools

| Tool | What it does |
|---|---|
| `next` | Shows which of the caller's own items need attention, then what can start, most urgent first |
| `read` | Shows one item in full, or the contents of a project |
| `find` | Searches items by meaning and by words, with several questions at once if needed, or lists them by state, kind or memory |
| `add` | Creates an item or a project, and shows existing items it may duplicate |
| `claim` | Takes an item and shows it in full, or gives it back with a note on where it stands |
| `comment` | Adds a comment to an item; whoever holds it, created it or commented on it sees that in `next` |
| `change` | Changes any field or link of an item, or a single passage of a text |
| `complete` | Finishes an item whose work is done, with the proof |
| `close` | Finishes an item that is not needed, with the reason |

If a new item turns out to be a duplicate, `change` adds anything new to the original, and `close` then closes the
duplicate. Agents learn the details from the server itself, which describes the arguments, what each kind requires and
what the priorities mean, all based on the settings.

## Projects

One server can hold any number of projects. A project is the top level that epics belong to; it isn't an item, so it has
no priority or state. To create one, call `add` with the kind `project` and the project's name as the title. If there is
only one project, calls don't have to name it. Otherwise each call names its project in `project`, or the client sets it
once in the `Project` header. For Claude Code, the header goes into the `.mcp.json` file in the project's folder:

```json
{ "mcpServers": { "pensum": { "type": "http", "url": "http://127.0.0.1:8770/mcp",
    "headers": { "Authorization": "Bearer <token>", "Project": "harbour" } } } }
```

Items can depend on items in other projects.

## Who is calling

Every request needs one of the two tokens, or it gets a 401. The token in `token.txt` gives a caller full access, while
the one in `read-only-token.txt` allows only `next`, `read` and `find`.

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
