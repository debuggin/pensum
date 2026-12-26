"""Puts an MCP server into every agent of this machine, brings its entries up to date, or takes them out again.

  python agents.py show|put|out|ask NAME URL TOKEN READING_TOKEN TOOL ARGUMENTS [REPLACED]

show says what put would change; put changes it and then asks; out takes the entries of NAME out; ask makes each agent
call TOOL, one that only reads, with ARGUMENTS (JSON). TOKEN and READING_TOKEN name environment variables: Claude Code
gets the first, Codex and Antigravity the second. REPLACED is a server whose entries go.

It knows no server by itself, so any server that is reached over HTTP is put in with the same file. Each entry is cut
into the text of its file or out of it, and before anything is written both texts are read and compared: all but the
entry has to be the same. The file as it was before the first change is kept beside it.
"""

import difflib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

HOME = Path.home()
JSON = json.JSONDecoder()
SPACE = re.compile(r"\s*")


class Wrong(Exception):
    pass


# JSON, as text


def after_space(text, at):
    return SPACE.match(text, at).end()


def items(text, at):
    """The items of the object or list that begins at `at`: of each its key, where it begins, its value and its end."""
    found, place = [], after_space(text, at + 1)
    while text[place] not in "}]":
        start = place
        key = len(found)
        if text[at] == "{":
            key, place = JSON.raw_decode(text, place)
            place = after_space(text, after_space(text, place) + 1)
        end = JSON.raw_decode(text, place)[1]
        found.append((key, start, place, end))
        place = after_space(text, end)
        if text[place] == ",":
            place = after_space(text, place + 1)
    return found, place


def put_in(text, at, path, value, depth=1):
    """Puts the value at the path below the object or list that begins at `at`. The step None adds to a list."""
    there, close = items(text, at)
    step, rest = path[0], path[1:]
    for key, _, begin, end in there:
        if key == step and rest:
            return put_in(text, begin, rest, value, depth + 1)
        if key == step:
            return text[:begin] + written(text, value, depth) + text[end:]
    for inner in reversed(rest):
        value = [value] if inner is None else {inner: value}
    new = ("" if step is None else json.dumps(step) + ": ") + written(text, value, depth)
    line, unit = line_end(text), indent(text)
    if there:
        last = there[-1][3]
        return text[:last] + "," + line + unit * depth + new + text[last:]
    return text[: at + 1] + line + unit * depth + new + line + unit * (depth - 1) + text[close:]


def take_out(text, at, path):
    """Takes out what is at the path, and what holds it when nothing else is in there."""
    there, close = items(text, at)
    number = next(n for n, item in enumerate(there) if item[0] == path[0])
    _, start, begin, end = there[number]
    if path[1:]:
        shorter = take_out(text, begin, path[1:])
        if items(shorter, begin)[0]:
            return shorter
    if number:
        return text[: there[number - 1][3]] + text[end:]
    if len(there) > 1:
        return text[:start] + text[there[1][1] :]
    return text[: at + 1] + text[close:]


def written(text, value, depth):
    lines = json.dumps(value, indent=indent(text), ensure_ascii=False).split("\n")
    return (line_end(text) + indent(text) * depth).join(lines)


def indent(text):
    found = re.search(r'\n([ \t]+)"', text)
    return found[1] if found else "  "


def line_end(text):
    return "\r\n" if "\r\n" in text else "\n"


# The entries: of each kind of file what a server has in it, how that is put in, and how it is taken out


class Servers:
    """The object mcpServers, which Claude Code and Antigravity have."""

    read = staticmethod(json.loads)
    empty = "{}"

    def __init__(self, entry=None):
        self.entry = entry

    def take(self, text, name):
        if name in self.read(text).get("mcpServers", {}):
            text = take_out(text, text.index("{"), ["mcpServers", name])
        return text

    def put(self, text, name):
        if self.read(text).get("mcpServers", {}).get(name) == self.entry:
            return text
        return put_in(text, text.index("{"), ["mcpServers", name], self.entry)


class Hook:
    """The hook by which Claude Code tells a server which agent is about to call."""

    read = staticmethod(json.loads)
    empty = "{}"

    def __init__(self, url, token):
        self.hook = {
            "type": "http",
            "url": url,
            "headers": {"Authorization": f"Bearer ${token}"},
            "allowedEnvVars": [token],
        }

    def at(self, text, name):
        """Where the entry is. One with the same matcher that does something else is somebody else's."""
        for number, one in enumerate(self.read(text).get("hooks", {}).get("PreToolUse", [])):
            hooks = one.get("hooks", [])
            ours = len(hooks) == 1 and hooks[0].get("type") == "http" and hooks[0].get("url", "").endswith("/caller")
            if ours and one.get("matcher") == f"mcp__{name}__.*":
                return number, one
        return None, None

    def take(self, text, name):
        number, _ = self.at(text, name)
        return text if number is None else take_out(text, text.index("{"), ["hooks", "PreToolUse", number])

    def put(self, text, name):
        number, there = self.at(text, name)
        entry = {"matcher": f"mcp__{name}__.*", "hooks": [self.hook]}
        return text if there == entry else put_in(text, text.index("{"), ["hooks", "PreToolUse", number], entry)


