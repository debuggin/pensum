#!/bin/sh
# Proves that a backup can be used: restores the folder's copy into a volume of its own, starts the image of the running
# server on it without a network, and asks that server for what the backup holds. Both are removed again.
#   PENSUM_BACKUPS=<folder> sh verify.sh pensum-<UTC>
set -eu
NAME=$1
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/python.sh"
IMAGE=$(docker inspect -f '{{.Image}}' pensum)
CHECK=pensum-verify-$$
finish() {
  docker rm -f "$CHECK" >/dev/null 2>&1 || true
  docker volume rm "$CHECK" >/dev/null 2>&1 || true
}
trap finish EXIT
trap 'exit 1' INT TERM
sh "$HERE/restore.sh" folder "$NAME" "$CHECK"
docker run -d --name "$CHECK" --network none -v "$CHECK":/data \
  -e PENSUM_TOKEN=verify-write -e PENSUM_READ_ONLY_TOKEN=verify-read "$IMAGE" >/dev/null
sh "$HERE/wait.sh" "$CHECK"
python --network "container:$CHECK" -v "$CHECK":/data -- ask /data/pensum.db http://127.0.0.1:8770/mcp verify-read \
  < "$HERE/pensum_backup.py"
