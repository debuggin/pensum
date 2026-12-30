# Running Pensum

Pensum runs as a single container. The scripts in this folder build it, start it, connect your agents to it and back it
up. Run them on the Docker host, on Linux or in WSL, except for `install.sh`, which has to run where the agents do. No
container mounts a folder of the host: scripts are piped in, and backups are piped out.

| Script | What it does |
|---|---|
| `build.sh COMMIT` | Builds the image `pensum:<first 12 characters of the commit>` |
| `run.sh IMAGE [VOLUME]` | Starts the container `pensum` on `http://127.0.0.1:8770/mcp`, reachable from this machine only |
| `install.sh show\|put\|out\|ask` | Adds the server and its hooks to every agent on this machine, or removes them |
| `backup.sh` | Backs up the store while the server is running, tests the backup, and keeps the ten newest |
| `restore.sh folder\|volume BACKUP VOLUME` | Restores a backup into a new volume |

The other files are helpers that these scripts call.

| Environment variable | Used by | What it names |
|---|---|---|
| `PENSUM_CREDENTIALS` | `run.sh`, `install.sh` | The folder with `token.txt` and `read-only-token.txt`; keep it outside any repository |
| `PENSUM_BACKUPS` | `backup.sh`, `restore.sh folder` | An existing folder for the copies of the backups |
| `PENSUM_REMOTE` | `build.sh` | Another repository to fetch the commit from, such as the absolute path of a clone; the default is `https://github.com/debuggin/pensum.git` |

`run.sh` and `install.sh` need the same credentials folder. If you run one in WSL and the other in Git Bash on Windows,
note that `~` is a different folder in each, and that `/mnt/c/Users/<you>` in WSL is `/c/Users/<you>` in Git Bash.

`run.sh` hands the tokens to the container as environment variables, so anybody who may use Docker on this machine can
read them with `docker inspect`. A file in the container would be no safer from them, because they can read that as
well. Let only people use Docker here who may also see and change the store.

| Volume | What it holds |
|---|---|
| `pensum-data`, or the one given to `run.sh` | The store, `pensum.db` |
| `pensum-backups` | One copy of each backup; the other is in `PENSUM_BACKUPS` |

The container name `pensum`, the port 8770 and the volume `pensum-backups` are fixed; there is no setting for them. If
something else is already using the port, change it in two files of your clone: in `run.sh`, the first 8770 after `-p`,
and in `install.sh`, the one in the URL. The second number in `run.sh` is the port inside the container and stays as it
is. If you have written an `.mcp.json` of your own, change the port there too.

## Build and start

`build.sh` takes the full 40-character hash of a commit and fetches that commit from the remote, using this machine's
Git credentials. To build from a local clone instead, give its absolute path:
`PENSUM_REMOTE=<folder> sh build.sh <commit>`. The tests run first, and the image is built only if they pass. An
existing tag is never rebuilt, so a tag always refers to the same program.

