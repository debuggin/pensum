# Pensum in a container

The scripts run on the Docker host, in Linux, but `install.sh`, which runs where the agents do. No container mounts a
folder of the host.

| File | What it does |
|---|---|
| `build.sh COMMIT` | Fetches that commit from the remote, runs its tests, and builds the image `pensum:<first 12 characters of the commit>` |
| `run.sh IMAGE [VOLUME]` | Starts the container `pensum`, reached at `http://127.0.0.1:8770/mcp` from this machine only |
| `install.sh` | Puts the server into every agent on this machine, or takes it out, and makes each agent call it |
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
sh install.sh            says what would change in which file, and changes nothing
sh install.sh put        changes it, then makes each agent call the server and says which was answered
sh install.sh out        takes it out again
sh install.sh ask        only makes each agent call
```

It needs Python 3.11 or newer and `PENSUM_TOKEN` in the environment, set for good and for all programs of the user
(on Windows `setx PENSUM_TOKEN <secret>`; what is running already does not see it). It finds each account of Claude Code
(`~/.claude`, `~/.claude-<name>`), Codex and Antigravity, and names those that are not there. Everything else in their
files stays as it is, and a file whose form it doesn't know is left alone with the reason. Said twice it changes nothing.
The file as it was before the first change stays beside it as `<file>.before-pensum`.

Other servers are put in by the same `agents.py`: their own `install.sh` takes it from the clone of Pensum that lies
beside theirs (`../pensum`).

| Agent | File | Entry | Token |
|---|---|---|---|
| Claude Code, each account | `.claude.json` | `mcpServers.pensum` | from the environment |
| | `settings.json` | the hook with the matcher `mcp__pensum__.*` | from the environment |
| Codex | `config.toml` | `[mcp_servers.pensum]`, and `mcp__pensum` in the list `direct_only_tool_namespaces` | from the environment |
| Antigravity | `~/.gemini/config/mcp_config.json` | `mcpServers.pensum` | in the file; it takes no variable there |

When it takes the place of another server, `sh install.sh put <name of that one>` takes the entries of that one out, also
those in the `.mcp.json` of projects that Claude Code knows. A session that is running sees the change when it starts anew.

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