class Codex:
    """The table of the server, and the line that has Codex show its tools from the start."""

    read = staticmethod(tomllib.loads)
    empty = ""
    SHOWN = ("features", "code_mode", "direct_only_tool_namespaces")

    def __init__(self, url, token):
        self.entry = {"url": url, "bearer_token_env_var": token}

    def shown(self, text):
        table = self.read(text)
        for step in self.SHOWN:
            table = table.get(step, {})
        return list(table)

    @staticmethod
    def table(lines, name):
        """From which line to which a table goes with those below it, without what is said above the next one."""
        head = re.compile(r"\s*\[\s*" + r"\s*\.\s*".join(f'"?{re.escape(step)}"?' for step in name) + r"\s*[\].]")
        start = next((n for n, line in enumerate(lines) if head.match(line)), None)
        if start is None:
            return None
        end = start + 1
        while end < len(lines) and (not lines[end].lstrip().startswith("[") or head.match(lines[end])):
            end += 1
        while end < len(lines) and re.match(r"\s*(#|$)", lines[end - 1]):
            end -= 1
        return start, end

    def cut(self, text, name):
        lines = text.splitlines(keepends=True)
        found = self.table(lines, name)
        if not found:
            return text
        start, end = found
        if start and not lines[start - 1].strip():
            start -= 1
        return "".join(lines[:start] + lines[end:])

    @staticmethod
    def add(text, *lines):
        line = line_end(text)
        return text + (line if text else "") + line.join(lines) + line

    def take(self, text, name):
        if name in self.read(text).get("mcp_servers", {}):
            text = self.cut(text, ("mcp_servers", name))
        shown = f"mcp__{name}"
        if shown in self.shown(text):
            if self.shown(text) == [shown]:
                text = self.cut(text, self.SHOWN[:2])
            else:
                text = self.in_list(
                    text, lambda inside: re.sub(rf',\s*"{shown}"|"{shown}"\s*,\s*', "", inside, count=1)
                )
        return text

    def in_list(self, text, change):
        return re.sub(
            rf"(?m)^([ \t]*{self.SHOWN[-1]}\s*=\s*\[)([^\]]*)\]", lambda m: m[1] + change(m[2]) + "]", text, count=1
        )

    def put(self, text, name):
        if self.read(text).get("mcp_servers", {}).get(name) != self.entry:
            new = [f"[mcp_servers.{name}]", *(f"{key} = {json.dumps(value)}" for key, value in self.entry.items())]
            lines = text.splitlines(keepends=True)
            if found := self.table(lines, ("mcp_servers", name)):
                lines[slice(*found)] = [line + line_end(text) for line in new]
                text = "".join(lines)
            else:
                text = self.add(text, *new)
        shown = f"mcp__{name}"
        mode = self.read(text).get("features", {}).get("code_mode")
        if shown in self.shown(text):
            return text
        if mode is None:
            return self.add(text, f"[{'.'.join(self.SHOWN[:2])}]", f'{self.SHOWN[-1]} = ["{shown}"]')
        if not self.shown(text):
            raise Wrong(f"{'.'.join(self.SHOWN[:2])} is there without {self.SHOWN[-1]}")
        return self.in_list(text, lambda inside: re.sub(r'(?<=")(?=[^"]*$)', f', "{shown}"', inside))


def without(kind, text, names):
    """What the file says beside the entries of these servers."""
    said = kind.read(text)

    def clean(table, *path):
        inner = table.get(path[0])
        if inner and path[1:]:
            clean(inner, *path[1:])
        if not inner:
            table.pop(path[0], None)

    if isinstance(kind, Hook):
        ours = [kind.at(text, name)[1] for name in names]
        hooks = said.get("hooks", {})
        hooks["PreToolUse"] = [one for one in hooks.get("PreToolUse", []) if one not in ours]
        clean(said, "hooks", "PreToolUse")
        return said
    servers = "mcp_servers" if isinstance(kind, Codex) else "mcpServers"
    for name in names:
        said.get(servers, {}).pop(name, None)
    clean(said, servers)
    if isinstance(kind, Codex):
        mode = said.get("features", {}).get("code_mode", {})
        if kind.SHOWN[-1] in mode:
            mode[kind.SHOWN[-1]] = [one for one in kind.shown(text) if one.removeprefix("mcp__") not in names]
        clean(said, *kind.SHOWN)
    return said


