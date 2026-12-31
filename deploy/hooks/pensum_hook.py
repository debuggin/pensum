"""The hook of Claude Code, Codex and Antigravity that shows an agent its tasks in pensum.

It shows what the agent has to know now and does not have in view, and says nothing when there is nothing:
- after a compaction: the agent's tasks and what waits for its answer;
- at a message: the tasks of its own in which somebody else had the last word, or that its folder has no project set;
- before an order to an agent that names no task: that it names none.

What the agent has in view it takes from the transcript, and records each notice once per compaction under pensum_hook_shown
in the settings folder so concurrent hooks cannot emit the same notice twice before the transcript catches up. Where pensum
is, it takes from the settings of the program the agent runs in, where it stands anyway. Whatever goes wrong, the agent works
on: the hook says so in one line, once, and writes the cause to pensum_hook.log in the settings folder.

Its last argument names the program: codex, antigravity, or nothing for Claude Code. Only in Claude Code it speaks before an
order: Codex encrypts the order, and Antigravity can't show an agent anything at that moment. Antigravity has one moment for
the other two: before each question to the model.
"""

import hashlib
import json
import os
import re
import socket
import sys
import time

STARTED = time.monotonic()
# Seconds for all that is asked of pensum; Claude Code ends a hook after the ten that hooks.json gives it.
TIME = 8.0
# So much of a task from its start.
EXCERPT = 100
# At most this many lines in all on an ordinary turn.
LINES = 5
# Claude Code puts a text of more than 10,000 characters into a file and shows only its beginning.
MOST = 9000

TASK = re.compile(r"\bp-[2-9b-df-hjkmnp-tv-z]{5}\b")
PROGRAM = sys.argv[-1] if sys.argv[-1] in ("codex", "antigravity") else "claude"
NAME = {"claude": "Claude Code", "codex": "Codex", "antigravity": "Antigravity"}[PROGRAM]
# How a compaction stands in the transcript.
BOUNDARY = {
    "claude": b'"subtype":"compact_boundary"',
    "codex": b'"type":"compacted"',
    "antigravity": b'"type":"CHECKPOINT"',
}[PROGRAM]
NO_PROJECT = {
    "claude": "This folder has no project of pensum set. Set it as the header Project of the pensum entry in the .mcp.json of the "
    "project's folder; ask the user if it isn't clear which. Keep that file out of git, since it holds the token.",
    "codex": "This folder has no project of pensum set. Set it in the .codex/config.toml of the project's folder, as Project = "
    '"<its name>" below [mcp_servers.pensum.http_headers]; ask the user if it isn\'t clear which. The token stays where it is.',
    "antigravity": "This folder has no project of pensum set, and Antigravity has no file to set it in for one folder. So name "
    "the project in each call of next and find; ask the user if it isn't clear which.",
}[PROGRAM]
YOURS = "Your tasks, and what waits for your answer, from pensum and not from the summary; read shows one whole:"
# In Antigravity: an answer of the model, and what the user or another agent wrote.
ANSWER = b'"type":"PLANNER_RESPONSE"'
WRITTEN = re.compile(rb'"type":"USER_INPUT"|\[Message\] ')


class Failed(Exception):
    """Pensum can't be used, with the cause."""


# Pensum


def folder_of_settings():
    if PROGRAM == "codex":
        return os.environ.get("CODEX_HOME") or os.path.join(os.path.expanduser("~"), ".codex")
    if PROGRAM == "antigravity":
        return os.path.join(os.path.expanduser("~"), ".gemini", "config")
    return os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")


def entry_of(name, cwd):
    """The address and the headers of an MCP server, as the program has them."""
    if PROGRAM == "claude":
        return settings_of(name, cwd)
    if PROGRAM == "codex":
        entry = settings_of_codex(name, cwd)
    else:
        entry = read_json(os.path.join(folder_of_settings(), "mcp_config.json")).get("mcpServers", {}).get(name, {})
        entry = entry and {"url": entry.get("serverUrl", ""), "headers": entry.get("headers", {})}
    if not entry:
        raise Failed(f"it is not in the settings of {NAME}")
    return entry


