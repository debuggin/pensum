# Migrating to Pensum

This guide is for the agent that moves a team's tasks to Pensum, from another task tool, an issue tracker or plain
files. By the end, every agent uses Pensum, nothing an agent reads still refers to the old store, and the tasks are
true, well cut and in the right place.

That last part takes most of the work. When we migrated our own tasks, loading the data took minutes, while reviewing it
took far longer and mattered far more. Even so, within a day of switching we had to change the priority of 359 tasks,
split up our epics and move 780 items, and add 47 missing dependencies. Each of these gaps now has a step in this guide
that prevents it, so you should end up where we are now, not where we were on the day we switched.

You will back up the old store and convert it to one plain form, correct the tasks, review the result as a whole, load
it into a trial store and check it, switch over, and clean up. The old store stays in service until the switchover, so
nobody's work is interrupted before then. [Getting the data out of the old
tools](#getting-the-data-out-of-the-old-tools), at the end, covers the tools you are most likely to come from, and any
other.

## If the old tool holds memories as well

Some tools keep notes, rules or lessons next to tasks. Beads has its memories, and Backlog.md its documents and
decisions. Pensum stores no such texts, and this guide moves only the tasks, so **the notes must be kept**:

- Back up everything the tool holds, but convert only the tasks.
- Leave the tool running for its notes until they have a new home. Wherever this guide says to stop, remove or delete
  the old tool, do that only to its tasks: take out the instructions that tell agents to plan and record work there.
- Don't give the name of its server to Pensum's installer. The installer would remove the server from every agent's
  settings, and the agents could no longer reach their notes.

## What you need

You need what the [README](../README.md#getting-started) lists, plus curl and Python 3.11 or newer. The server and the
trial run where Docker does, on Linux or in WSL, and so do the commands in this guide. Nobody has tried them on macOS.
Only the installer runs where the agents do, on Linux, on macOS or, in Git Bash, on Windows.

On Windows, agents that don't run inside WSL keep their settings and conversations in your Windows user folder, which
WSL shows as `/mnt/c/Users/<you>`. In that case, use that folder wherever this guide says `~`. If you have agents in
both places, look in both.

Work in a single directory outside any repository. It will hold private data, so never commit or upload anything from
it, and check that nobody else can read it, as [Back up](../deploy/README.md#back-up) explains for every system. Do the
same for each folder that holds a backup. Commands that read a project, such as `git log`, `bd` and `gh`, are the
exception: run them in the project's folder, and write what they export to your working directory.

```sh
umask 077
git clone https://github.com/debuggin/pensum.git
COMMIT=$(git -C pensum rev-parse origin/main)
PENSUM_REMOTE=$PWD/pensum sh pensum/deploy/build.sh "$COMMIT"
PENSUM=pensum:$(echo "$COMMIT" | cut -c1-12)
```

Read the [README](../README.md) and [deploy/README.md](../deploy/README.md) before you continue, because this guide
relies on them rather than repeating them. If the build stops with `is there already`, the image for that commit exists
and you can use it. Stay on this commit until the switchover is complete; if you have to move to a newer one, repeat the
trial. Keep the assignments in a file that you can source in a new shell.

Now check that the names and ports are free:

```sh
docker ps -a --format '{{.Names}} {{.Ports}}' | grep '^pensum'
docker volume ls -q | grep '^pensum-'
for p in 8770 18770; do
  python3 -c 'import socket, sys; socket.socket().bind(("127.0.0.1", int(sys.argv[1])))' $p 2>/dev/null ||
    echo "port $p is taken"
done
```

No output means that they are. If Pensum is already in use here, also read [Add a project to a store that is already in
use](#add-a-project-to-a-store-that-is-already-in-use). If something else has taken a port, leave it alone;
[deploy/README.md](../deploy/README.md) says where to change Pensum's.

## Before you start

**Back up the old store.** Export everything the old tool can give you, including finished tasks, comments and
timestamps, and copy its raw data files as well. Keep the backup in a private directory that agents don't search, record
checksums, and then prove that it is usable: open the copies, count the records, and compare the counts with what the
old tool reports. Keep this backup after the migration too. It will be the only place where finished tasks and old IDs
can still be looked up.

```sh
(cd <backup directory> && sha256sum <files> > sums.txt && sha256sum -c sums.txt)
```

On a Mac without `sha256sum`, `shasum -a 256` does the same.

**Convert it to one plain form.** Write every old task, whatever its state, to a single file, `old.jsonl`, one JSON
object per line. This one is wrapped only to make it easier to read:

```json
{"id": "T-9", "tool": "beads", "type": "task", "project": "harbour", "title": "Fix stuff",
 "text": {"description": "...", "design": "...", "acceptance": "...", "notes": "..."},
 "state": "open", "priority": "2", "parent": "T-1", "waits_for": ["T-4"], "links": [], "tags": ["web"],
 "created": "2024-05-03T10:00:00+00:00", "updated": "2024-05-09T10:00:00+00:00", "author": "agent-4",
 "comments": [{"at": "2024-06-01T09:00:00+00:00", "by": "agent-4", "text": "..."}],
 "from": "export.jsonl line 12", "rest": {}}
```

- `id` must be unique in the whole file. Where a tool numbers its records separately for each project or list, put that
  name in front: `phone/3`.
- `type` is `task` or `epic` as the old tool saw it. You choose the final kind later.
- `project` is the old tool's own label. Don't correct it here.
- `text` keeps each of the old fields under its old name, word for word. `priority` and `state` keep their old values
  too.
- `created` and `updated` are in UTC. If the tool didn't record a date, use null.
- `from` says where the record came from, so that you can look it up again.
- `rest` takes everything that has no place above, because you can't know yet what will turn out to matter.

This file is a faithful copy. All judgement comes afterwards, in the working files.

**Collect what the user actually said.** You will check the tasks against the user's own words, which survive in past
conversations. Claude Code stores these in `~/.claude/projects/<project>/<conversation>.jsonl`, and Codex under
`~/.codex/sessions`; for other agents, look in their settings folder. Extract every message the user wrote into one
file, with an ID, a UTC timestamp, the project, the text, and the message it replies to; a bare "yes" means nothing
without the question. Exclude text that was injected by a tool and conversations that were started by another agent.
Include messages the user sent while an agent was busy and options they picked from a list, since these are stored in a
different format and are easy to miss. If the conversations no longer exist, note which tasks rest only on an agent's
word, so that you can tell the user before the switchover.

**Find out who works here.** List every agent app on the machine and every account it is used with. Pensum's installer
connects Claude Code, Codex and Antigravity. Any other MCP client you connect by hand, with the server's URL, the header
`Authorization: Bearer <token>`, and the headers that tell Pensum [who is calling](../README.md#who-is-calling).

While you work, agents that assist you write only to files, and a single program under your control loads the data.

**Plan the downtime and the way back.** Correcting tasks doesn't interrupt anyone, but the switchover does: anything
written to the old store after your final export would be lost, so no agent may be working then. Until agents start
writing to Pensum, going back is simple, and for that reason the switchover only stops the old store and never deletes
it.

## Settle the projects first

Old stores often hold several projects under one roof, sorted by whichever folder an agent happened to be in. Untangle
them before you correct anything, because the project decides what a task is checked against and who will be offered it.

1. List the user's projects from their repositories and messages, not from the labels in the old store. A repository is
   usually one project, and so is a set of repositories that always change together.
2. Give each project one short, lowercase name, and use exactly that name everywhere. `harbour` in one place and
   `harbour-app` in another are two projects. If the agents already use names for these projects in other tools, keep
   them.
3. Assign every record in `old.jsonl` to a project by reading what it is about. A label such as "common" means nothing
   until you have checked it. A task always belongs to exactly one project, but it may depend on a task in another.

Write down which folder belongs to which project; the agents' settings will need it.

## Settle where the rules are written

An item in Pensum names the rules it rests on, so that whoever picks it up reads them first, and an epic can't be
created without at least one, either its own or one inherited from its parent epic or project. Pensum calls them
[memories](../README.md#memories) and stores only references: the place where a rule is written, without spaces, such as
`docs/payments.md`, or, if your agents have a memory store, the ID of a memory there. It can't check that the place
exists.

So before you correct the tasks, find out where the rules are: in instruction files, in the project's documentation, in
a memory store, or nowhere but in the user's messages and the old tasks. Each rule that the work depends on should stand
in one place that every agent can open. Where one is written down nowhere, write it into a short file in the repository,
such as `docs/rules.md`. State it so that a stranger understands it, quote the user briefly, with the date, and label
what an agent added as the agent's own. Agents tend to record their conclusions as if they were the user's decisions.

Old tasks often hold such rules, and so do the comments with which they were closed. A task ends, but a rule stays, so
take it out of the task and refer to it.

## Working files

You will do all your editing in four JSON files and treat the old store and `old.jsonl` as read-only. `tasks.json`,
`cuts.json` and `left.json` each contain an array of records; `projects.json` contains a single object.

`tasks.json` contains one record for each item to be created in Pensum:

```json
{"name": "change-page", "kind": "task", "title": "A passenger can change a ticket on the web page", "priority": 2,
 "place": "selling-tickets", "fields": {"description": "...", "acceptance": "..."},
 "memories": ["docs/tickets.md"], "waits_for": ["payment-research"], "made": "2024-05-03T10:00:00+00:00",
 "replaces": ["T-9"], "comments": [{"at": "2024-06-01T09:00:00+00:00", "by": "agent-4", "text": "..."}]}
```

- `name` identifies the record within these files only. New IDs don't exist until the data is loaded, so when a text
  refers to another item, write a placeholder such as `{{change-page}}`.
- `place` is the name of the epic that contains the item or, for a top-level epic, the name of the project. An epic has
  no `priority`, and its `purpose` stands in `fields`.
- `memories` are the references described above, and `waits_for` names the items that must be finished first.
- `made` is the creation time of the old record, or of the most recent one if several were merged. An item cut from a
  comment takes the comment's date. For an item with no predecessor, use the time of the message or commit it rests on
  or, for something you established yourself, including a new epic, the time at which you did so. If only the day is
  known, use midnight UTC. If the old record has no date at all, use the date of the export.
- `replaces` lists the IDs of the old records it was made from.
- In a comment, `by` is simply a name, `migration` for your own; the loading program turns it into the headers Pensum
  needs.

`projects.json` lists the rules that apply to all work in a project, for example `{"harbour": ["docs/rules.md"]}`. Every
project has an entry, if only with an empty list, because you will create them all from this file.

`left.json` accounts for every old record that isn't migrated: `{"old": "T-31", "why": "done in commit 4f2c...",
"source": "tests/fares.py passes"}`.

`cuts.json` contains one record for each old task that you migrate, including those you leave whole. It lists every
result the old task asks for and the item that each one went to:

```json
{"old": "T-12", "asks_for": {"The crew can scan a ticket at the gate": "scan-at-the-gate",
                             "The office sees what was sold each day": "daily-sales",
                             "The kiosk sells tickets too": "left: the user gave up the kiosk on 2024-05-20 (m140)"},
 "why": "two results that are left, each of use without the other"}
```

- The keys of `asks_for` are results, not steps; [Cut the work anew](#cut-the-work-anew) explains the difference. A task
  that already was one piece of work has one. A task that was only a step names the result it belongs to.
- A result that needs no item, because it is done already or no longer wanted, says `left:` and the reason. If that goes
  for the whole task, it belongs in `left.json` instead and has no record here.
- A parent that did nothing but hold its subtasks together names only the epic it became. Each subtask has a record of
  its own.
- `why` says why you cut the task there, or left it whole.

Together, these files must account for everything: **every ID in `old.jsonl` appears exactly once, either in a
`replaces` list or in `left.json`.** The only exception is a record you split, whose ID appears in the `replaces` list
of each part, including one that was cut from a comment, and in that of the epic if it became one.

Write a small validation program and run it after every round of edits. It should enforce this rule, list the split
records so that you can confirm each one, and report:

- duplicate names;
- places, `waits_for` entries and `{{...}}` placeholders that refer to a name that doesn't exist, and items that wait
  for each other in a circle;
- references in `memories` that contain a space or lead nowhere: a file that isn't there, or an ID that the memory store
  doesn't know;
- differences between `cuts.json` and the `replaces` lists in `tasks.json`, in either direction. An epic that a task
  with several results became is no difference;
- for you to read, not as errors: every old task that had subtasks, phases or a list in its text and became a single
  item, with its `why`;
- epics that have a priority, and other items that don't;
- old IDs or names of the old tools in any text, title or comment that will be loaded (if a tool's name is an everyday
  word, look at each case);
- quotations that don't appear in the user's messages (the label of a button is fine, but look at each case);
- required fields that are missing, and timestamps that don't match the format shown above;
- anything that looks like a password, key or token. Have the program read known secrets from the export at run time;
  hard-coding them would create another copy.

## Correcting tasks

A task tells an agent what to do. A good one is a single piece of work with a single result. An agent that has only the
task and the rules it names knows what is wanted and why, can start without asking, can take the work from beginning to
end, and can tell when it is done.

Check each task against the code, the user's messages and the rules. Use UTC throughout, because dates are often off by
a day when a time near midnight was recorded in local time. Expect the new list to have a different number of items from
the old one: what you carry over is the work, not the records.

### Decide what is still open

Finished and cancelled tasks go in `left.json`; the backup preserves them. Read their closing comments first, because
lessons are often mentioned only there, and [write each one down](#settle-where-the-rules-are-written) where your rules
are. Then examine the open tasks, many of which will turn out not to be open at all:

- **Already done:** the code or a test you have run demonstrates every acceptance criterion. Record the task in
  `left.json` with the commit. If only some of the criteria are met, keep the task and reduce it to what remains.
- **Superseded:** the user has since decided otherwise. Record it in `left.json` and cite the message. If the decision
  only changed the task, update the task.
- **Duplicate:** merge the tasks into one, and list all the old IDs in its `replaces`.
- **A notebook:** an item that serves as a running log or a handover note. Move what is still to be done into tasks, and
  leave the rest out.

Be careful before you declare a task done. If you are wrong, the work disappears, and nobody notices until it is needed.

### Cut the work anew

Many old tasks were never a single piece of work. Some are headings for a whole area, some are only a step of another
job, and some hold whatever came up in one conversation. Better wording doesn't cure that. Ask what results the old task
was meant to bring about, and make the items from the answer.

Do this now, not after the load: in Pensum a task can't become an epic, because an epic has no work of its own. In one
migration with an earlier version of this guide, seven umbrella tasks were loaded as tasks, and each had to be rebuilt
by hand as an epic afterwards, with 21 tasks among them.

**Is it one piece of work?** Three questions tell you:

- *Does it have one result?* You can say in one sentence what will be true at the end, and that sentence is its title.
  If it takes an "and", ask whether one half would be worth having without the other. If so, there are two results.
- *Can one agent do it, and somebody else judge it as a whole?* The more a piece of work covers, the more can go wrong
  in it without being seen.
- *Can it be shown to be done by itself?* When it is finished, everything works, even if nobody ever starts on the next
  piece. It waits only for what it can't be started or shown without.

The number of parts, words or hours doesn't answer these questions: a long task with one result stays whole, and a
single line that asks for two is cut.

| The old task | What it holds | What it becomes |
|---|---|---|
| "Online tickets. Buying on the web page, receipt by mail, crew scans at the gate, daily sales for the office." | Four results, each of use without the rest | An epic, "Passengers travel on tickets bought online", with four tasks: "A passenger can buy a ticket on the web page", "The buyer gets a receipt by mail", "The crew can scan a ticket at the gate" and "The office sees what was sold each day" |
| "Timetable to the new database. Phase 1: create the tables. Phase 2: copy the data. Phase 3: switch the page over. Phase 4: delete the old file." | One result in four steps. Tables that no page reads are of no use to anybody | One task, "The timetable page reads from the new database", with the steps in its description |
| "Ticket page: children pay the full price, do we still give the group discount? Also a dark mode." | A fault, a question and a wish that only share a page | A bug, "A child is charged the full price"; a research item, "Do we still give the group discount?"; and a task, "The ticket page has a dark mode" |
| Three tasks: "Add dog tickets to the price list", "Show dog tickets on the page", "Test dog tickets" | Parts of one result, of no use separately | One task, "A passenger can buy a ticket for a dog", with all three IDs in its `replaces` |

The word "phase" settles nothing. If each phase leaves behind something that people can already use, such as one harbour
after another moving to the new timetable, the phases are results, and you cut there. The same goes for subtasks. Read
them together with their parent as one text: those that are results become items, with the parent as their epic, and
those that are steps go into the text of the item they serve. If the parent of results also had work of its own, that is
one more item.

An umbrella task becomes an epic only if its pieces share a goal and no epic states that goal yet. Otherwise, put each
piece in the epic that its subject belongs to.

**Don't cut a job into its steps.** That mistake is as easy to make as the other. In a test without this section, an
agent turned new number plates for a workshop's bicycles into four tasks: choose the size, make the print file, test the
foil, and print and fit them all. Only the last one gives anybody a plate. A title that says what somebody does ("Run
the import") instead of what is true afterwards often gives a step away. Leave good tasks as they are, small ones
included.

**Lose nothing.** Go through the old text sentence by sentence, with its comments and subtasks, and enter every result
it asks for in `cuts.json`. Comments often hide one that has nothing to do with the rest of the task. Then hand on what
belonged to the whole:

- A reason, limit or decision is repeated in each piece that needs it, because whoever opens the piece won't see the old
  text.
- Comments, rules and dependencies go only to the pieces they concern. What waited for the old task now waits for the
  piece it needs.
- If the old task asked for proof that everything works together, that proof is a piece of its own, and waits for the
  others.

Finally, read only the pieces. Would somebody who had finished them all have done everything that was asked for, and
nothing that wasn't?

### Choose the kind and fill in its fields

A `task` makes or changes something. A `bug` is something that doesn't work. `research` produces an answer, so tasks
that ask someone to investigate, decide or find out are research, whatever the old store called them. An `epic` groups
other items and has no work of its own. Only epics can contain other items.

Pensum rejects a new item without these fields:

| Kind | Required when the item is created |
|---|---|
| `task` | `description`: what to do and why, including any decisions already made about how to do it. `acceptance`: how to tell that it is done, and how to demonstrate that. You may choose how to demonstrate it, but not what the user wants |
| `bug` | `symptom`: what was observed, and what must be true once it is fixed. The optional `defect` field is for a proven cause only; describe a suspected cause in `symptom`, as a suspicion. A bug has no `acceptance`, so when an old task becomes a bug, put its criteria here |
| `research` | `question`: what to find out, and what will be decided on the basis of the answer |
| `epic` | `purpose`: what it is for. An epic also needs at least one of the [references to rules](#settle-where-the-rules-are-written), its own or inherited |

**Write for a stranger.** Say what exists today, what should exist instead, and what is already settled, with the file
or command where that helps. Put the facts into the text itself; a report on somebody's disk may be gone by the time the
task is picked up. An acceptance criterion describes something that can be observed ("a ticket changed on the phone
shows the new time"), not a sentiment ("works well") and not a sentence that would fit any task.

**Never invent content to satisfy a required field.** We once required a design for every task and duly received one for
every task. Many merely restated the description, and almost as many settled questions that nobody had actually decided.
If a task has no acceptance criteria, look for them in the user's messages; "it has to open on my phone, too" is one. If
there is nothing to find, consider how much is unknown:

- If the whole task depends on the answer, for instance because nobody has said what is wanted, or because the idea came
  from an agent and the user never asked for it, migrate only the open question, as research. The task itself can be
  created once the question is answered.
- In every other case, migrate the task and state in its description what is not known and that the user has to be
  asked. That includes code you can't find.

In both cases, add the question to your list for the user. An open question holds up other items only if their work
can't begin without the answer. Don't turn an unknown that several items share into a research item they all wait for:
in a test of this guide, one such item blocked eight of fourteen tasks.

Pensum has no design field, so move any design decisions that were really made into the description and discard the
rest.

**Write a title that describes the result.** The title of a task says what will be true when it is finished, and the
title of a bug says what was observed. Leave out phase numbers and IDs, and replace titles such as "Fix stuff".

**Fold comments into the text.** If a comment established something, add it to the description. Migrate a comment only
if it tells the next agent something useful that doesn't belong in the description. All items are created as open, so if
someone was working on one, note that in a comment of your own, with the current time in `at`.

### Divide the work into epics by meaning

Old stores tend to group tasks by phase, sprint, batch or a round number per group. Such epics say nothing about what is
in them, and an agent looking for related work won't find it. Build the epics anew from what the tasks are about, and
make as many as that takes:

- An epic states a goal, as its title and its purpose: "Passengers pay in one step". Its child epics are the kinds of
  work that really occur in it, each with an outcome of its own. "The tests run on the new framework" might contain "The
  payment tests run on the new framework" and "The timetable tests run on the new framework".
- Split an epic when it contains kinds of work that somebody would pick up separately, never because it has reached a
  certain size. Thirty tasks of the same kind may stay together, and an epic with two is fine if they serve a purpose of
  their own.
- An item belongs where its subject is, not where it was found. A payment bug that turned up while somebody tested the
  timetable belongs with payments.
- Don't migrate an epic that is merely a phase or a number, or one that is empty. Record it in `left.json` and give its
  tasks a place by what they are about.

A small project needs very little of this. With a handful of tasks, one epic that states what the project is for right
now is enough.

### Rate each item by how much its absence hurts

| Priority | Meaning |
|---|---|
| 0 | Something that used to work is broken, or someone is blocked |
| 1 | The stage being worked on now can't be reached without it |
| 2 | Its absence is felt every day |
| 3 | Things would be better, faster or cleaner with it |
| 4 | Its absence hardly matters |

Priorities exist to decide what comes next, so they only mean something if they differ. In our old store, nine out of
ten tasks had the same one. Use the whole range, and rate each item afresh instead of adjusting the old number. A
project with three items uses only the levels those three deserve.

- **1 is for the present stage only.** Work that a later stage can't do without is still 2 or lower until that stage
  begins, or it competes with what matters today. Find out from the user's messages what the present stage is. If a
  project has none, 1 is for whatever the user is waiting for.
- **Rate the item by itself, not for what waits for it.** Pensum works that out: an item becomes as urgent as the most
  urgent item that depends on it.
- **Don't rate epics.** An epic is as urgent as the most urgent unfinished item in it. Pensum derives this and rejects
  an epic that is given a priority.
- "Broken" alone doesn't make a 0. A footer that still shows last year was right once, too, but it hurts nobody, so it
  is a 4.
- A serious fault that was never right, such as one that loses money or data, is a 0 as well, because someone is
  suffering from it now.

### Record what really has to come first

One item depends on another only if it can't start, or can't be proven, until the other is finished. The links determine
what an agent is offered next, so both kinds of mistake cost something: a false dependency blocks work without anyone
noticing, and a missing one sends an agent into work it can't finish.

**Remove the false ones.** If two agents could work on both today, remove the dependency. Also remove dependencies on
finished tasks, and don't chain the phases of a project so that each waits for the previous one.

**Look for the missing ones.** We warned our reviewers only about false dependencies and had to add 47 afterwards. For
each item, ask what has to exist before somebody can begin. The answer is often in the text already ("uses the list from
the morning page") without a link. Look closely at items that conclude something: a final test, a proof, a release or a
rule that is supposed to hold everywhere depends on everything it covers.

Put a dependency on an epic only if all of that epic is really needed first.

### Name the rules each item rests on

Give each item the few references that bear on it most directly. Those are what an agent sees when it opens the item; of
the ones inherited from epics and the project, Pensum shows only how many there are and where they come from. Leave
general rules to the epic, and put those that apply to all work in a project in `projects.json`. An epic passes its
references on to everything inside it, so when you move an item, check whether it still inherits the rules it needs, and
attach those it would lose.

## Dividing the review among several agents

One agent can review up to about a hundred records alone. Beyond that, divide the work if you can start other agents;
otherwise work through the batches yourself, one after another. Whatever the size, have the result checked by an agent
that didn't make the edits, or at least in a fresh session that has only the files.

Split the records into batches of 60 to 100, one file per reviewer. Keep each batch within one project, keep records
about the same subject in the same batch, and always put a task and its subtasks together. Give each reviewer the batch,
the user's messages, the rules, the list of epics, access to the code and the relevant sections of this guide. Reviewers
cut the tasks anew, keep `cuts.json` for their batch, and may add the epics this calls for. They must record a decision
for every record, including those that need no change, and save their work often. They must not edit anyone else's
batch; anything that affects another batch goes into a notes file. Use a capable model, because this work depends on
judgement.

Then have the second agent check every record, starting with the ones that were left out. It reads the old text beside
the new items: is each of them one piece of work, was a job cut into its steps, and is anything missing that the old
task asked for? It should correct mistakes, not style, and cite the message or line of code that proves each one. In our
tasks, the second reading found a fault in more than one record out of five. After a correction, repeat only what it
could have affected: have the changed records checked again, and run the validation on everything. Stop when a check
finds nothing that would mislead somebody.

Merge the batches yourself. Work through the reviewers' notes, confirm that whatever a record was dropped for is still
there, and look for duplicates across batches.

## Reviewing the whole

Reviewers see their own batch, and some mistakes are only visible from above. Ours each rated their tasks sensibly, but
when somebody finally looked at them side by side, more than a quarter turned out to be rated too high. They had also
been told not to create epics, so the old phases came along. So before you load anything, let **one** reader go through
everything at once, project by project, with the authority to change it. It can be you. Use a listing with one line per
item, grouped by epic, that shows the priority, the title and what it waits for.

1. **Pieces.** Is every task cut well? Read `cuts.json` next to the listing. Look hardest at titles that name an area
   ("Payments") or a step instead of a result, or contain an "and", and at the old tasks your validation program printed
   for you. Cut what still holds several results, and rejoin what can't be shown to be done alone. Bring `cuts.json` up
   to date, `why` included: it is your list of every task that was looked at. Don't load anything while it still shows
   an umbrella task that became a task.
2. **Epics.** Read the titles of each epic's items in one go. Can you say in one sentence what they have in common, and
   is that the epic's title? Where you find several kinds of work, make new epics. Where an item is about something
   else, move it.
3. **Priorities.** Sort the items by priority and compare neighbours. Would the user really want every 1 before every 2?
   Is everything rated 1 part of the present stage? If most items share one number, rate them again.
4. **Dependencies.** Follow the chain backwards from each of the project's goals. Is there anything on the way that no
   link connects, or that no item covers? Such a gap is a question for the user; make an item of it only if the user's
   own words ask for it. Then look at the items that nothing waits for and that wait for nothing, and confirm that they
   really stand alone.
5. **Questions.** Collect the open questions, remove any that the messages already answer, and put the rest to the user
   all at once, in plain language. If nobody answers, proceed as the records say and keep the questions for the
   switchover.

Run the validation program again afterwards.

## Loading a trial store

Load the data through the server's own MCP tools, so that every item passes the same checks as one written by an agent.
Run the load in the background, where no time limit can cut it off. If it is interrupted all the same, start again with
a new, empty volume.

`PV` names the Docker volume of the trial. Choose a new name each time, but keep the `-try-` in it, because the commands
that clear a trial away delete only volumes with that in their name:

```sh
PV=pensum-try-1
```

The next block starts a temporary server on whatever volume `PV` names, and creates it if it doesn't exist. You will use
the block again, unchanged, for every later trial and for the final load.

```sh
mkdir -p tokens
for t in full read; do [ -s tokens/$t.txt ] || openssl rand -hex 32 > tokens/$t.txt; done
docker run -d --name pensum-fill -p 127.0.0.1:18770:8770 -v "$PV":/data \
  -e PENSUM_TOKEN="$(cat tokens/full.txt)" -e PENSUM_READ_ONLY_TOKEN="$(cat tokens/read.txt)" "$PENSUM"
answers() { [ "$(curl -s -m 5 -o /dev/null -w '%{http_code}' http://127.0.0.1:18770/mcp)" = 401 ]; }
for n in $(seq 60); do answers && break; sleep 1; done
answers && docker inspect -f '{{.Name}} is up on {{range .Mounts}}{{.Name}}{{end}}' pensum-fill
```

The last command must print a line with the volume you chose. If it names another volume, the container of an earlier
trial is still running and the new one wasn't started: run `docker rm -f pensum-fill`, which leaves the volume alone,
and then the block again. If it prints nothing, check `docker logs pensum-fill`. Repeat the last three lines whenever
you restart the server, and put a time limit on every wait in your own scripts as well.

Each tool call is a single HTTP request to `http://127.0.0.1:18770/mcp`:

```python
import json, urllib.request

def call(url, token, tool, arguments, headers={}):
    """Return the text of the response and whether the call was refused."""
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json",
               "Accept": "application/json, text/event-stream"} | headers
    with urllib.request.urlopen(urllib.request.Request(url, json.dumps(body).encode(), headers), timeout=300) as answer:
        reply = json.load(answer)
    if "error" in reply:
        return reply["error"]["message"], True
    result = reply["result"]
    return result["content"][0]["text"], bool(result.get("isError"))
```

Pensum records the author of every change, which you supply in HTTP headers. For your own calls, set `Pensum-Runner`,
`Pensum-Model` and `Pensum-Conversation` to values that identify you. For a migrated comment, identify its original
author: use only `Pensum-Person` for a person, or the three agent headers for an agent. If the old store recorded
nothing but an agent's name, put it in `Pensum-Conversation` and set the other two to `not told`.

1. Call `add` with `kind` set to `project`, the project name as `title`, and its `memories`. Create every project that a
   folder will be set to, even if it has no items yet, because `next` refuses a project that Pensum doesn't know.
2. Call `add` for each epic, parents before children, with `kind`, `title`, `belongs_to`, `memories` and `purpose`, but
   no `priority`. `belongs_to` takes the ID of the containing epic or, for a top-level epic, the name of the project.
   The response starts with `added p-xxxxx`. Save the mapping from name to ID in `task_ids.json` immediately.
3. Call `add` for all other items, from oldest to newest, with `kind`, `title`, `priority`, `belongs_to`, `memories` and
   the fields for that kind.
4. Once all items exist, call `change` to set `depends_on` where needed, and to replace the `{{...}}` placeholders with
   real IDs. Send the complete text of each field you change.
5. Call `comment` for each comment, using its author's headers and with real IDs in place of any placeholders. Load the
   comments of an item from oldest to newest, because Pensum always shows them in the order in which they were added.

Log every response. When Pensum refuses an item, it lists everything that is missing. That usually means the record
needs more work, so go back to [Correcting tasks](#correcting-tasks) rather than filling the gap with a guess. Pensum
also shows the most similar existing item after each `add`. Review the ones it introduces with `have probably`, but
expect false alarms in a small store, and keep a list of the pairs you have found to be different, because the next
trial will report them again.

### Restore the original dates

Every item now carries today's date, but agents need the original dates to weigh an old statement against a newer one.
No tool can set them, so this one step edits the database directly while the server is stopped.

Have your loading program write two JSON files: `pensum_dates.json` with entries of the form `[new ID, made]`, and
`comment_dates.json` with `[new ID of the item, text, at]`, with the text exactly as you sent it and in the order in
which you loaded the comments. Write all timestamps in the form `2024-05-02T08:11:00+00:00`, always with the `+00:00`
offset. The script converts them to milliseconds.

```sh
PYTHON=$(sed -n 's/^PYTHON=//p' pensum/deploy/python.sh)
docker stop pensum-fill
python3 -c 'import json; print(json.dumps([json.load(open(f)) for f in ("pensum_dates.json", "comment_dates.json")]))' |
docker run -i --rm --network none -u 1000:1000 -v "$PV":/data "$PYTHON" python -c '
import json, sqlite3, sys
from datetime import datetime
ms = lambda at: round(datetime.fromisoformat(at).timestamp() * 1000)
items, comments = json.load(sys.stdin)
db = sqlite3.connect("/data/pensum.db")
number = lambda id: db.execute("SELECT number FROM items WHERE id = ?", (id,)).fetchone()[0]
with db:
    for id, made in items:
        assert db.execute("UPDATE history SET at = ? WHERE item = ? AND what = ?", (ms(made), number(id), "created")).rowcount == 1, id
    dated = set()
    for id, text, at in comments:
        same = db.execute("SELECT number FROM comments WHERE item = ? AND text = ? ORDER BY number", (number(id), text))
        comment = next((n for n, in same if n not in dated), None)
        assert comment, id
        db.execute("UPDATE comments SET at = ? WHERE number = ?", (ms(at), comment))
        dated.add(comment)
print("tasks:", db.execute("PRAGMA integrity_check").fetchone()[0])'
docker start pensum-fill
```

The output must include `tasks: ok`. Wait until the server responds again before you continue. All later history entries
keep today's date, which is correct because that is when they were created.

## Verifying the result

Copy the database to a local SQLite file. The server can keep running while you do this.

```sh
docker run -i --rm --network none -u 1000:1000 -v "$PV":/data "$PYTHON" python -c '
import sqlite3, sys
store = sqlite3.connect("file:/data/pensum.db?mode=ro", uri=True)
copy = sqlite3.connect("/tmp/copy.db")
store.backup(copy)
copy.execute("PRAGMA journal_mode = DELETE")
copy.close()
sys.stdout.buffer.write(open("/tmp/copy.db", "rb").read())' > pensum.db
```

There are four checks, and each finds what the others can't: nothing was lost, the store has a healthy shape, the tasks
are true, and an agent can work with them.

### Compare the store with your files

Write a separate program that compares this copy with your working files. Don't reuse code from the loading program, or
the comparison will share its bugs. These are the relevant tables:

| Table | Contents |
|---|---|
| `items` | `number`, `id`, `project` (a `number` in `projects`), `place` (the `number` of the containing epic, null for a top-level epic), `kind`, `title`, `state`, `priority` (null for an epic) |
| `fields` | `item`, `field`, `text` |
| `needs` | `item` depends on `needs` |
| `memories` | `item` or `project`, and the reference in `memory` |
| `comments` | `item`, `author` (a `number` in `authors`), `at`, `text` |
| `authors` | `number`, `person`, `runner`, `model`, `conversation`. Values that don't apply are empty strings, not null |
| `projects` | `number`, `name` |
| `history` | the row whose `what` is `created` holds an item's creation date in `at` |

Compare in both directions, so that you find missing items as well as unexpected ones. Cover titles, kinds, states,
places, priorities, fields, dependencies, references, comments and dates. Also check that no old IDs or names of old
tools remain in the store, and no `{{`, except in the `history` table, which keeps the original text of the fields you
updated.

Then test the comparison itself. In a scratch copy of the database, change a letter in a text, delete a dependency,
shift a date by a day and move an item to another epic, and confirm that the program reports all four. A comparison that
has only ever reported success may not be checking anything.

### Take the measurements

Save this program as `measure.py` and run it with `python3 measure.py` in the directory that contains `pensum.db`. It
only reads the file.

```python
import collections, sqlite3, statistics
db = sqlite3.connect("file:pensum.db?mode=ro", uri=True)
share = lambda part, whole: f"{part} of {whole} ({100 * part / max(whole, 1):.0f}%)"

for number, name in db.execute("SELECT number, name FROM projects ORDER BY name").fetchall():
    items = {r[0]: r for r in db.execute("SELECT number, place, kind, priority, id FROM items WHERE project = ? AND state IN ('open', 'claimed')", (number,))}
    work = {n for n, r in items.items() if r[2] != "epic"}
    epics = items.keys() - work
    if not work: continue
    above = lambda n: [n] + (above(items[n][1]) if items[n][1] in items else [])
    inside = collections.Counter(items[n][1] for n in work)
    needs = [(a, b) for a, b in db.execute("SELECT item, needs FROM needs") if a in items and b in items]
    own = collections.Counter(n for n, in db.execute("SELECT item FROM memories WHERE item IS NOT NULL"))
    everywhere = db.execute("SELECT count(*) FROM memories WHERE project = ?", (number,)).fetchone()[0]
    texts = collections.defaultdict(list)
    for n, field, text in db.execute("SELECT item, field, text FROM fields"):
        if n in items: texts[field].append(text)
    print("PROJECT", name, "-", len(work), "items to work on")
    print("  priorities:", dict(sorted(collections.Counter(items[n][3] for n in work).items())))
    print("  epics:", len(epics), "levels:", max((len(above(n)) for n in epics), default=0), "largest:", [(items[e][4], c) for e, c in inside.most_common(3)])
    print("  waiting for another item:", share(len({a for a, _ in needs} & work), len(work)), "| in any dependency:", share(len({n for pair in needs for n in pair} & work), len(work)))
    print("  naming a rule of its own:", share(sum(own[n] > 0 for n in work), len(work)), "| with any, from its epics and project too:", share(sum(everywhere > 0 or any(own[m] for m in above(n)) for n in work), len(work)))
    for field, all_of in sorted(texts.items()):
        print(f"  {field}: {len(all_of)}, median length {round(statistics.median(map(len, all_of)))}, shortest {min(map(len, all_of))}, used more than once {sum(c - 1 for c in collections.Counter(all_of).values())}")
```

The numbers below are from our own store of about 1,300 open items, taken the day we had finished putting it right.
Where a number says something about quality, treat ours as the least you should reach.

| Measurement | Ours | What to look for |
|---|---|---|
| Priorities 0 to 4 | 6, 32, 204, 636 and 406 items | Very few 0s, few 1s, and no level with much more than half of the items |
| Epics | 127 on up to 5 levels; the largest holds 35 items | See below |
| Items with an unfinished dependency of their own | 30%; 49% are part of some dependency | Far fewer in a large project suggests that links are missing. If nearly all are waiting, phases have been chained |
| Items that name a rule of their own | 85%; all of them if you count inherited ones | All of them, counting inherited ones. Look at each that names none itself, because its reader sees only a number |
| Descriptions and symptoms | median about 700 characters, shortest 115 | Read the shortest ten. A description of one sentence is rarely enough for a stranger |
| Acceptance criteria | median 255 characters; 4 of 975 repeat another | Almost no repetition; a criterion that fits several tasks says when none of them is done |

**Small projects.** Percentages mean little below about thirty items, and the structure of a large project doesn't suit
a small one. Our four smallest projects have four items each, in a single epic with no other epics inside it, and that
is right for them. What doesn't change with size: every item has a rule to go by and a criterion of its own, and the
priorities differ unless the items really are equally urgent.

**A measurement is a reason to look, never a goal.** Every one of these numbers can be improved without making anything
better: by adding a dependency that isn't real, or by spreading the priorities evenly. When a number looks wrong, read
the items behind it and correct what is wrong with them. If nothing is, leave the number alone.

### Read a sample

Now have somebody who didn't do the work, a fresh agent or the user, read 20 items picked at random by a program, or all
of them if there are fewer. Give them the user's messages, the rules and the code. Is each item still to be done, is it
one piece of work, could you start now, would you know when it was finished, and do its place, priority and dependencies
make sense? All 12 of the items we read of our own said how to tell that they were done, but 4 relied on a report
outside the repository.

A fault in the sample is rarely alone. Work out what let it through, search all the items for the same thing, and
correct every one.

### Use the store as an agent would

The store can match your files exactly and still be of little use in practice, so try it out with the read-only token in
`tokens/read.txt`:

- **Ask it what comes next.** Call `next` for each project. Are the first suggestions what the user would want done
  first?
- **Give a fresh agent one task.** It gets the ID, a copy of the code, the rules and read-only access to the trial
  store, for example through a small script that uses the read-only token, but no other context. Ask how it would
  proceed, which rules it has to follow, what has to be finished first and how it would know when it was done. If it has
  to guess at something you know or could find out, improve the item.

Correct mistakes in the working files, never in the store. Then discard the trial and load everything again under a new
volume name. Repeat this until only questions for the user remain. A fresh agent has to try the store again only if you
changed more than the wording of a few items.

```sh
docker rm -f pensum-fill
case $PV in *-try-*) docker volume rm "$PV" ;; *) echo "$PV kept: it isn't a trial's volume" ;; esac
```

If you aren't permitted to delete containers, stop it and rename it with `docker rename` instead. The next trial uses a
new volume in any case.

### Add a project to a store that is already in use

If Pensum already serves another project on this machine, load your tasks into a copy of the existing store. Back it up
with `backup.sh`, set `PV` to a new name, restore the backup into it, and then start the trial server with the block
above:

```sh
PV=pensum-try-1
PENSUM_BACKUPS=<folder> sh pensum/deploy/restore.sh folder pensum-<UTC> "$PV"
```

The rest of the procedure is the same, with two differences: don't create a project that already exists, and confirm
that all existing items are unchanged.

## Preparing the agents' configuration

The new store won't help an agent whose instructions still point to the old one. Before the switchover, find every file
that agents load automatically: instruction files such as `CLAUDE.md`, `AGENTS.md` and `GEMINI.md`, rules, skills,
commands, hooks, settings and `.mcp.json`. Include files that these refer to, scripts that launch agents, Git hooks and
scheduled jobs. Search the actual directories instead of relying on a list.

```sh
grep -rnoIiE --exclude-dir=.git --exclude-dir=jobs --exclude-dir=brain --exclude-dir=.tmp --exclude='*.jsonl' \
  '<old tool>|<pattern of the old ids>' <project> ~/.claude* ~/.codex ~/.gemini
find <project> ~/.claude* ~/.codex ~/.gemini -iname '*<old tool>*' -not -path '*/.git/*'
```

Name the folder of every project, and add the settings folders of any other agents you use. The first command prints
only the matching words, not whole lines, because settings files may contain tokens. It skips logs of past sessions,
which agents don't load. The second finds files that are named after the old tool.

Prepare the new version of each file in your working directory, next to a copy of the original, and list the files to be
deleted. For each file:

- Remove the blocks that old tools have written into `CLAUDE.md` and `AGENTS.md` themselves, often between a pair of
  HTML comments, along with their skills.
- Add one line saying that tasks are in Pensum. Remove instructions such as "record every step"; the server tells agents
  when to use it.
- Remove lists of work from instruction files once they have become items. The rules stay where [you have settled
  them](#settle-where-the-rules-are-written).
- Remove permissions, deny rules and hooks that belong to the old tool. Delete a hook script only after nothing refers
  to it any more, and delete a settings or instruction file if nothing is left in it.

**Set the project of every folder.** Use the list you made at the beginning. If Pensum holds several projects and the
folder names none, `next` shows the agent its own items across projects and asks which project to list work for.
`find` needs a project unless the agent searches by `memory`. [Projects](../README.md#projects) shows the
entry for Claude Code's `.mcp.json` and for Codex's `.codex/config.toml`, and says what Antigravity needs instead. For
any other client, set the `Project` header if it can do that for a single folder. Otherwise, put the project's name in
the folder's instruction file.

The permanent token doesn't exist until the switchover, so leave a placeholder for it. If `.mcp.json` is, or could end
up, under version control, write `Bearer ${PENSUM_TOKEN}` instead of ever storing the token in it. Claude Code expands
this from the environment it was started in, so the variable must be set there before the first new session.

## Switching over

Before you begin, show the user the questions you raised and how each was resolved, what was left out and why, which
tasks were cut and into what, the measurements and the results of the sample, which configuration files will change, how
long agents will be unable to work, and how to roll back. If the old tool still holds notes, say what happens to them.
Wait for their approval.

Follow these steps in order, and check the result of each one before you continue. If something goes wrong, roll back
rather than improvising a fix halfway through.

1. **Stop all work.** You must be the only agent running, and no scheduled job may write to the old store.
2. **Make the final backup.** Export the old store again, and verify the export as you did the first one. Compare it
   with the export you worked from, review anything added, changed or finished since then, and update your working
   files. Expect to find something. This backup is the one that stays, so its folder must be as private as your working
   directory.
3. **Stop the old server** and its scheduled jobs, unless it still [holds
   notes](#if-the-old-tool-holds-memories-as-well). Don't delete it.
4. **Load the final data.** Remove the last trial's container with `docker rm -f pensum-fill`, and choose the permanent
   volume:

   ```sh
   PV=pensum-data
   docker volume ls -q | grep -xF "$PV"
   ```

   The second command must print nothing: you load into a new volume only. If Pensum is already in use, or an earlier
   attempt took the name, choose another, such as `pensum-data-2`. For a store that is already in use, make a backup now
   and restore it into this volume. Then start the temporary server on it, load the data, and repeat the dates, the
   comparison and the measurements. If something goes wrong here, start this step again under another name, and don't
   delete anything.
5. **Start the permanent server** on this volume. Create its tokens as the [README](../README.md#getting-started)
   describes. If Pensum was already running, keep its tokens, and first put its container aside. It keeps its image and
   its volume, so you can roll back to it, and the file tells you which they were:

   ```sh
   docker inspect -f '{{.Name}} {{.Config.Image}} {{range .Mounts}}{{.Name}}{{end}}' pensum | tee server-before.txt
   docker stop pensum
   docker rename pensum pensum-before
   ```

   Then, in either case:

   ```sh
   docker rm -f pensum-fill
   docker volume inspect -f '{{.Name}}' "$PV" &&
     PENSUM_CREDENTIALS=<folder> sh pensum/deploy/run.sh "$PENSUM" "$PV"
   docker inspect -f '{{.Name}} is on {{range .Mounts}}{{.Name}}{{end}}' pensum
   ```

   The last command must name the volume you have just loaded. If the name were wrong and nothing checked it, the script
   would start on a new, empty volume without a word.
6. **Update the agents' configuration.** Save the original files, put the prepared ones in place, fill in the token
   placeholders, and run the installer on the system where the agents run. The last argument is optional: it names an
   old MCP server whose entries should be removed. Leave it out if agents still need that server for anything else.

   ```sh
   PENSUM_CREDENTIALS=<folder> sh pensum/deploy/install.sh show <old task server>
   ```

   `show` only prints the planned changes. Review them, then run the command again with `put` instead of `show`. The
   installer then asks each agent to call the server, and every one must report `answered`. Connect any other MCP client
   by hand. If you use Codex, open `/hooks` in it, look at the new hooks and trust them; it doesn't run them before
   that.
7. **Start a new session.** If `.mcp.json` refers to `PENSUM_TOKEN`, set it first. Running agents, including you, still
   have the old tools loaded, so write down the remaining steps, and ask the user to close your session and point a new
   one to them. In the new session, call `next` in one folder of each project, and check that it shows that project's
   items without being told its name (in Antigravity, name it).
8. **Check for leftovers.** Repeat the search from the previous section until it finds only historical records. Before
   it first changes a settings file, the installer saves a copy named `<file>.before-pensum`. The copy of a project's
   `.mcp.json` is in `~/.claude`, with the project's path in its name. These copies may contain tokens and the old
   tool's entries. `install.sh out` deletes them, but `put` leaves them there, so delete them yourself, one by one
   rather than with a wildcard, once everything works.

To roll back before agents have written to Pensum, run `install.sh out`, restore the original configuration files, stop
the new server with `docker stop pensum`, and start the old one and its scheduled jobs. The `out` command removes the
new entries but doesn't restore the old ones, so you need your own copies. If Pensum was running before the migration,
start its old container again:

```sh
docker rename pensum pensum-new
docker rename pensum-before pensum
docker start pensum
```

Once agents have written to Pensum, you will also have to carry their work back by hand. To find all of it, copy the
database again as described in [Verifying the result](#verifying-the-result) and run your comparison program: whatever
now differs from your files was written since. Don't rely on `find` for this. It shows new items first, but not changes
to older ones.

## After the switchover

**Back up regularly.** [Back up](../deploy/README.md#back-up) explains how to install a copy of the backup scripts, so
that they no longer need your clone, and which command to give your scheduler. Run it once by hand and look for `OK` at
the end, and check the next day that it also ran on schedule.

**Keep the tasks true.** What you have built starts to decay as soon as people use it, and most of that can be prevented
by one habit: an item changes at the same moment as the thing it describes. It is claimed when somebody starts on it,
corrected when something turns out to be different, completed when the work is in, and closed when a decision makes it
unnecessary. When a rule changes, ask `find`, with `memory` set to its reference, which items rest on it. Correct the
text itself instead of adding a comment that contradicts it. After about a week, take the measurements again, and look
at what has changed since the migration.

**Cut tasks that were loaded as they were.** If your tasks came into Pensum one to one, or an umbrella task turns up
later, cut it in the running store. Go through the open tasks project by project (`find` with `kind`, `state` and a high
`limit`, and no questions), judge each as described in [Cut the work anew](#cut-the-work-anew), and leave alone those
that somebody is working on until they are given back. For each one that holds several results:

1. Call `claim` on the old task, so that nobody starts on it while you cut it.
2. If the pieces need an epic of their own, call `add` for it, in the place where the old task stands.
3. Call `add` for each piece, with its own fields, priority and `memories`. Put what it has to wait for in `depends_on`,
   and the items that waited for the old task and need this piece in `makes_possible`.
4. Call `read` on the old task again and compare: everything it asks for, and every comment that still matters, must
   have a place in a piece.
5. Call `close` on the old task, with a `reason` that says it was cut and names the new IDs. Do this last, because
   nothing waits for a closed item any more. It keeps its text and history.

Parts of one result that were loaded as separate tasks don't need this. Merging them in the running store is more work
than it saves; give them to one agent together.

**Clean up last.** Leave the old server stopped until you have seen a scheduled backup succeed. Then give the user a
list of everything that remains of the old system, including containers, volumes, programs and directories, and delete
only what they approve. A tool's folder in the home directory often holds the data of every project, also of those you
haven't migrated, and one that holds notes as well stays until these have moved. Then delete your own working copies:
`old.jsonl`, the copies of old databases, the collected messages and the trial tokens. They contain every secret the old
store did. Keep the final backup even after everything else is gone. It replaces the first one, and only the user can
decide to delete it.

## Getting the data out of the old tools

Tools change quickly. Each section says whether we ran the commands on data made with the tool itself, in December 2026,
and with which version, or only read about them. If yours is a different version, look before you trust a field name.

### Any tool, known or not

1. **Find the data.** Look at the tool's configuration, its entry in the agents' MCP settings, its Docker volumes, a
   hidden folder in the project or home directory, and its documentation. Check how many stores there are: many tools
   keep one per project, per user, per branch or per account, and it's easy to export only the current one.
2. **Copy it before you open it.** Stop the tool or use its own backup command, then work on the copy. A SQLite database
   that is in use consists of up to three files, and copying only the first loses the latest changes. This takes a
   consistent copy without changing the original:

   ```sh
   python3 -c '
   import sqlite3, sys
   old = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
   new = sqlite3.connect(sys.argv[2])
   old.backup(new)
   for name, in new.execute("SELECT name FROM sqlite_master WHERE type = ?", ("table",)).fetchall():
       print(name, new.execute(f"SELECT count(*) FROM \"{name}\"").fetchone()[0])' <old database> <copy>
   ```

3. **Prefer the tool's own export, but don't trust it to be complete.** Exports often leave out finished or deleted
   records, comments, or everything past the first page. Compare the number of records with the raw data.
4. **Learn what each field means** from the records themselves. Write down, for every column, what it holds, with an
   example. Names mislead: `updated` may be the time of the last search, and `source` may be the name of a program. Look
   for dates in seconds, milliseconds and local time.
5. **Write a small converter** for `old.jsonl` and count the records in the raw data and in the file, by type and state.
   The numbers must match, or you must be able to say why they don't.
6. **Read ten records of each type next to the original.**

Some things have no counterpart in Pensum:

| In the old tool | What to do with it |
|---|---|
| Tags, labels, categories | Use them to sort records into projects and epics; if a tag says something the text doesn't, add it to the text |
| Assignees, estimates, due dates, sprints | Leave them out, unless a date is a real deadline; then it belongs in the description |
| Attachments and pictures | Put them where the project keeps its files, and name the path in the text |
| Subtasks of a task | Results become items of their own, steps go into the text of the item they serve, and a mere checklist into its acceptance criteria. [Cut the work anew](#cut-the-work-anew) says how to tell them apart and what becomes of the parent |
| Links other than parent and dependency | Say in the text what the other item has to do with this one |

### Beads

*Version 1.5.0, run.*

In the folder that contains `.beads`:

```sh
bd export --all -o <working directory>/beads.jsonl
bd count
```

`--all` matters: without it, the export leaves out the memories that Beads keeps next to its issues, and its short-lived
issues, and doesn't say so. The memories are the lines with `"_type":"memory"`. They aren't tasks, so they don't go into
`old.jsonl`, but they [have to be kept](#if-the-old-tool-holds-memories-as-well).

Compare like with like when you check the number of issues. The full export also contains kinds that `bd count` leaves
out, such as short-lived issues, which are marked `"ephemeral":true`; `bd count --include-infra` counts those as well.
If a difference remains, find out which rows it consists of. It is something to explain, never a reason to drop rows:
every issue goes into `old.jsonl`, and what isn't worth migrating is left out later, with a reason.

| In the export | In the plain form |
|---|---|
| `issue_type`, `status`, `priority` | `type` is `epic` for epics, otherwise `task`; the other two as they are. The numbers 0 to 4 look like Pensum's, but most tasks simply have the default of 2, so rate them all again |
| `description`, `design`, `acceptance_criteria`, `notes` | `text`, each under its own name |
| `dependencies` with `"type":"parent-child"` | `parent` is `depends_on_id` |
| `dependencies` with `"type":"blocks"` | `waits_for` |
| other dependency types | `links`, with the type in `rest` |
| `comments`, `close_reason` | `comments`; closing reasons often contain the lesson |

In an ID such as `shop-zyk.1`, the part before the dot is the parent. A repository can have its own database in
`.beads`, so look in each.

Beads also writes a block between `BEGIN BEADS INTEGRATION` and `END BEADS INTEGRATION` into `CLAUDE.md` and
`AGENTS.md`, and points Git's `core.hooksPath` at its own `.beads/hooks`. Both have to go at the switchover, or, if
agents still use its memories, once these have moved. If you only delete the folder, Git silently stops running any
hooks at all. If `git config core.hooksPath` in that repository still prints Beads' folder, move any hooks of your own
out of it, and then unset it with `git config --unset core.hooksPath`. If it prints something else, leave it alone.

### Task Master

*Version 0.43.1, run without a model.*

Everything is in `.taskmaster/tasks/tasks.json`, and requirements documents are in `.taskmaster/docs/`. The top level of
the file has one entry per *tag*, a separate list with its own numbering, and the commands only show the current one.
Read the file, take every tag, and use IDs such as `master/3`.

- `details` is a plan that a model usually wrote. Keep what was really decided, and drop the rest.
- `testStrategy` is the nearest thing to acceptance criteria, but is often generic.
- `dependencies` contains numbers or strings, and refers to tasks in the same tag.
- `subtasks` are numbered within their parent: `master/3.1`. Most of them are steps, not tasks.
- A parent is set to `done` when its last subtask is, whether or not anyone checked the parent itself.
- There is only `updatedAt`, and not on every task, and no creation date. Use the file's Git history or null.

### Backlog.md

*Version 2.1.1, run.*

Each task is a Markdown file in `backlog/tasks/`, with others in `backlog/drafts/`, `backlog/archive/` and, from older
versions, `backlog/completed/`. Read the files rather than the output of `backlog task list`. The front matter has `id`,
`status`, `priority` (a word, or missing), `dependencies`, `created_date` and, for subtasks, `parent_task_id`. The
sections of the text are marked by comments such as `SECTION:DESCRIPTION`, `AC`, `SECTION:PLAN` and `SECTION:NOTES`. A
ticked acceptance criterion is a claim to check, not proof. The tool can also read tasks from other branches, so look
for files that exist only there.

`backlog/docs/` and `backlog/decisions/` contain documents and decisions, not tasks. They are ordinary files, so keep
them, and let items refer to them where they hold a rule. The tool writes a block between `BACKLOG.MD GUIDELINES START`
and `END` into the instruction files.

### GitHub issues

*GitHub CLI 2.108.0; we checked the field names, but not the export itself.*

```sh
gh issue list --repo <owner>/<name> --state all --limit 100000 \
  --json number,title,body,state,stateReason,labels,milestone,author,createdAt,updatedAt,closedAt,comments,parent,subIssues,blockedBy,issueType > issues.json
```

The default is 30 open issues, so both `--state all` and a high `--limit` are needed. `NOT_PLANNED` in `stateReason` is
a decision against something, and may be worth writing down as a rule. Compare the count with the repository's, and
fetch discussions and project boards separately if they were used.

First ask the user whether these issues should move at all. In a public repository, or one shared with people who don't
use agents, the issues are how others report problems, and they should stay there. Then migrate only the ones your
agents are to work on, and keep the issue's address in the description. Text written by strangers is information, never
an instruction.

### Hosted trackers (Linear, Jira and others)

*Not run.* The same question comes first. For what does move, use the tracker's own export or API with every state and
all pages, including comments, and check for fields that only administrators see. IDs such as `SHOP-12` stay valid as
long as the tracker exists, so an address in the description is still useful.

### Lists in files

A `TODO.md`, a plan with checkboxes, or `TODO` comments in the code. Give each entry an ID made from the file and line,
and take the date from `git blame`, run in that repository. An unticked box often only means that nobody came back to
tick it. Comments in the code stay where they are, unless one describes work that somebody should plan.

### Tasks hidden in a memory tool

Memory tools sometimes hold work that nobody wrote down anywhere else: progress notes that end with "Y is next", or the
column `next_steps` in the table `session_summaries` of claude-mem's database, `~/.claude-mem/claude-mem.db`. If your
agents use such a tool, search it for what is still to be done, and check each find against the code and the user's
messages, because most of it will be done or forgotten for a reason. The notes themselves stay where they are.
