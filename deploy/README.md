# Pensum in a container

The scripts run on the Docker host, in Linux. No container mounts a folder of the host.

| File | What it does |
|---|---|
| `build.sh COMMIT` | Fetches that commit from the remote, runs its tests, and builds the image `pensum:<first 12 characters of the commit>` |
| `run.sh IMAGE [VOLUME]` | Starts the container `pensum`, reached at `http://127.0.0.1:8770/mcp` from this machine only |
| `backup.sh` | Backs up the store while the server works, checks the backup, and keeps the ten newest |
| `verify.sh BACKUP` | Starts a server of its own on a backup and asks it; `backup.sh` calls it |
| `retention.sh` | Deletes the backups beyond the ten newest that passed; `backup.sh` calls it |
| `restore.sh folder\|volume BACKUP VOLUME` | Puts a backup into a new volume |
| `pensum.yaml` | The settings of the server in the container; it becomes part of the image |

| Volume | What it holds |
|---|---|
| `pensum-data`, or the one given to `run.sh` | The store, `pensum.db`, and the `exports` |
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

An export that is to be imported goes into the volume as a stream:
`tar -cf - <name>.json | docker exec -i pensum sh -c 'mkdir -p exports && tar -xf - -C exports'`.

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
