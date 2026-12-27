#!/bin/sh
# Puts Pensum into every agent on this machine, with its hooks: each account of Claude Code, Codex and
# Antigravity, on Windows, Linux and macOS.
#   PENSUM_CREDENTIALS=<folder> sh install.sh [show]      says what would change, and changes nothing
#   PENSUM_CREDENTIALS=<folder> sh install.sh put         changes it, then makes each agent call the server
#   PENSUM_CREDENTIALS=<folder> sh install.sh out         takes it out again
#   PENSUM_CREDENTIALS=<folder> sh install.sh ask         only makes each agent call
# The folder is the one that run.sh takes, with token.txt. A server whose entries go when this one comes is named after
# the first word: sh install.sh put <its name>. Run it where the agents run.
set -eu
: "${PENSUM_CREDENTIALS:?name the folder with token.txt}"
HERE=$(dirname "$0")
TOKEN=$PENSUM_CREDENTIALS/token.txt
for PYTHON in python3 python; do
  "$PYTHON" -c 'import tomllib' 2>/dev/null && exec "$PYTHON" "$HERE/agents.py" "${1:-show}" "$HERE" pensum \
    http://127.0.0.1:8770/mcp "$TOKEN" "$TOKEN" find '{"memory": ["none"]}' "${2:-}"
done
echo "install: this needs Python 3.11 or newer" >&2
exit 1