# The agents


class Agent:
    def __init__(self, name, program, files, call):
        self.name, self.program, self.files, self.call = name, program, files, call


def accounts():
    """The settings folders of Claude Code that somebody has set up, each with its state file."""
    for folder in sorted(HOME.glob(".claude*")):
        state = HOME / ".claude.json" if folder.name == ".claude" else folder / ".claude.json"
        if folder.is_dir() and state.is_file():
            if json.loads(state.read_text("utf-8")).get("hasCompletedOnboarding"):
                yield folder, state
            else:
                print(f"{folder}: not set up by anybody, left as it is")


def agents(server):
    """Those on this machine, and with Claude Code the projects that name a server themselves."""
    caller = server.url.removesuffix("/mcp") + "/caller"
    if program := shutil.which("claude"):
        entry = {"type": "http", "url": server.url, "headers": {"Authorization": f"Bearer ${{{server.token}}}"}}
        projects = {}
        for folder, state in accounts():
            files = [(state, Servers(entry)), (folder / "settings.json", Hook(caller, server.token))]
            yield Agent(f"Claude Code ({folder.name})", program, files, lambda ask, f=folder: claude(program, f, ask))
            for project in json.loads(state.read_text("utf-8")).get("projects", {}):
                file = Path(project) / ".mcp.json"
                if file.is_file():
                    projects[os.path.normcase(file.resolve())] = file.resolve()
        for file in projects.values():
            yield Agent(f"Claude Code in {file.parent}", None, [(file, Servers())], None)
    else:
        print("Claude Code: not on this machine")
    if program := shutil.which("codex"):
        folder = HOME / ".codex"
        files = [(folder / "config.toml", Codex(server.url, server.reading))]
        yield Agent("Codex", program, files, lambda ask: codex(program, folder, ask))
    else:
        print("Codex: not on this machine")
    if program := shutil.which("agy"):
        # It takes no variable in a header, so its own settings hold the token.
        entry = {"serverUrl": server.url, "headers": {"Authorization": f"Bearer {os.environ.get(server.reading, '')}"}}
        files = [(HOME / ".gemini" / "config" / "mcp_config.json", Servers(entry))]
        yield Agent("Antigravity", program, files, lambda ask: antigravity(program, ask))
    else:
        print("Antigravity: not on this machine")


# Asking each for a real call: what its own record says of it, never what the model says


def run(command, **more):
    kept = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ANTHROPIC_"))}
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        try:
            done = subprocess.run(
                command, cwd=folder, env=kept | more, stdin=subprocess.DEVNULL, capture_output=True, timeout=300,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )  # fmt: skip
        except subprocess.TimeoutExpired:
            raise Wrong("no end after 300 seconds") from None
    said = done.stdout.decode("utf-8", "replace").strip()
    lines = [json.loads(line) for line in said.splitlines() if line.startswith("{") and line.endswith("}")]
    return lines, (done.stderr.decode("utf-8", "replace").strip() or said)[-400:]


def words(content):
    if isinstance(content, str):
        return content
    return " ".join(part.get("text", "") for part in content or [] if isinstance(part, dict))


def claude(program, folder, ask):
    more = {} if folder.name == ".claude" else {"CLAUDE_CONFIG_DIR": str(folder)}
    command = [program, "-p", ask.prompt, "--model", "haiku", "--allowedTools", f"mcp__{ask.name}__{ask.tool}"]
    command += ["--output-format", "stream-json", "--verbose", "--include-hook-events", "--no-session-persistence"]
    lines, end = run(command, **more)
    calls, hooked = set(), None
    for line in lines:
        if line.get("subtype") == "hook_response" and line.get("hook_event") == "PreToolUse":
            hooked = line.get("outcome")
        content = line.get("message", {}).get("content") if line.get("type") in ("assistant", "user") else None
        for part in content if isinstance(content, list) else []:
            if part.get("type") == "tool_use" and part["name"] == f"mcp__{ask.name}__{ask.tool}":
                calls.add(part["id"])
            if part.get("type") == "tool_result" and part["tool_use_id"] in calls:
                if part.get("is_error"):
                    raise Wrong(words(part["content"]))
                if hooked != "success":
                    raise Wrong(f"the call was answered, but the hook before it was not: {hooked}")
                return words(part["content"])
    raise Wrong(f"it did not call; its last words: {end}")


