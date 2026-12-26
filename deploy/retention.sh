#!/bin/sh
# Keeps the ten newest backups that passed their check and deletes the others, in the folder and in the volume
# pensum-backups. Only backups the folder's backups.manifest names are deleted, each file by its exact path.
#   PENSUM_BACKUPS=<folder> sh retention.sh
set -eu
KEEP=10
FOLDER=$(cd "${PENSUM_BACKUPS:?name the folder with the copies}" && pwd)
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/python.sh"
MANIFEST=$FOLDER/backups.manifest
stamps() {
  awk -F '\t' -v what="$1" '$2 == what && $1 ~ /^[0-9]+T[0-9]+Z$/ { print $1 }' "$MANIFEST" | sort -ru
}
kept=$(stamps verified | head -n "$KEEP")
[ -n "$kept" ] || { echo "retention: no backup has passed its check; nothing deleted" >&2; exit 1; }
gone=$(stamps deleted)
for stamp in $(stamps written); do
  case "$kept $gone" in *"$stamp"*) continue ;; esac
  for file in "pensum-$stamp.db" "pensum-$stamp.db.sha256"; do
    rm -f -- "${FOLDER:?}/${file:?}"
    docker run --rm --network none -v pensum-backups:/backups "$PYTHON" rm -f -- "/backups/${file:?}"
  done
  printf '%s\tdeleted\n' "$stamp" >> "$MANIFEST"
  echo "retention: deleted pensum-$stamp"
done
