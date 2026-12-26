# Pensum in a container

The scripts run on the Docker host, in Linux, but `install.sh`, which runs where the agents do. No container mounts a
folder of the host.

| File | What it does |
|---|---|
| `build.sh COMMIT` | Fetches that commit from the remote, runs its tests, and builds the image `pensum:<first 12 characters of the commit>` |
| `run.sh IMAGE [VOLUME]` | Starts the container `pensum`, reached at `http://127.0.0.1:8770/mcp` from this machine only |
| `install.sh` | Puts the server, its hook and its skill into every agent on this machine, or takes them out |
| `SKILL.md`, `hooks.json` | The skill, and the hooks for each agent |
| `agents.py` | What `install.sh` runs; it knows no server by itself, so other servers are put in with it too |
| `backup.sh` | Backs up the store while the server works, checks the backup, and keeps the ten newest |
| `verify.sh BACKUP` | Starts a server of its own on a backup and asks it; `backup.sh` calls it |
| `retention.sh` | Deletes the backups beyond the ten newest that passed; `backup.sh` calls it |
| `restore.sh folder\|volume BACKUP VOLUME` | Puts a backup into a new volume |
| `pensum.yaml` | The settings of the server in the container; it becomes part of the image |

| Volume | What it holds |
|---|---|
| `pensum-data`, or the one given to `run.sh` | The store, `pensum.db` |
| `pensum-backups` | One copy of each backup; the other is in the folder `PENSUM_BACKUPS` |

## Start

Write two different secrets into `token.txt` and `read-only-token.txt` in a folder outside any repository, for example
with `openssl rand -hex 32`. Then:

```
sh build.sh <a commit that was pushed, all 40 characters>
PENSUM_CREDENTIALS=<that folder> sh run.sh pensum:<tag>
```

For another image: `docker stop pensum && docker rm pensum`, then `run.sh` with the new one. The store stays in its
volume. When the server is told to stop, it still answers what is under way.

An image with newer tables brings the store to them when it starts. Before that it copies the store into the same volume
as `pensum.tables-<version>.db`, so three times the size of the store has to be free. When something would be lost or
the container is stopped on the way, the store stays as it was. An older image refuses a store with newer tables; to go
back, restore a backup. The copy stays until you remove it.

## Put it into the agents

```
export PENSUM_CREDENTIALS=<the folder with token.txt>
sh install.sh            says what would change in which file, and changes nothing
sh install.sh put        changes it, then makes each agent call the server and says which was answered
sh install.sh out        takes it out again
sh install.sh ask        only makes each agent call
```

It is the same on Windows (in the shell of Git), Linux and macOS, and needs Python 3.11 or newer. It finds each account of
Claude Code (`~/.claude`, `~/.claude-<name>`), Codex and Antigravity, and names those that are not there. Everything else
in their files stays as it is, and a file whose form it doesn't know is left alone with the reason. Said twice it changes
nothing. A file as it was before the first change stays beside it as `<file>.before-pensum`, until `out` has brought it
back.

| Agent | What | Where |
|---|---|---|
| Claude Code, each account | the server | `.claude.json`: `mcpServers.pensum` |
| | its hooks | `settings.json`: `hooks.PreToolUse`, matcher `mcp__pensum__.*`, which tells who calls; and those that start `stores_hook.py` |
| | the program of the hooks | `hooks/stores_hook.py` |
| | the skill | `skills/pensum/SKILL.md` |
| Codex | the server | `~/.codex/config.toml`: `[mcp_servers.pensum]`, and `mcp__pensum` in the list `direct_only_tool_namespaces` |
| Antigravity | the server | `~/.gemini/config/mcp_config.json`: `mcpServers.pensum` |
| both | the skill | `~/.agents/skills/pensum/SKILL.md` |

The token is written into these files, which are the user's own, so nothing has to be set in the environment. When it
changes, say `put` again. Only the user can read a file that holds it (on Windows by the rights of the user's folder).

`SKILL.md` is the skill: every session is told its description, and Codex only its name. `hooks.json` has the hooks for
each agent, by its name: `Claude Code`, `Codex` (goes to `~/.codex/hooks.json`; Codex runs a hook only after the user has
looked at it with `/hooks`, and without that says nothing in `codex exec`) and `Antigravity` (`~/.gemini/config/hooks.json`).
A program that a hook starts lies in `deploy/hooks`, is named `{hooks}/<file>` in `hooks.json`, and is put into the folder
`hooks` beside the agent's settings, before the entry that starts it.
`${NAME}` in `hooks.json` is a variable that `install.sh` gives; the install stops when it is not set.
Without the hook that tells who calls, or when it fails, Claude Code works on; the server then refuses a change, and the
session's record has the cause.

`hooks/stores_hook.py` shows an agent of Claude Code what it has to know now and does not have in view, and is silent
otherwise. It serves Pensum and the memory store tabula; where tabula is not set up, it shows the tasks and says nothing of it.

| When | What it shows |
|---|---|
| after a compaction, also of a subagent | the agent's items and what waits for its answer; what was ruled since the compaction before; the memories its items rest on, those the project names, and those it had looked up most often: a line each, at most 9,000 characters |
| at a message | its items in which somebody else had the last word, each once, and at most three memories that are surely near; five lines in all |
| at an order to an agent, a question to the user, and a command of git, rm, docker or taskkill that changes something | at most three memories that are surely near, together with the result of the act; and once, that an order names no item |
| when a memory was replaced or forgotten | the unfinished items that rest on it |

It keeps nothing: what the agent has in view it reads in the transcript, and the addresses, the tokens and the header
`Project` in the settings of Claude Code, `.mcp.json` of the project first. When a store does not answer in time or answers
wrongly, the agent reads one line with the cause and works on; the cause also goes into `stores_hook.log` in the settings
folder. `python hooks/test_stores_hook.py` tests it.

`ask` names a settings file that cannot be read: Claude Code passes over such a file, and with `claude -p` says so only in
its debug log. After an update of Claude Code the hook still needs `agent_id` in what it is told of a subagent's call;
without it a subagent would pass as main.

When it takes the place of another server, `sh install.sh put <name of that one>` takes the entries of that one out, also
those in the `.mcp.json` of projects that Claude Code knows. A session that is running sees the change when it starts anew.

Other servers are put in by the same `agents.py`: their own `install.sh` takes it from the clone of Pensum that lies
beside theirs (`../pensum`), and their `deploy` has a `SKILL.md` and a `hooks.json` of its own.

## Back up

`PENSUM_BACKUPS=<existing folder> sh backup.sh`, as often as wanted, from whatever runs things at set times on the host.
It ends with `backup: <name> OK`, or fails and deletes nothing. A backup is the whole database in one file,
`pensum-<UTC>.db`, with its checksum beside it.

## Restore

```
PENSUM_BACKUPS=<folder> sh restore.sh folder pensum-<UTC> pensum-restored
```

Then `docker stop pensum && docker rm pensum`, and `run.sh IMAGE pensum-restored`. The old volume stays as it was until
you remove it.