def codex(program, folder, ask):
    lines, end = run(
        [program, "exec", "--json", "--ephemeral", "--skip-git-repo-check", ask.prompt], CODEX_HOME=str(folder)
    )
    for line in lines:
        item = line.get("item", {})
        if line.get("type") == "item.completed" and item.get("type") == "mcp_tool_call" and item["server"] == ask.name:
            result = item.get("result") or {}
            if item.get("error") or item.get("status") != "completed":
                raise Wrong(str(item.get("error") or words(result.get("content"))))
            return words(result.get("content"))
    raise Wrong(f"it did not call; its last words: {end}")


def antigravity(program, ask):
    lines, end = run([program, "-p", ask.prompt, "--print-timeout", "4m", "--output-format", "json"])
    if not lines:
        raise Wrong(end)
    record = HOME / ".gemini/antigravity-cli/brain" / lines[0]["conversation_id"]
    record = (record / ".system_generated/logs/transcript_full.jsonl").read_text("utf-8")
    steps = [json.loads(line) for line in record.splitlines()]
    for at, step in enumerate(steps):
        for number, called in enumerate(step.get("tool_calls") or [], at + 1):
            to = called["args"]
            if called["name"] == f"mcp_{ask.name}_{ask.tool}" or (to.get("ServerName"), to.get("ToolName")) == (
                ask.name,
                ask.tool,
            ):
                answer = steps[number]
                said = re.sub(r"^(\w+ At: .*\n)*", "", answer.get("content", ""))
                if answer["status"] != "DONE":
                    raise Wrong(said)
                return said
    raise Wrong(f"it did not call; its last words: {lines[0].get('response', '')[-400:]}")


class Server:
    def __init__(self, name, url, token, reading, tool, arguments):
        self.name, self.url, self.token, self.reading, self.tool = name, url, token, reading, tool
        self.prompt = (
            f"Call the tool {tool} of the MCP server {name} once, with exactly these arguments: {arguments} "
            "Call nothing else, and end with the first line of its answer."
        )


def show(path, old, new):
    print(f"{path}:")
    for line in list(difflib.unified_diff(old.splitlines(), new.splitlines(), n=0, lineterm=""))[2:]:
        print("  " + re.sub(r"Bearer (?!\$)[^\"']+", "Bearer <token>", line))


def change(act, path, kind, server, replaced):
    """Says what changes in the file, and changes it unless it is only to be shown. False when nothing does."""
    there = path.is_file()
    old = path.read_bytes().decode("utf-8") if there else kind.empty
    names = [name for name in (server.name, replaced) if name]
    try:
        # In a project's own file nothing is put; there only what is replaced goes.
        in_project = isinstance(kind, Servers) and not kind.entry
        new = old
        for name in names:
            if name == replaced or (act == "out" and not in_project):
                new = kind.take(new, name)
        if act != "out" and not in_project:
            new = kind.put(new, server.name)
        if without(kind, old, names) != without(kind, new, names):
            raise Wrong("more than the entry would change")
    except (ValueError, LookupError, AttributeError, TypeError, StopIteration, Wrong) as e:
        raise Wrong(f"{path}: left as it is, its form is not one that is known here: {e!r}") from e
    if new == old:
        return False
    show(path, old, new)
    if act == "show":
        return True
    # A project's file may hold a token, so the copy of it does not stay in the project.
    kept = path.with_name(f"{path.name}.before-{server.name}")
    if in_project:
        kept = HOME / ".claude" / (re.sub(r"\W", "-", str(path.parent)) + kept.name)
    if there and not kept.exists():
        shutil.copy2(path, kept)
    path.parent.mkdir(parents=True, exist_ok=True)
    fresh = path.with_name(f"{path.name}.new-{server.name}")
    fresh.write_bytes(new.encode("utf-8"))
    if there:
        shutil.copymode(path, fresh)
    os.replace(fresh, path)
    return True


def main():
    act, *given = sys.argv[1:]
    if act not in ("show", "put", "out", "ask"):
        raise Wrong(f"show, put, out or ask, not {act}")
    server, replaced = Server(*given[:6]), "".join(given[6:])
    missing = [name for name in sorted({server.token, server.reading}) if not os.environ.get(name)]
    if missing and act != "out":
        raise Wrong(f"not set in the environment: {', '.join(missing)}. The agents take the tokens from there")
    found = list(agents(server))
    if act != "ask":
        changed = [change(act, *file, server, replaced) for agent in found for file in agent.files]
        if not any(changed):
            print("nothing to change")
    if act in ("show", "out"):
        return 0
    silent = 0
    for agent in found:
        if agent.call:
            try:
                print(f"{agent.name}: answered: {agent.call(server).strip().splitlines()[0][:160]}", flush=True)
            except Wrong as e:
                silent += 1
                print(f"{agent.name}: NOT answered: {e}", flush=True)
    return 1 if silent else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    try:
        sys.exit(main())
    except Wrong as e:
        sys.exit(f"agents: {e}")
