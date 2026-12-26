"""Backs up a Pensum store, and asks a server on a restored one.

  backup DATABASE COPY      copies the database as it is at one moment, while others change it, checks the copy, and
                            writes COPY.sha256 beside it
  ask DATABASE URL TOKEN    compares what the server at URL answers with what its database holds
"""

import hashlib
import json
import os
import sqlite3
import sys
import time
import urllib.request


def backup(database, copy):
    part = copy + ".part"
    source = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    target = sqlite3.connect(part)
    source.backup(target)
    source.close()
    target.execute("PRAGMA journal_mode=DELETE")  # the copy is one file that stands alone
    if target.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
        sys.exit("backup: the copy is damaged")
    if target.execute("PRAGMA foreign_key_check").fetchall():
        sys.exit("backup: the copy names rows it does not hold")
    items = target.execute("SELECT count(*) FROM items").fetchone()[0]
    target.close()
    with open(part, "rb+") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
        os.fsync(f.fileno())
    with open(copy + ".sha256", "w", encoding="ascii", newline="\n") as f:
        f.write(f"{digest}  {os.path.basename(copy)}\n")
    os.rename(part, copy)
    print(f"backup: {copy}, {items} items, {os.path.getsize(copy)} bytes")


def ask(database, url, token):
    def call(tool, **arguments):
        body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
        headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json",
                   "Accept": "application/json, text/event-stream"}
        with urllib.request.urlopen(urllib.request.Request(url, json.dumps(body).encode(), headers), timeout=60) as r:
            result = json.load(r)["result"]
        if result.get("isError"):
            sys.exit(f"verify: {tool}: {result['content'][0]['text']}")
        return json.loads(result["content"][0]["text"])

    for _ in range(100):  # the server was started a moment ago
        try:
            projects = call("projects")["projects"]
            break
        except OSError:
            time.sleep(0.1)
    else:
        sys.exit("verify: the server does not answer")
    db = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    total = sum(call("summary", project=project["name"])["total"] for project in projects)
    held = db.execute("SELECT count(*) FROM items").fetchone()[0]
    if total != held:
        sys.exit(f"verify: the server counts {total} items, its database holds {held}")
    newest = db.execute("SELECT id, title, state FROM items ORDER BY number DESC LIMIT 1").fetchone()
    if newest:
        item = call("get", id=newest[0])
        if (item["id"], item["title"], item["state"]) != newest:
            sys.exit(f"verify: the server shows {item}, its database holds {newest}")
    print(f"verify: a server on the backup answers, {total} items")


if __name__ == "__main__":
    {"backup": backup, "ask": ask}[sys.argv[1]](*sys.argv[2:])