def settings_of_codex(name, cwd):
    """The user's own entry, and over it what the .codex/config.toml of each folder says, from that of the project, which has
    .git, down to this one; without a project only this one."""
    import tomllib

    folders = [os.path.abspath(cwd)]
    while not os.path.exists(os.path.join(folders[0], ".git")):
        if folders[0] == os.path.dirname(folders[0]):
            folders = folders[-1:]
            break
        folders.insert(0, os.path.dirname(folders[0]))
    entry, headers = {}, {}
    for folder in (folder_of_settings(), *(os.path.join(folder, ".codex") for folder in folders)):
        try:
            with open(os.path.join(folder, "config.toml"), "rb") as file:
                own = tomllib.load(file).get("mcp_servers", {}).get(name, {})
        except FileNotFoundError:
            continue
        headers |= own.get("http_headers", {})
        entry |= own
    return entry and {"url": entry.get("url", ""), "headers": headers}


def settings_of(name, cwd):
    """The entry of an MCP server, from where Claude Code takes it, in its order: what was set for this project alone, the
    nearest .mcp.json from its folder upwards, the user's own."""
    folder = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~")
    project = os.path.abspath(os.environ.get("CLAUDE_PROJECT_DIR") or cwd)
    state = read_json(os.path.join(folder, ".claude.json"))
    places = [state.get("projects", {}).get(project.replace("\\", "/"), {})]
    while True:
        places.append(read_json(os.path.join(project, ".mcp.json")))
        project, below = os.path.dirname(project), project
        if project == below:
            break
    for place in [*places, state]:
        entry = place.get("mcpServers", {}).get(name)
        if entry:
            filled = re.sub(r"\$\{(\w+)\}", lambda m: os.environ.get(m[1], ""), json.dumps(entry))
            return json.loads(filled)
    raise Failed(f"it is not in the settings of {NAME}")


def read_json(path):
    try:
        with open(path, encoding="utf-8") as file:
            return json.load(file)
    except FileNotFoundError:
        return {}