The image holds only what the server needs to run, so there is no Python and no SQLite shell in it. To look into the
store yourself, [back it up](#back-up) and open the backup, which is an ordinary SQLite database, with any SQLite
program. That way you never touch the file the server is working with.

The two tokens can be any two different secrets; the [main README](../README.md#getting-started) shows how to generate
them and start the server for the first time. `run.sh` waits for Docker to report `healthy`. Docker asks `/health`
inside the container and allows ten minutes for startup. A failed check changes the status without restarting the server.
If startup fails, the server gives the check time to record which component failed before exiting.
See `docker logs pensum` for details. A successful start logs
`Pensum <version> serves the store /data/pensum.db on http://0.0.0.0:8770/mcp`. That is the address inside the
container.

To switch to another version, build its image, look up which volume the store is in, and then start the new image on that
same volume:

```sh
docker inspect -f '{{range .Mounts}}{{.Name}}{{end}}' pensum        # prints the volume
docker stop pensum && docker rm pensum
sh run.sh pensum:<tag> <volume>
```

Without a volume, `run.sh` takes `pensum-data`. If you have ever restored a backup, that is the old store.

The store stays in its volume, and the server finishes answering any requests in progress before it stops. If the new
version uses a newer table layout, it first copies the store to `pensum.tables-<version>.db` in the same volume, where
`<version>` is that of the old layout, and then migrates the store, completely or not at all. This needs free space of
three times the size of the store. An older version refuses to open a store with newer tables, so the way back is to
restore a backup. The copy stays until you delete it.

<a id="put-it-into-the-agents"></a>

## Connecting your agents

```sh
export PENSUM_CREDENTIALS=<the folder with token.txt>
sh install.sh            # says what would change in which file, and changes nothing
sh install.sh put        # changes it, then has each agent call the server and says which was answered
sh install.sh ask        # only has each agent call
sh install.sh out        # takes it out again
```

The installer works on Linux, macOS and Windows (in Git Bash) and needs Python 3.11 or newer. It finds Codex,
Antigravity and every Claude Code account (`~/.claude` and `~/.claude-<name>`), and tells you which of these agents it
did not find. `put` and `ask` start each agent once and send it a small request, using the account it is logged in with.
Sessions that are already running pick up the change when you restart them.

| Agent | File | What is added |
|---|---|---|
| Claude Code | `.claude.json` | the server |
| | `settings.json` | the hooks |
| | `hooks/pensum_hook.py` | the program that the hooks run |
| Codex | `~/.codex/config.toml` | the server, and `mcp__pensum` in `direct_only_tool_namespaces`, without which Codex doesn't show the tools from the start |
| | `~/.codex/hooks.json`, `~/.codex/hooks/pensum_hook.py` | the hooks and their program |
| Antigravity | `~/.gemini/config/mcp_config.json` | the server |
| | `hooks.json` and `hooks/pensum_hook.py` in the same folder | the hooks and their program |

The token is written into `.claude.json`, `settings.json`, `config.toml` and `mcp_config.json`, so run `put` again
whenever it changes. If you have also written it into the `.mcp.json` of a project, change it there yourself; `put`
doesn't. Everything else in the files is left as it was. If the installer doesn't recognise the structure of a file, it
leaves that file alone and says why.

Before changing a settings file for the first time it saves a copy as `<file>.before-pensum`. `out` takes the entries
out of the file and then deletes the copy, even if the file has been changed by others in the meantime. If other servers
were installed with the same installer, their copies may contain Pensum's entries as well; the installer updates or
removes those too, so no old token stays behind in a copy.

If Pensum replaces another MCP server, `sh install.sh put <name of that server>` also removes that server's entries,
including those in the `.mcp.json` files of projects that Claude Code knows about. The copies of those files are kept in
`~/.claude`, with the project's path in their names. `out` does not bring the entries back.

### What the hooks do

In Claude Code, one hook tells the server, before each call, which agent is making it, as explained under
[Who is calling](../README.md#who-is-calling).

The others, in all three agents, run `pensum_hook.py`, which shows an agent what it needs to know about its items at that
moment and doesn't already have in its context.

| When | What the agent is shown |
|---|---|
| After its context has been compacted | Its items and what is waiting for its answer |
| When the user sends a message | Those of its items where somebody else had the last word |
| When the user sends a message and the folder has no project set | Where to set it, once, unless another agent started it |
| Before it starts another agent | A notice, once, if the instructions don't name an item |

The three agents don't offer hooks the same possibilities:

| | Claude Code | Codex | Antigravity |
|---|---|---|---|
| Its items after a compaction, and the news in them at a message | yes | yes | yes |
| Where to set the project | `.mcp.json` | `.codex/config.toml` | nowhere for one folder, so it is told to name the project in each call of `next` and `find` |
| The notice before it starts another agent | yes | no, Codex encrypts the instructions | no, a hook there can only allow or refuse |

In Claude Code and Codex, the news at a message is shown only in folders whose project is set. After a compaction,
all three agents see their own items across all projects, even in a folder with no project set.

A session started with `claude -p`, `codex exec` or `agy -p` counts as started by another agent. The hooks were tried with
Codex and Antigravity on Windows, not yet on Linux or macOS.

When there is nothing to show, the hook stays silent. It stores nothing of its own either: the address, the token and
the project come from the agent's own settings, where the project's file takes precedence over your user settings. The
hook waits up to eight seconds for Pensum. If the answer doesn't arrive in time, the agent sees one line with the cause
and carries on; the cause is also written to `pensum_hook.log` in the settings folder. To test the hook, run
`python hooks/test_pensum_hook.py`, or `python3` where there is no `python`.

The output of `install.sh` never contains a token, neither Pensum's own nor one that belongs to another server in the
same files. Tokens are printed as `<token>`, and all other header and environment variable values as `<hidden>`.
`python test_agents.py`, run in the same way, tests this, and that `out` leaves nothing behind.

### Adding another server or hook

`agents.py`, the program behind `install.sh`, contains nothing specific to Pensum, so you can use it to install other
servers as well. Each server brings its own `hooks.json` and `install.sh`, and can be installed and removed
independently of the others. `hooks.json` lists the hooks for each agent under that agent's name: `Claude Code`, `Codex`
or `Antigravity`. The installer fills in the placeholders `{name}`, `{server}`, `{token}`, `{python}` and `{hooks}`; the
last is the folder into which it copies the programs from `deploy/hooks`. `${NAME}` stands for an environment variable
that must be set when you run the installer. If a hook program is renamed or dropped, list its old file name under
`Earlier programs`, and the installer removes that file and the hooks that run it. Codex doesn't run a new hook until
you have reviewed it with `/hooks`.

## Back up

```sh
PENSUM_BACKUPS=<existing folder> sh backup.sh
```

A successful run ends with `backup: pensum-<UTC> OK`. Older backups are deleted only after the new one has passed its
check, and the ten newest that have passed always stay. A backup counts as good only after a separate server has been
started on the copy and has given the right answers. Each backup is the whole database in one file, with its checksum
beside it. Keep the backup folder on a different disk from Docker's, and use it for Pensum's backups alone, because the
file `backups.manifest` in it decides which of them are deleted.

The folder has to be private, too, because a backup contains everything the store does. On Linux and macOS,
`ls -ld <folder>` should begin with `drwx------`; `mkdir -m 700 <folder>` makes a new one that way. A drive formatted
for Windows ignores such a mode, and macOS can ignore the owners on an external drive. On Windows, that includes a
folder which WSL shows under `/mnt`: a folder on a second drive usually takes over rights from the drive that let
everybody with an account on the PC read it, and often change it. `icacls <folder>` in PowerShell shows them and changes
nothing. If it lists `Users`, `Authenticated Users` or `Everyone`, in the language of your Windows, choose a folder
inside your own user folder, or take these groups out of this one folder under Properties > Security > Advanced, after
turning off inheritance there. The account that runs the backup must still be able to write to it.

Nothing here runs backups on a schedule; use whatever scheduler your host has. Give it a copy of the scripts rather than
your clone, so that you can move or delete the clone afterwards. As root, in this folder:

```sh
install -D -m 644 -t /usr/local/lib/pensum-backup backup.sh pensum_backup.py python.sh restore.sh retention.sh verify.sh wait.sh
```

The command to schedule, as a user who is allowed to use Docker, is then:

```sh
PENSUM_BACKUPS=<existing folder> sh /usr/local/lib/pensum-backup/backup.sh
```

To update to a newer version, run the `install` command again. To remove it, take the command out of your scheduler and run
`rm -r /usr/local/lib/pensum-backup` as root; your backups stay.

## Restore

```sh
PENSUM_BACKUPS=<folder> sh restore.sh folder pensum-<UTC> pensum-restored
docker stop pensum && docker rm pensum
sh run.sh pensum:<tag> pensum-restored
```

With `volume` instead of `folder`, the script restores the copy in the volume `pensum-backups`. It only ever restores
into a new volume, so the old one stays as it was until you delete it. From then on, give `run.sh` the name of the new
volume every time you start the server. Without it, the server starts on `pensum-data`, the old store, and writes there.
