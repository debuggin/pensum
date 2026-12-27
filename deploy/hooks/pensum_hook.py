"""The hook of Claude Code that shows an agent its tasks in pensum.

It shows what the agent has to know now and does not have in view, and says nothing when there is nothing:
- after a compaction: the agent's tasks and what waits for its answer;
- at a message: the tasks of its own in which somebody else had the last word, or that its folder has no project set;
- before an order to an agent that names no task: that it names none.

What the agent has in view it takes from the transcript, so it keeps nothing itself. Where pensum is, it takes from the
settings of Claude Code, where it stands anyway. Whatever goes wrong, the agent works on: the hook says so in one line, once,
and writes the cause to pensum_hook.log in the settings folder.
"""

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
BOUNDARY = b'"subtype":"compact_boundary"'
NO_PROJECT = (
    "This folder has no project of pensum set. Set it as the header Project of the pensum entry in the .mcp.json of the "
    "project's folder; ask the user if it isn't clear which. Keep that file out of git, since it holds the token."
)


class Failed(Exception):
    """Pensum can't be used, with the cause."""


# Pensum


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
    raise Failed("it is not in the settings of Claude Code")


def read_json(path):
    try:
        with open(path, encoding="utf-8") as file:
            return json.load(file)
    except FileNotFoundError:
        return {}


class Pensum:
    def __init__(self, event, until):
        self.until = until
        entry = settings_of("pensum", event.get("cwd") or ".")
        address = re.match(r"http://([^/:]+):(\d+)(/.*)$", entry.get("url", ""))
        if not address:
            raise Failed(f"its address can't be used: {entry.get('url')}")
        self.host, self.port, self.path = address[1], int(address[2]), address[3]
        conversation = event["session_id"] + (f"/{event['agent_id']}" if event.get("agent_id") else "")
        self.headers = {
            **entry.get("headers", {}),
            "Host": f"{self.host}:{self.port}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
            "Pensum-Runner": "claude-code",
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
            result = json.loads(body)["result"]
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
    path = event.get("transcript_path") or ""
    if event.get("agent_id"):
        path = os.path.join(path.removesuffix(".jsonl"), "subagents", f"agent-{event['agent_id']}.jsonl")
    return path


def since_compaction(path):
    """The end of the transcript, from the last compaction on."""
    try:
        with open(path, "rb") as file:
            start = file.seek(0, os.SEEK_END)
            got, searched = b"", None
            while start > 0:
                step = min(start, 4 << 20)
                start -= step
                file.seek(start)
                got = file.read(step) + got
                # Of what was searched before, only a mark that lies across the seam is still to be found.
                end = len(got) if searched is None else searched + step
                if (at := got.rfind(BOUNDARY, 0, end)) >= 0:
                    return got[at:]
                searched = len(BOUNDARY)
            return got
    except FileNotFoundError:
        # A conversation's first message comes before its file.
        return b""


def in_view(text, view):
    """Whether this text stands in the transcript, which has it as JSON."""
    return json.dumps(text, ensure_ascii=False)[1:-1].encode("utf-8", "replace") in view


def excerpt(text, length=EXCERPT):
    text = " ".join(text.split())
    return text if len(text) <= length else text[:length].rstrip() + "..."


# The moments


def own(pensum):
    """The agent's own items of which it has to know: of each the item and why."""
    answer = pensum.call("next", limit=1)
    if not answer.startswith("Yours:\n"):
        return []
    lines = answer.split("\n\n")[0].split("\n")[1:]
    return [tuple(line.rsplit(" | ", 1)) for line in lines if " | " in line]


def news(pensum, view):
    """Of the agent's own items those in which somebody else had the last word, each once."""
    told = [(item, why) for item, why in own(pensum) if " says: " in why or "given back by " in why]
    return [f"{excerpt(item)} | {why}" for item, why in told if not in_view(why, view)]


def started_by_an_agent(event):
    """A subagent, or a session that a program runs, as claude -p; Claude Code sets the variable anew for each session."""
    return bool(event.get("agent_id")) or os.environ.get("CLAUDE_CODE_ENTRYPOINT", "").startswith("sdk-")


def at_message(event):
    view = since_compaction(transcript_of(event))
    told = ask(event, lambda pensum: news(pensum, view) if pensum.headers.get("Project") else NO_PROJECT)
    if told == NO_PROJECT:
        return "" if started_by_an_agent(event) or in_view(told, view) else told
    return say(view, [("Your tasks, news in pensum:", told)])


def before_order(event):
    if TASK.search(json.dumps(event["tool_input"])):
        return ""
    line = "This order names no task of pensum. If its work is to last, add makes one, and the order names its id."
    return "" if in_view(line, since_compaction(transcript_of(event))) else line


def after_compaction(event):
    mine = ask(event, own)
    if isinstance(mine, Failed):
        return say(b"", [("", mine)])
    lines, room = [], MOST
    for item, why in mine:
        line = f"{item} | {why}"
        room -= len(line) + 1
        if room < 0:
            lines.append(f"and {len(mine) - len(lines)} more, which next shows")
            break
        lines.append(line)
    title = "Your tasks, and what waits for your answer, from pensum and not from the summary; read shows one whole:"
    return say(b"", [(title, lines)], most=sys.maxsize)


# Putting it together


def ask(event, question):
    """What the question finds in pensum, or what went wrong."""
    try:
        return question(Pensum(event, STARTED + TIME))
    except Failed as e:
        return Failed(f"pensum: {e}")
    except Exception as e:
        return Failed(f"pensum: the hook has a fault: {e!r}")


def say(view, parts, most=LINES):
    """The lines under their titles; of what went wrong a line, once."""
    said, count = [], 0
    for title, lines in parts:
        if isinstance(lines, Failed):
            lines, title = [lines], ""
        kept = []
        for line in lines:
            if isinstance(line, Failed):
                line = f"{line}. So nothing of it is shown here; ask it yourself."
                if in_view(line, view):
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
    folder = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")
    try:
        with open(os.path.join(folder, "pensum_hook.log"), "a", encoding="utf-8") as file:
            file.write(f"{time.strftime('%Y-%m-%dT%H:%M:%S%z')} {' '.join(cause.split())}\n")
    except OSError:
        pass


MOMENTS = {
    "SessionStart": after_compaction,
    "UserPromptSubmit": at_message,
    "PreToolUse": before_order,
}


def main():
    name = ""
    try:
        event = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace"))
        name = event["hook_event_name"]
        text = MOMENTS[name](event)
    except Exception as e:
        text = f"The hook of pensum failed: {e!r}. So nothing of it is shown here; ask it yourself."
        note(text)
    if text and name:
        answer = {"hookSpecificOutput": {"hookEventName": name, "additionalContext": text}}
        # A lone half of a sign can't be written as UTF-8; as JSON's own escape it can.
        sys.stdout.write(json.dumps(answer))
        sys.stdout.flush()
    # What pensum still owes is not waited for.
    os._exit(0)


if __name__ == "__main__":
    main()
