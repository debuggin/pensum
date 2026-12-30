#!/bin/sh
# Starts the server: container pensum, reached at http://127.0.0.1:8770/mcp from this machine only.
#   PENSUM_CREDENTIALS=<folder> sh run.sh pensum:<tag> [VOLUME]
# Its store is in VOLUME, pensum-data unless another is named, for example one that restore.sh made.
# The folder holds token.txt (may change everything) and read-only-token.txt; keep it outside any repository.
set -eu
IMAGE=${1:?give the image, as build.sh named it}
VOLUME=${2:-pensum-data}
: "${PENSUM_CREDENTIALS:?name the folder with token.txt and read-only-token.txt}"
PENSUM_TOKEN=$(tr -d '\r\n' < "$PENSUM_CREDENTIALS/token.txt")
PENSUM_READ_ONLY_TOKEN=$(tr -d '\r\n' < "$PENSUM_CREDENTIALS/read-only-token.txt")
export PENSUM_TOKEN PENSUM_READ_ONLY_TOKEN
docker image inspect "$IMAGE" >/dev/null
docker run -d --name pensum --restart unless-stopped -p 127.0.0.1:8770:8770 -v "$VOLUME":/data \
  -e PENSUM_TOKEN -e PENSUM_READ_ONLY_TOKEN "$IMAGE"
sh "$(dirname "$0")/wait.sh" pensum
