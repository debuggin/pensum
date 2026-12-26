#!/bin/sh
# Backs up the store while the server goes on working, and proves that the backup can be used.
#   PENSUM_BACKUPS=<existing folder> sh backup.sh
# 1. The whole database of the container pensum as it is at one moment goes into the volume pensum-backups as pensum-<UTC>.db and is checked.
# 2. A copy goes to the folder, and its checksum is compared. Keep the folder on another disk than Docker's.
# 3. verify.sh starts a server of its own on that copy and asks it.
# 4. retention.sh keeps the ten newest backups that passed, in both places.
# The folder's backups.manifest says which backup was written, verified and deleted. Nothing is deleted when a step
# fails.
set -eu
: "${PENSUM_BACKUPS:?name an existing folder for the copies}"
HERE=$(cd "$(dirname "$0")" && pwd)
FOLDER=$(cd "$PENSUM_BACKUPS" && pwd)
. "$HERE/python.sh"
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
NAME=pensum-$STAMP

docker volume create pensum-backups >/dev/null
docker run --rm --network none -v pensum-backups:/backups "$PYTHON" chown 1000:1000 /backups
printf '%s\twritten\n' "$STAMP" >> "$FOLDER/backups.manifest"
python --volumes-from pensum -v pensum-backups:/backups -- backup /data/pensum.db "/backups/$NAME.db" \
  < "$HERE/pensum_backup.py"
docker run --rm --network none -v pensum-backups:/backups:ro "$PYTHON" \
  tar -C /backups -cf - "$NAME.db" "$NAME.db.sha256" | tar -C "$FOLDER" -xf -

sh "$HERE/verify.sh" "$NAME"
printf '%s\tverified\n' "$STAMP" >> "$FOLDER/backups.manifest"
sh "$HERE/retention.sh"
echo "backup: $NAME OK"