class Pensum:
    def __init__(self, event, until):
        self.until = until
        entry = entry_of("pensum", event.get("cwd") or ".")
        address = re.match(r"http://([^/:]+):(\d+)(/.*)$", entry.get("url", ""))
        if not address:
            raise Failed(f"its address can't be used: {entry.get('url')}")
        self.host, self.port, self.path = address[1], int(address[2]), address[3]
        if PROGRAM == "claude":
            conversation = event["session_id"] + (f"/{event['agent_id']}" if event.get("agent_id") else "")
        else:
            conversation = event.get("agent_id") or event.get("session_id") or event["conversationId"]
        self.headers = {
            **entry.get("headers", {}),
            "Host": f"{self.host}:{self.port}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
            "Pensum-Runner": "claude-code" if PROGRAM == "claude" else PROGRAM,
            "Pensum-Model": event.get("model") or "not told",
            "Pensum-Conversation": conversation,
        }

    def left(self):
        left = self.until - time.monotonic()
        if left <= 0:
            raise Failed("no answer in time")
        return left

    def call(self, tool, **arguments):
        """What the tool answers. Version 1.0 of HTTP, so that the answer comes in one piece and ends with the connection."""
        body = json.dumps(
            {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
        ).encode()
        head = "".join(f"{name}: {value}\r\n" for name, value in self.headers.items())
        request = f"POST {self.path} HTTP/1.0\r\n{head}Content-Length: {len(body)}\r\n\r\n".encode() + body
        try:
            with socket.create_connection((self.host, self.port), self.left()) as line:
                line.sendall(request)
                answer = bytearray()
                while True:
                    line.settimeout(self.left())
                    part = line.recv(1 << 16)
                    if not part:
                        break
                    answer += part
        except TimeoutError:
            raise Failed("no answer in time") from None
        except OSError as e:
            raise Failed(f"can't be reached: {e.strerror or e}") from None
        head, _, body = bytes(answer).partition(b"\r\n\r\n")
        status = head.split(b" ", 2)[1:2]
        if status in ([b"401"], [b"403"]):
            raise Failed("it refuses the token")
        if status != [b"200"]:
            raise Failed(f"it answers with {(b' '.join(status) or b'nothing').decode('ascii', 'replace')}")
        try:
            answer = json.loads(body)
            if "error" in answer:
                raise Failed(f"it fails at {tool}: {answer['error']['message'][:120]}")
            result = answer["result"]
            text = result["content"][0]["text"]
            if not isinstance(text, str):
                raise TypeError
        except (ValueError, LookupError, TypeError):
            raise Failed("its answer can't be read") from None
        if result.get("isError"):
            raise Failed(f"it refuses {tool}: {text[:120]}")
        return text


# What the agent has in view


def transcript_of(event):
    path = event.get("transcript_path") or event.get("transcriptPath") or ""
    if event.get("agent_id") and PROGRAM == "claude":
        path = os.path.join(path.removesuffix(".jsonl"), "subagents", f"agent-{event['agent_id']}.jsonl")
    return path


class Shown:
    """Lock-free, wait-free claim of notices already shown since the last compaction."""

    def __init__(self, path, offset, head, size, mtime_ns):
        self.prefix = f"{offset}_{head}_"
        self.size = size
        self.mtime_ns = mtime_ns
        self.folder = (
            os.path.join(
                folder_of_settings(),
                "pensum_hook_shown",
                hashlib.sha256(os.path.normcase(os.path.realpath(path)).encode("utf-8", "surrogateescape")).hexdigest()[:16],
            )
            if path
            else ""
        )
        self.cleaned = False

    def _prune(self):
        if self.cleaned or not self.folder:
            return
        self.cleaned = True
        try:
            with os.scandir(self.folder) as entries:
                for entry in entries:
                    if not entry.name.startswith(self.prefix):
                        try:
                            os.unlink(entry.path)
                        except OSError:
                            pass
        except OSError:
            pass

    def _create(self, mark):
        flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY
        try:
            fd = os.open(mark, flags, 0o600)
        except FileNotFoundError:
            try:
                os.makedirs(self.folder, exist_ok=True)
            except OSError as e:
                raise NotADirectoryError(str(e)) from None
            fd = os.open(mark, flags, 0o600)
        try:
            os.write(fd, f"{self.size} {self.mtime_ns}\n".encode("ascii"))
        except OSError:
            os.close(fd)
            try:
                os.unlink(mark)
            except OSError:
                pass
            raise
        os.close(fd)

    def _replaced(self, mark):
        """True only when the transcript was rewritten or truncated in place after the earlier mark."""
        try:
            with open(mark, "rb") as file:
                raw = file.read(64)
        except OSError:
            return False
        if not raw.endswith(b"\n"):
            return False
        parts = raw.split()
        if len(parts) != 2:
            return False
        try:
            old_size, old_mtime = int(parts[0]), int(parts[1])
        except ValueError:
            return False
        return self.mtime_ns > old_mtime and self.size <= old_size

    def claim(self, key):
        """Atomically claims key for this compaction epoch; returns False if another hook already did, or True on I/O errors."""
        if not self.folder:
            return True
        digest = hashlib.sha256(key.encode("utf-8", "surrogateescape")).hexdigest()[:16]
        mark = os.path.join(self.folder, self.prefix + digest)
        try:
            self._create(mark)
            self._prune()
            return True
        except FileExistsError:
            if not self._replaced(mark):
                return False
            try:
                os.unlink(mark)
            except OSError:
                pass
            try:
                self._create(mark)
                self._prune()
                return True
            except FileExistsError:
                return False
            except OSError:
                return True
        except OSError:
            return True


def since_compaction(path):
    """The end of the transcript from the last compaction on, and its claim state."""
    try:
        with open(path, "rb") as file:
            stat = os.fstat(file.fileno())
            start = file.seek(0, os.SEEK_END)
            got, searched, offset = b"", None, 0
            while start > 0:
                step = min(start, 4 << 20)
                start -= step
                file.seek(start)
                got = file.read(step) + got
                # Of what was searched before, only a mark that lies across the seam is still to be found.
                end = len(got) if searched is None else searched + step
                if (at := got.rfind(BOUNDARY, 0, end)) >= 0:
                    got, offset = got[at:], start + at
                    break
                searched = len(BOUNDARY)
        end_first = got.find(b"\n", 0, 4096)
        first = got[:end_first] if end_first >= 0 else got[:4096]
        head = hashlib.sha256(first).hexdigest()[:12]
        return got, Shown(path, offset, head, stat.st_size, stat.st_mtime_ns)
    except FileNotFoundError:
        # A conversation's first message comes before its file.
        return b"", Shown(path, -1, "", -1, 0)


def in_view(text, view):
    """Whether this text stands in the transcript, which has it as JSON."""
    return json.dumps(text, ensure_ascii=False)[1:-1].encode("utf-8", "replace") in view


def excerpt(text, length=EXCERPT):
    text = " ".join(text.split())
    return text if len(text) <= length else text[:length].rstrip() + "..."


# The moments


def own(pensum):
    """The agent's own items of which it has to know: of each the item and why."""
    try:
        answer = pensum.call("next", limit=1)
    except Failed as e:
        # Where Antigravity has no project set. These items are the same whichever project is asked for.
        first = PROGRAM == "antigravity" and re.search(r"project: say which: (.+?) or ", str(e))
        if not first:
            raise
        answer = pensum.call("next", limit=1, project=first[1])
    if not answer.startswith("Yours:\n"):
        return []
    lines = answer.split("\n\n")[0].split("\n")[1:]
    return [tuple(line.rsplit(" | ", 1)) for line in lines if " | " in line]


def news(pensum, view, seen):
    """With --news WORD ... show only replies beginning with those words and work given back."""
    args = sys.argv[1:] if PROGRAM == "claude" else sys.argv[1:-1]
    words = tuple(args[args.index("--news") + 1 :]) if "--news" in args else ()
    told = []
    for item, why in own(pensum):
        if len(told) >= LINES:
            break
        head = excerpt(item)
        who, says, text = why.partition(" says: ")
        returned = "given back by " in who
        matches = says and (not words or text.startswith(words))
        if words and returned:
            # The return stays in next even when a different comment follows it.
            notice, _, author = who.rpartition("; ") if says else (who, "", "")
            reply = author + says + text
            if in_view(f"{head} | {notice}", view) or in_view(f"{item} | {notice}", view) or not seen.claim(f"news:{head} | {notice}"):
                notice = ""
            if not matches or in_view(reply, view) or not seen.claim(f"news:{head} | {reply}"):
                reply = ""
            why = "; ".join(filter(None, (notice, reply)))
        elif not (returned or matches) or in_view(why, view) or not seen.claim(f"news:{head} | {why}"):
            continue
        if why:
            told.append(f"{head} | {why}")
    return told


def _mark_item(seen, item, why):
    head = excerpt(item)
    seen.claim(f"news:{head} | {why}")
    who, says, text = why.partition(" says: ")
    if "given back by " in who:
        notice, _, author = who.rpartition("; ") if says else (who, "", "")
        seen.claim(f"news:{head} | {notice}")
        if says:
            seen.claim(f"news:{head} | {author}{says}{text}")


def started_by_an_agent(event):
    """A subagent, or a session that a program runs, as claude -p, codex exec or agy -p."""
    if PROGRAM == "codex":
        try:
            with open(transcript_of(event), encoding="utf-8") as file:
                first = json.loads(file.readline())["payload"]
        except FileNotFoundError:
            # A session that keeps no transcript has no person at the keys.
            return True
        # Claude Code is named here when its plugin for Codex started the session.
        return first["originator"] in ("codex_exec", "Claude Code") or isinstance(first["source"], dict)
    if PROGRAM == "antigravity":
        if event["rootConversationId"] != event["conversationId"]:
            return True
        # The command line keeps here what is typed into it, and nothing of agy -p. The app has no such file.
        history = os.path.join(event["artifactDirectoryPath"], "..", "..", "history.jsonl")
        if not os.path.exists(history):
            return False
        with open(history, "rb") as file:
            return event["conversationId"].encode() not in file.read()
    # Claude Code sets the variable anew for each session.
    return bool(event.get("agent_id")) or os.environ.get("CLAUDE_CODE_ENTRYPOINT", "").startswith("sdk-")


def at_message(event, state=None):
    view, seen = since_compaction(transcript_of(event)) if state is None else state
    told = ask(event, lambda pensum: news(pensum, view, seen) if pensum.headers.get("Project") else NO_PROJECT)
    line = ""
    if told == NO_PROJECT:
        line = "" if started_by_an_agent(event) or in_view(told, view) or not seen.claim(f"notice:{told}") else told
        if PROGRAM != "antigravity":
            return line
        told = ask(event, lambda pensum: news(pensum, view, seen))
    return "\n".join(filter(None, [line, say(view, seen, [("Your tasks, news in pensum:", told)])]))


def before_order(event):
    if TASK.search(json.dumps(event["tool_input"])):
        return ""
    line = "This order names no task of pensum. If its work is to last, add makes one, and the order names its id."
    view, seen = since_compaction(transcript_of(event))
    return "" if in_view(line, view) or not seen.claim(f"notice:{line}") else line


def after_compaction(event, state=None):
    view, seen = since_compaction(transcript_of(event)) if state is None else state
    mine = ask(event, own)
    if isinstance(mine, Failed):
        return say(view, seen, [("", mine)])
    if not mine:
        return ""
    if in_view(YOURS, view) or not seen.claim(f"notice:{YOURS}"):
        return None if state is not None else ""
    lines, room = [], MOST
    for item, why in mine:
        line = f"{item} | {why}"
        room -= len(line) + 1
        if room < 0:
            lines.append(f"and {len(mine) - len(lines)} more, which next shows")
            break
        lines.append(line)
        _mark_item(seen, item, why)
    return say(b"", seen, [(YOURS, lines)], most=sys.maxsize)


def before_model(event):
    """In Antigravity. What is new since the last answer of the model stands below it in the transcript. Only a compaction in
    the middle of the work comes after this moment, so it is seen at the next one, with one answer below it."""
    view, seen = since_compaction(transcript_of(event))
    text = ""
    if view.startswith(BOUNDARY) and view.count(ANSWER) < 2 and not in_view(YOURS, view):
        text = after_compaction(event, (view, seen))
        if text is None:
            return ""
    if not text and WRITTEN.search(view, max(0, view.rfind(ANSWER))):
        text = at_message(event, (view, seen))
    return text


# Putting it together


def ask(event, question):
    """What the question finds in pensum, or what went wrong."""
    try:
        return question(Pensum(event, STARTED + TIME))
    except Failed as e:
        return Failed(f"pensum: {e}")
    except Exception as e:
        return Failed(f"pensum: the hook has a fault: {e!r}")


def say(view, seen, parts, most=LINES):
    """The lines under their titles; of what went wrong a line, once."""
    said, count = [], 0
    for title, lines in parts:
        if isinstance(lines, Failed):
            lines, title = [lines], ""
        kept = []
        for line in lines:
            if isinstance(line, Failed):
                line = f"{line}. So nothing of it is shown here; ask it yourself."
                if in_view(line, view) or not seen.claim(f"error:{line}"):
                    continue
                note(line)
            if count < most:
                kept.append(line)
                count += 1
        if kept:
            said += [title, *kept] if title else kept
    return "\n".join(said)


def note(cause):
    """Keeps the cause of a failure. When that fails too, the agent has still been told."""
    try:
        with open(os.path.join(folder_of_settings(), "pensum_hook.log"), "a", encoding="utf-8") as file:
            file.write(f"{time.strftime('%Y-%m-%dT%H:%M:%S%z')} {' '.join(cause.split())}\n")
    except OSError:
        pass


MOMENTS = {
    "SessionStart": after_compaction,
    "UserPromptSubmit": at_message,
    "PreToolUse": before_order,
    "PreInvocation": before_model,
}


def main():
    name = ""
    try:
        event = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace"))
        name = event["hookEventName" if PROGRAM == "antigravity" else "hook_event_name"]
        text = MOMENTS[name](event)
    except Exception as e:
        text = f"The hook of pensum failed: {e!r}. So nothing of it is shown here; ask it yourself."
        note(text)
    if text and name:
        answer = {"hookSpecificOutput": {"hookEventName": name, "additionalContext": text}}
        if PROGRAM == "antigravity":
            answer = {"injectSteps": [{"systemMessage": {"systemMessage": text}}]}
        # A lone half of a sign can't be written as UTF-8; as JSON's own escape it can.
        sys.stdout.write(json.dumps(answer))
        sys.stdout.flush()
    # What pensum still owes is not waited for.
    os._exit(0)


if __name__ == "__main__":
    main()
