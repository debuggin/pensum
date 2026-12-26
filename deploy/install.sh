#!/bin/sh
# Puts Pensum into every agent on this machine: each account of Claude Code, Codex and Antigravity.
#   sh install.sh [show]      says what would change, and changes nothing
#   sh install.sh put         changes it, then makes each agent call the server and says which was answered
#   sh install.sh out         takes it out again
#   sh install.sh ask         only makes each agent call
# A server whose entries go when this one comes is named after the first word: sh install.sh put <its name>
# Run it where the agents run, with PENSUM_TOKEN set in the environment as they have it.
set -eu
PYTHON=$(command -v python || command -v python3)
exec "$PYTHON" "$(dirname "$0")/agents.py" "${1:-show}" pensum http://127.0.0.1:8770/mcp PENSUM_TOKEN PENSUM_TOKEN \
  next '{}' "${2:-}"
