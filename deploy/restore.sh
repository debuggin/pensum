#!/bin/sh
# Puts a backup into a new volume.
#   PENSUM_BACKUPS=<folder> sh restore.sh folder|volume pensum-<UTC> NEW_VOLUME
# folder reads the copy in PENSUM_BACKUPS, volume the one in pensum-backups. The checksum is compared first, and a
# volume that exists is refused. When something fails, the new volume is removed again.
set -eu
SOURCE=$1
NAME=$2
VOLUME=$3
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/python.sh"
if docker volume inspect "$VOLUME" >/dev/null 2>&1; then
  echo "restore: the volume $VOLUME exists; give the name of a new one" >&2
  exit 1
fi
files() {
  case $SOURCE in
    folder) tar -C "${PENSUM_BACKUPS:?name the folder with the copies}" -cf - "$NAME.db" "$NAME.db.sha256" ;;
    volume)
      docker run --rm --network none -v pensum-backups:/backups:ro "$PYTHON" \
        tar -C /backups -cf - "$NAME.db" "$NAME.db.sha256"
      ;;
    *) echo "restore: give folder or volume, not '$SOURCE'" >&2 ;;
  esac
}
docker volume create "$VOLUME" >/dev/null
trap 'docker volume rm "$VOLUME" >/dev/null' EXIT
files | docker run -i --rm --network none -v "$VOLUME":/data "$PYTHON" sh -euc "
  mkdir /tmp/in && cd /tmp/in && tar -xf - && sha256sum -c '$NAME.db.sha256'
  cp '$NAME.db' /data/pensum.db && chown -R 1000:1000 /data"
trap - EXIT
echo "restore: $NAME is in the volume $VOLUME"
