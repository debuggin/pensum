#!/bin/sh
# Builds the image pensum:<first 12 characters of the commit> from the files of that commit, whatever the checkout
# holds.
#   sh build.sh COMMIT
# One commit gives one tag, and a tag that is there is not built again, so a tag always names one image.
set -eu
cd "$(dirname "$0")/.."
COMMIT=$(git rev-parse --verify "${1:?give the commit to build}^{commit}")
IMAGE=pensum:$(printf '%s' "$COMMIT" | cut -c1-12)
if docker image inspect "$IMAGE" >/dev/null 2>&1; then
  echo "build: $IMAGE is there already" >&2
  exit 1
fi
git -c core.autocrlf=false -c core.eol=lf archive "$COMMIT" \
  | docker build --progress=plain -f deploy/Dockerfile --build-arg "PENSUM_COMMIT=$COMMIT" -t "$IMAGE" -
echo "build: $IMAGE"
