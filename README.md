# Pensum

Pensum is a task store for teams of AI agents. It keeps track of what needs doing, what has to happen first, who is
working on what, and how each finished piece of work was shown to be finished. It is a single server with a single
store, and agents talk to it over [MCP](https://modelcontextprotocol.io) through nine tools. There is no command line
and no web interface, because agents need neither. If you run one agent at a time and its work fits into one
conversation, you don't need Pensum; a list in a file will do.

A *pensum* was the wool weighed out to a Roman spinner for the day. You got your share, and in the evening somebody
looked at the thread.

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

If Docker runs in WSL and your agents run on Windows, put both the clone and the credentials folder where the two sides
can reach them, for example under `/mnt/c/Users/<you>`. Git Bash calls that folder `/c/Users/<you>`. Don't rely on `~`,
which points to a different folder in Git Bash than in WSL.

The server listens on `http://127.0.0.1:8770/mcp`. The next step is to register it with the agents on your machine; the
installer supports Claude Code, Codex and Antigravity. Run it from the clone, on the system where the agents run, and
use Git Bash if that is Windows. It needs Python 3.11 or newer. To see what it would change without changing anything,
use `show` instead of `put`.

```sh
export PENSUM_CREDENTIALS=<the same folder>
sh deploy/install.sh put
```

Restart your agent and tell it in plain words what to keep track of: *"Make a project harbour in pensum, and in it an
epic for selling ferry tickets on our site. The rules for payments are in docs/payments.md. First we have to find out
where visitors give up on the payment page; then it is rebuilt so that they pay in one step."* The agent creates the
epic, and inside it a research item and a task that depends on that research. Any agent that then calls `next` gets
this:

```
What can start in harbour, the most urgent first:
P1. Its stage cannot be reached without it:
p-ff4zc research: Where do visitors give up on the payment page?
claim takes one and shows all there is to know about it.
```

`P1` is the priority, followed by what that priority means. A stage is one step of your plan.

## How it got here

We run a lot of agents at once, and none of them remembers what the others were told, so the work has to be written down
somewhere they can all reach. The task store we had for that was slow and let in only one agent at a time, which we
could have lived with if it hadn't also been wrong. Of its 1,563 open tasks, 1,414 had the same priority, so an agent
that asked what mattered most was told, in effect, everything. We looked at the five priority levels that nobody was
using and concluded that what we needed was ten.

We were spared the ten by an open source server with a better idea, which was to store tasks as a graph. It ran a
separate copy for every agent, all on the same file, and under load the copies mostly locked each other out. We rebuilt
it as one server with one writer, killed it in the middle of a write, and found that nothing it had accepted was
missing. Now we had a store that was fast and reliable, and that could be exactly as wrong as the old one, only sooner.

Naturally, we added rules, and any task that broke one was refused. Every task had to name something that it made
possible, because work that leads nowhere is probably not worth doing, and every task had to come with a design, because
surely somebody had thought about it first. It all sounded very reasonable.

Then we watched agents use it. In 13 of 42 trial runs the agent ran into the first rule, gave up, and never recorded its
task at all. Others got past it by naming the epic their task was already in, which satisfied the rule and told us
nothing. The designs were worse, because they looked like work: some repeated the task in other words, and some settled
questions that nobody had settled, ready to send the next agent the wrong way. The agent didn't have a design, but we
had asked for one, so it gave us one. We had built a gate to keep untrue things out, and it was manufacturing them.

We had been asking too early. Whoever writes a task down knows what is wanted and how to tell when it's done, so that is
what `add` asks for now. What was built, and in which commit, is known at the end, so `complete` asks for it, and the
cause of a bug stays blank until somebody has actually shown it. The same reasoning settled the priorities, with the
usual five levels. An author can say how much it hurts to go without a thing, but not what else will come to depend on
it, so the server works that part out: a task is as urgent as the most urgent work waiting for it.

That still left agents writing the same task twice. We assumed they couldn't find the first one, so we taught `find` to
search by meaning, which was clever and should have been the end of it. In 3 of 18 trial runs the agent found the task,
read it, and created another one next to it. So `add` now shows the nearest existing task, says that the new one may be
a duplicate, and gives the two calls that fold the new one into it. It still happened in 2 of 27 runs, so we can't call
it cured.

To see what all this had bought us, we gave the same small jobs to agents using either store, 104 runs each, in a trial
that was stopped early, so don't lean on the numbers too hard. Agents finished 95 with the old store and 97 with Pensum,
which is no difference at all, though they needed 575 calls instead of 784, about a quarter fewer. Pensum also refused
more of them, mostly because agents asked it for the text of a rule when it keeps only the ids. The texts were in
another store, which we had neither connected nor mentioned, so that one is on us.

### What we go by

- If the server says something is saved, it is saved. Everything else can be put right later.
- Ask only for what is known at that moment. Demand more and you get an answer, not the truth.
- A refusal names everything that is missing, why it matters, and the call that would have been right.
- Never ask anybody for what the server can work out by itself.
- If an agent gets it wrong with nothing but the tool's own words in front of it, the tool is wrong.

## Items

An item is one of four kinds, each with its own fields.

| Kind | What it is | Required when created | Required when completed |
|---|---|---|---|
| `epic` | Groups other items, to any depth, and has no work of its own | `purpose`, `memories` | nothing: it completes by itself once everything in it is finished and at least one item was actually completed |
| `task` | Something to be made or changed | `description`, `acceptance` | `implementation`, `commits` |
| `bug` | Something that is wrong | `symptom` | `defect`, `failing_before`, `passing_after`, `commits` |
| `research` | Something to be found out | `question` | `answer`, `evidence` |

Every item also has a title, a priority from 0 (most urgent) to 4, and exactly one parent, given in `belongs_to`. Tasks,
bugs and research items belong to an epic; an epic belongs to another epic or directly to its project. `depends_on`
lists what must be finished before an item can start, and `makes_possible` is the same link seen from the other end.
Cycles are refused, including those that run through both dependencies and parents, such as a task that depends on the
epic it belongs to.

An item is `open`, `claimed`, `completed` or, if it turned out not to be needed, `closed`. Nothing is ever deleted.
Claims don't expire; if an agent is gone for good, anybody can release its item. Every change is kept in the history
with its author and time.

The store gives each item a short id such as `p-ff4zc`, which every tool displays and accepts. Part of an id is enough
if it matches only one item.

### Memories

In its `memories` field, an item names the rules it is based on. Rules named by an epic or a project apply to everything
inside it, and each item shows all the rules that apply to it. Pensum stores only the ids of these memories. The field
is designed for ids from [Tabula](https://github.com/debuggin/tabula), a memory store for agents: when a memory is
replaced there, `find` with `memory` shows every item that rests on it. If you don't use such a store, name the place
where the rule is written down, without spaces, such as `docs/payments.md`. An epic can't be created without at least
one memory, either its own or one inherited from what it belongs to.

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

Agents learn the rest from the server itself: the arguments, what each kind requires and what the priorities mean, all
taken from the settings.

## Projects

One server can hold any number of projects. To create one, call `add` with the kind `project` and the project's name as
the title. As long as there is only one project, nobody has to name it. Once there are several, a call names its project
in `project`, or the client sets it once in the `Project` header. For Claude Code, that goes into the `.mcp.json` file
in the project's folder:

```json
{ "mcpServers": { "pensum": { "type": "http", "url": "http://127.0.0.1:8770/mcp",
    "headers": { "Authorization": "Bearer <token>", "Project": "harbour" } } } }
```

Items can depend on items in other projects.

## Who is calling

There are two tokens. The first gives a caller full access; a caller with the second sees only `next`, `read` and
`find`. A request with neither gets a 401.

Every change also needs an author, made up of a runner (the program the agent runs in), a model and a conversation. The
author is how `next` knows whose items to show and who is waiting for a reply, and it tells an agent apart from the one
that started it. `install.sh` sets all of this up, with nothing to configure for individual agents:

- **Codex** sends all three with every call.
- **Antigravity** sends the conversation but not the model, so the author is shown with "model not told".
- **Claude Code** sends only an id for each call, so a hook tells the server just beforehand who is making it. Without
  that hook, changes are refused; reading still works.
- **Any other client** sends the headers `Pensum-Runner`, `Pensum-Model` and `Pensum-Conversation`. A person sends
  `Pensum-Person` instead.

You can also set `Pensum-Runner` for the first three, for instance to tell apart the machines they run on. It accepts
any text.

## Settings

Kinds, fields, the names of links and states, priorities and gates are all defined and explained in
[config/pensum.yaml](config/pensum.yaml). That file is compiled into the program. To change something, write a settings
file of your own and point the environment variable `PENSUM_CONFIG_PATH` at it. A section in your file replaces the
whole built-in section of the same name, so start from a copy of that section. The server checks all settings at
startup, including against what is already in the store, and if something is wrong it stops and reports the line and the
reason.

In the container, that file is [deploy/pensum.yaml](deploy/pensum.yaml), which is built into the image. To change the
settings there, edit it, commit the change and build a new image.

## Backup, restore and upgrades

A single command backs up the store while everybody keeps working, then starts a server on the copy to check that it
answers. [deploy/README.md](deploy/README.md) covers backups, restoring them, upgrading, and everything else about
running the server.

## Origin and licence

[NOTICE](NOTICE) says where Pensum comes from and what is built into it. It is licensed under Apache-2.0; see
[LICENSE](LICENSE).
