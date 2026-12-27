# Pensum

Pensum keeps the work of many AI agents in one place: what is to be done, what has to come first, who is on it, and what
shows that it is finished. It is one server with one store. Agents reach it over
[MCP](https://modelcontextprotocol.io) and use nine tools; it has no command line and
no web pages, because agents need neither. If you have one agent at a time, and its work fits into one conversation, you
don't need this; a list in a file will do.

A *pensum* was the wool weighed out to a Roman spinner for the day. You got your share, and in the evening somebody
looked at the thread.

## Start it

You need Docker, Git and a shell, on Linux or in WSL. The build fetches 220 MB for the search model, runs all tests, and
only then makes the image.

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

With Docker in WSL and the agents on Windows, clone and make the folder where both can reach them, for example under
`/mnt/c/Users/<you>`. The shell of Git calls that `/c/Users/<you>`, and `~` is another folder there than in WSL.

It listens on `http://127.0.0.1:8770/mcp`. Now put it into the agents on this machine, Claude Code, Codex and
Antigravity. Run this in the clone, where the agents run, on Windows in the shell of Git. It needs Python 3.11 or newer,
and `show` in place of `put` only says what it would change:

```sh
export PENSUM_CREDENTIALS=<the same folder>
sh deploy/install.sh put
```

Start an agent anew and tell it in plain words what to keep: *"Make a project harbour in pensum, and in it an epic for
selling ferry tickets on our site. The rules for payments are in docs/payments.md. First we have to find out where
visitors give up on the payment page; then it is rebuilt so that they pay in one step."* It makes the epic, and in it a
research item and a task that waits for that one. Any agent that then asks `next` gets this:

```
What can start in harbour, the most urgent first:
P1. Its stage cannot be reached without it:
p-ff4zc research: Where do visitors give up on the payment page?
claim takes one and shows all there is to know about it.
```

`P1` is the priority, and beside it stands what that one means; a stage is a step of your plan.

## How it got here

We run a lot of agents at once. Each one does what it is told, and none of them remembers what the last one was told, so
the work has to be written down where they can all reach it. We had a task store for that. It was made for fewer hands
than we have.

It let one program in at a time. Looking at a single task took about half a second when nobody else was there, and once
it took sixty-six, and we never did find out why. It had 197 commands. It had three places to write a thing down, so you
had to look in all three.

But slow you can live with. What we couldn't live with was that it was wrong. There were 1,563 open tasks in it, and
1,414 of them had the same priority. When that many things are priority three, nothing is. So we looked at five levels
that nobody was using and decided that what we needed was ten.

We never built the ten. We went looking for something better instead, and found an open source server with the right idea
in it: work is a graph, so keep a graph. Before trusting it we had twenty agents write into it for twelve seconds without
a pause. It took 1,145 changes and refused 57,063.

You'd think that settles it. But we had also counted the other thing, and of what it had accepted nothing was missing,
not even when we killed everything in the middle of a write. A store that refuses you is a nuisance. A store that says
yes and then forgets is no store at all. We kept it.

The refusals had one cause. There were twenty copies of the program, one for each agent, all on the same file. Each read
first and wrote a moment later, and by then somebody else had written, so the database said no, and it was right to.
Waiting longer doesn't cure that. One server with one writer does: run that way, the same program took 1,580 changes in
twelve seconds and refused none.

Then we took things out, which is the part of the job nobody puts in for. 41,000 lines of source went down to 4,300, and
what went was right for somebody, only not for us. A worker that said nothing for five minutes lost its tasks, for one.
An agent that says nothing for five minutes is working.

By then we had it in our heads that the database was the slow part. With a hundred thousand items and everybody asking at
once, "what can start?" took seven seconds. So we moved the whole thing to a newer engine that promised to do better, and
there the lists took ten times as long in nearly twice the memory. While that was going on, somebody looked at how we were
asking the old one. We read every unfinished item whole, all forty-one thousand, sorted them, and showed a hundred. We
had also built it with a switch that sent all readers through one lock. Seven seconds became 61 milliseconds. There was
never anything wrong with the database.

So now it was fast and it lost nothing, and it could be exactly as wrong as the one before, only sooner.

### The part we got wrong

There are four moments when a task stops being true: somebody starts on it, whoever had it is gone, the work lands, or
the rule it was built on is replaced. We wanted a store in which that can't pass unnoticed, so we gave it gates, which
are checks that every change has to pass. An item that lacks something is refused, and nothing goes round a gate. One of
them said that every task has to name something it makes possible. It's a graph, and a task that leads nowhere is
probably not worth doing. It sounded very reasonable.

Then we handed it to agents that had never seen it and watched. Of 42 runs that added something, 35 were refused at least
once. Thirteen gave up, and their work was written down nowhere. Six got through by naming the epic the task was in
already, which says nothing and satisfies the rule.

So we had built a gate to keep untrue things out, and it was making them.

We found the same thing once more, now that we knew the smell. Every task had to come with a design. With the smallest
model we got 35 designs. Five were needed. Fifteen said the task over again in other words, and fourteen settled things
that nobody had settled and would have sent the next agent the wrong way. It didn't have a design. We asked for one, so it
gave us one.

That turned the question round. We had been asking what a good task looks like, and we should have asked what somebody
knows at that moment. When you write a task down, you know what is wanted and how you'd see that it's there, so `add`
asks for that. What was built and in which commit you know at the end, so `complete` asks for it, and not before. The
cause of a bug nobody knows until it's shown, so the field stays empty until then, and a suspicion is written down as a
suspicion. The two demands went, and the rest of the gates still refuse without mercy, because now they only ask for
things you have.

### What an agent does anyway

An agent that doesn't find a task makes it a second time. So `find` goes by what a question means and not only by its
words, and of 150 tasks that we had others ask for, the ones that weren't among the first five answers went from 24 to 14.
That should have been the end of the duplicates. In the trial, three runs of eighteen found the task, read it, and made
another one next to it, on purpose.

No search cures that. Now `add` answers with the nearest item there is, says that yours may be the same, and gives the two
calls that leave one of them. That left one item in 25 of 27 runs. The other two were the smallest model again.

And does all this help? As soon as the nine tools stood, we gave the same nineteen small jobs, three times each, to agents
with the old store and to agents with the new one. Both did 54 of 57 right. We were hoping for a better number than the
same number. But the old store took 471 calls for it, 14 of them refused, and the new one took 242 and refused none. It
didn't make an agent any cleverer. It got asked half as often.

### What we go by

- What the server says is saved, is saved. Everything else can be put right later.
- Ask for what is known at that moment, and for nothing else. Demand more and you get an answer, not the truth.
- A refusal names all that is missing, why it matters, and the call that would be right.
- What can be worked out is never asked for and never stored. A thing is as urgent as the most urgent thing that waits for
  it, and the server can add that up by itself.
- Order is for what truly has to wait. We once tried to have each stage of a plan wait for the one before, which looked
  tidy, and the tasks that could start went from 957 to 335.
- If an agent gets it wrong with nothing but the tool's own words in front of it, the tool is wrong.

## Items

An item is one of four kinds, and each kind has fields of its own.

| Kind | What it is | Asked for when it is made | Asked for when it is completed |
|---|---|---|---|
| `epic` | Organises other items, to any depth, and has no work of its own | `purpose`, `memories` | nothing: it completes by itself when all in it is finished and something of it was done |
| `task` | Something to be made or changed | `description`, `acceptance` | `implementation`, `commits` |
| `bug` | Something that is wrong | `symptom` | `defect`, `failing_before`, `passing_after`, `commits` |
| `research` | Something to be found out | `question` | `answer`, `evidence` |

Every item also has a title, a priority from 0, the most urgent, to 4, and one place: work `belongs_to` an epic, and an
epic to another epic or to its project. What must be finished first is said with `depends_on`, and what waits for it
with `makes_possible`, the same link from its other end. Circles are refused, also one that goes through a place and an
order link together, such as a task that waits for the epic it stands in.

An item is `open`, `claimed`, `completed` or, when it is not needed, `closed`. Nothing is ever deleted. A claim doesn't
run out; when an agent is gone for good, anybody can give its item back. Every change stays in the history with its author
and its time.

The store gives each item a short id such as `p-ff4zc`, which everything shows and takes. A part of it does if it fits
only one item.

### Memories

An item names the rules it rests on in `memories`: those of an epic or a project hold for everything in it, and each item
lists all that hold for it. Pensum keeps only their ids. They are made for [Tabula](https://github.com/debuggin/tabula),
a store of memories for agents, and when a memory is replaced there, `find` with `memory` shows every item that rests on
it. Without such a store, name the place where a rule is written down, without spaces, such as `docs/payments.md`.

## Tools

| Tool | What it does |
|---|---|
| `next` | Shows what of the caller's own needs a look, then what can start, the most urgent first |
| `read` | Shows one item whole, or what is in a project |
| `find` | Finds items by what a question means and by its words, several questions at once, or lists them by state, kind or memory |
| `add` | Makes an item or a project, and shows what it may be a duplicate of |
| `claim` | Takes an item and shows it whole, or gives it back with a word on where it stands |
| `comment` | Says something about an item; whoever holds, made or spoke in it sees that with `next` |
| `change` | Changes any field or link of an item, or one passage of a text |
| `complete` | Finishes an item that is done, with what shows it |
| `close` | Finishes an item that is not needed, with the reason |

The server tells every agent the rest itself: the arguments, what each kind needs and what the priorities mean, all taken
from the settings.

## Projects

One server holds any number of projects. A project is made with `add`, with the kind `project` and its name as title.
With only one project nobody has to name it. With several, a call names it in `project`, or the client does it once in
the header `Project`. In Claude Code that goes into the file `.mcp.json` in the folder of the project:

```json
{ "mcpServers": { "pensum": { "type": "http", "url": "http://127.0.0.1:8770/mcp",
    "headers": { "Authorization": "Bearer <token>", "Project": "harbour" } } } }
```

An order link may lead from one project to another.

## Who is calling

There are two tokens. With the first a caller can do everything; with the second it is shown only `next`, `read` and
`find`. Without either, every request gets 401.

A change also needs an author: a runner, which is the program that the agent runs in, a model and a conversation. That
way an answer finds whoever asked, and an agent that another one started is somebody else. `install.sh` sets up all of
it, and nothing has to be set for a single agent:

- **Codex** sends all three with each call.
- **Antigravity** sends the conversation but not the model, so the author says "model not told".
- **Claude Code** sends only a number for each call, and a hook tells the server just before it who makes it. Without that
  hook a change is refused; reading works.
- **Any other client** gives the headers `Pensum-Runner`, `Pensum-Model` and `Pensum-Conversation`. A person gives
  `Pensum-Person` instead.

`Pensum-Runner` can also be set for the three above, when you want to tell apart where they run. It takes any text.

## Settings

Kinds, fields, the names of links and states, priorities and gates all stand in [config/pensum.yaml](config/pensum.yaml),
each with its explanation. That file is built into the program. To change something, name a file of your own in
`PENSUM_CONFIG_PATH`; a section in it replaces the whole section of that name, so copy the section first. The server
checks everything when it starts, also against what is in the store, and stops with the line and the reason when something
is wrong.

In the container the settings are [deploy/pensum.yaml](deploy/pensum.yaml), which becomes part of the image.

## Backup, restore and a new version

One command backs the store up while everybody works, and starts a server on the copy to see that it answers.
[deploy/README.md](deploy/README.md) has that, the way back, and what else there is to running it.

## Origin and licence

[NOTICE](NOTICE) says where Pensum comes from and what is built into it. Apache-2.0, see [LICENSE](LICENSE).
