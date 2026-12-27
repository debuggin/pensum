# Running Pensum

Pensum runs as one container. These scripts build it, start it, put it into the agents, and back it up. They run on the
Docker host, on Linux or in WSL, but for `install.sh`, which runs where the agents do. No container sees a folder of the
host: scripts go in and backups come out as streams.

| Script | What it does |
|---|---|
| `build.sh COMMIT` | Builds the image `pensum:<first 12 characters of the commit>` |
| `run.sh IMAGE [VOLUME]` | Starts the container `pensum` on `http://127.0.0.1:8770/mcp`, for this machine only |
| `install.sh show\|put\|out\|ask` | Puts the server and its hooks into every agent on this machine, or takes them out |
| `backup.sh` | Backs up the store while the server works, tries the backup, and keeps the ten newest |
| `restore.sh folder\|volume BACKUP VOLUME` | Puts a backup into a new volume |

The rest is what these call.

| Setting | Taken by | What it names |
|---|---|---|
| `PENSUM_CREDENTIALS` | `run.sh`, `install.sh` | The folder with `token.txt` and `read-only-token.txt`; keep it outside any repository |
| `PENSUM_BACKUPS` | `backup.sh`, `restore.sh folder` | An existing folder for the copies of the backups |
| `PENSUM_REMOTE` | `build.sh` | Another place that has the commit, such as the whole path of a clone; without it `https://github.com/debuggin/pensum.git` |

`run.sh` and `install.sh` need the same folder of tokens. `~` in WSL is another folder than `~` in the shell of Git on
Windows; what is `/mnt/c/Users/<you>` in the one is `/c/Users/<you>` in the other.

| Volume | What it holds |
|---|---|
| `pensum-data`, or the one given to `run.sh` | The store, `pensum.db` |
| `pensum-backups` | One copy of each backup; the other is in `PENSUM_BACKUPS` |

The name `pensum`, the port 8770 and the volume `pensum-backups` are fixed; there is no setting for them. If something
else has the port already, change it in two files of your clone: in `run.sh` the first 8770 after `-p`, and in `install.sh`
the one in the address. The second number in `run.sh` is the port inside the container and stays. An `.mcp.json` of your own
names the port too.

## Build and start

`build.sh` takes all 40 characters of a commit and fetches it from the remote, with the login git has on this machine. To
build from a clone instead, name it by its whole path: `PENSUM_REMOTE=<folder> sh build.sh <commit>`. It runs the tests
first. A tag that is there is never built again, so a tag always names one program.

The two tokens are any two different secrets; the [README](../README.md#start-it) shows how to make them and start the
server for the first time. `docker logs pensum` then ends with the line
`Pensum <version> serves the store /data/pensum.db on http://0.0.0.0:8770/mcp`. That address is the one inside the
container.

For another version, build its image, and then:

```sh
docker stop pensum && docker rm pensum
sh run.sh pensum:<tag>
```

The store stays in its volume, and the server still answers what is under way before it stops. When the new version has
newer tables, it first copies the store into the same volume as `pensum.tables-<version>.db` and then brings it to them,
all of it or nothing. That needs three times the size of the store free. An older version refuses a store with newer
tables, so the way back is a backup. The copy stays until you remove it.

## Put it into the agents

```sh
export PENSUM_CREDENTIALS=<the folder with token.txt>
sh install.sh            # says what would change in which file, and changes nothing
sh install.sh put        # changes it, then has each agent call the server and says which was answered
sh install.sh ask        # only has each agent call
sh install.sh out        # takes it out again
```

It works on Linux, macOS and Windows, there in the shell of Git, and needs Python 3.11 or newer. It finds Codex,
Antigravity and every account of Claude Code (`~/.claude` and `~/.claude-<name>`), and names what isn't there. `put` and
`ask` start each agent once, with a small request on the account it is logged in with. A session that is running sees the
change when it starts anew.

| Agent | File | What goes in |
|---|---|---|
| Claude Code | `.claude.json` | the server |
| | `settings.json` | the hooks |
| | `hooks/stores_hook.py` | the program that the hooks start |
| Codex | `~/.codex/config.toml` | the server, and `mcp__pensum` in `direct_only_tool_namespaces`, without which Codex doesn't show the tools from the start |
| Antigravity | `~/.gemini/config/mcp_config.json` | the server |

The token goes into these files. When it changes, say `put` again. All else in them stays as it is, and a file whose form
isn't known is left alone, with the reason. Before its first change a file is copied to `<file>.before-pensum`, which
`out` removes again when the file is back to what it was.

When Pensum takes the place of another server, `sh install.sh put <name of that server>` takes the entries of that one
out, also those in the `.mcp.json` of projects that Claude Code knows.

### What the hooks of Claude Code do

One tells the server before each call which agent makes it, as [Who is calling](../README.md#who-is-calling) explains.

The others start `stores_hook.py`, which shows an agent what it has to know now and hasn't got in view. It serves Pensum
and, where it is set up, the memory store [Tabula](https://github.com/debuggin/tabula).

| When | What the agent is shown |
|---|---|
| After its context was compacted | Its items and what waits for its answer, and the memories that hold for its work, a line each |
| At a message of the user | Its items in which somebody else had the last word, and up to three memories that are surely near |
| Before it gives an order to another agent, asks the user, or changes something with `git`, `rm`, `docker` or `taskkill` | Up to three memories that are surely near, and once, that an order names no item |
| After a memory was replaced or forgotten | The unfinished items that rest on it |

When there is nothing to show, it says nothing. It keeps nothing either: addresses, tokens and the project come from the
settings of Claude Code, where the `.mcp.json` of the project goes first. When a store doesn't answer in time, the agent
reads one line with the cause and works on; the cause also goes into `stores_hook.log` in the settings folder.
`python hooks/test_stores_hook.py` tests it.

What `install.sh` prints never holds a token, neither its own nor one that another server has in the same files: a token
stands there as `<token>`, and any other value of a header or a variable as `<hidden>`. `python test_agents.py` tests that.

### Another server, or another hook

`agents.py`, which `install.sh` starts, knows no server by itself. Another server is put in with it too: it brings a
`hooks.json` and an `install.sh` of its own, as Tabula does. `hooks.json` holds the hooks for each agent under its name,
`Claude Code`, `Codex` or `Antigravity`. In it `{name}`, `{server}`, `{token}`, `{python}` and `{hooks}` are filled in,
the last with the folder that the programs in `deploy/hooks` are put into, and `${NAME}` is a variable that has to be set
when you install. Codex runs a new hook only after you have looked at it with `/hooks`.

## Back up

```sh
PENSUM_BACKUPS=<existing folder> sh backup.sh
```

It ends with `backup: pensum-<UTC> OK`, or it fails and deletes nothing. A backup counts only after a server of its own
was started on the copy and gave the right answers. It is the whole database in one file, with its checksum beside it.
Keep the folder on another disk than Docker's. Nothing here runs it at set times; give it to whatever does that on your
host.

## Restore

```sh
PENSUM_BACKUPS=<folder> sh restore.sh folder pensum-<UTC> pensum-restored
docker stop pensum && docker rm pensum
sh run.sh pensum:<tag> pensum-restored
```

With `volume` in place of `folder` it takes the copy in the volume `pensum-backups`. A restore only ever goes into a new
volume, so the old one stays as it was until you remove it.
