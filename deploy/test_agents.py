"""Puts servers into made-up settings of all agents and looks for every secret in all that is said.

python deploy/test_agents.py    on any system; nothing outside a temporary folder is touched

It takes the hooks of Pensum, hooks of the two other forms there are, and those of Tabula and Forma when their clones lie
beside this one.
"""

import json
import os
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
BESIDE = [HERE.parent.parent / name / "deploy" for name in ("tabula", "forma")]
# What Claude Code, Codex and Antigravity are here: programs that say all their settings and fail.
LOUD = """import os, sys
from pathlib import Path
sys.stderr.reconfigure(encoding="utf-8")
home = Path.home()
for file in (".claude.json", ".codex/config.toml", ".gemini/config/mcp_config.json"):
    sys.stderr.write((home / file).read_text("utf-8"))
sys.exit(1)
"""
TOKENS = {
    "plain": ["Write0123456789abcdef", "Read0123456789abcdef", "Write9876543210fedcba", "Read9876543210fedcba"],
    # Every sign that a file or an address writes in another way, and a beginning like that of a placeholder.
    "odd": ['$w"r\\i/t+e=0123456789', "$r'e\\a/d+=0123456789é", '{w"9\\8/7+6=543210', "${r'9\\8/7+6=543210"],
    "short": ["w1", "r1", "w2", "r2"],
}
OTHERS = {
    "headers": {"X-Key": "header-of-another", "Authorization": "Bearer bearer-of-another"},
    "env": {"OLD_KEY": "variable-of-another", "N": "envsix"},
    "url": "http://user:password-of-another@127.0.0.1:1/mcp?key=address-of-another",
}
SECRETS_OF_OTHERS = [
    *("header-of-another", "bearer-of-another", "variable-of-another", "envsix"),
    *("password-of-another", "address-of-another", "last-of-another"),
]


class Machine:
    """A home folder with all agents, two accounts of Claude Code, and another server in every file."""

    def __init__(self, folder, indent):
        self.home, self.bin = folder / "home", folder / "bin"
        self.home.mkdir()
        self.bin.mkdir()
        (self.bin / "loud.py").write_text(LOUD, "utf-8")
        for name in ("claude", "codex", "agy"):
            if os.name == "nt":
                (self.bin / f"{name}.cmd").write_text(f'@"{sys.executable}" "{self.bin / "loud.py"}"\n', "utf-8")
            else:
                (self.bin / name).write_text(f'#!/bin/sh\nexec "{sys.executable}" "{self.bin / "loud.py"}"\n', "utf-8")
                (self.bin / name).chmod(0o755)
        for account in (".claude", ".claude-two"):
            self.write(f"{account}/settings.json", {"env": OTHERS["env"], "apiKey": "last-of-another"}, indent)
            state = ".claude.json" if account == ".claude" else f"{account}/.claude.json"
            self.write(
                state, {"hasCompletedOnboarding": True, "mcpServers": {"old": {"type": "http", **OTHERS}}}, indent
            )
        self.write(".gemini/config/mcp_config.json", {"mcpServers": {"old": OTHERS}}, indent)
        (self.home / ".codex").mkdir()
        (self.home / ".codex/config.toml").write_text(
            f'[mcp_servers.old]\nurl = "{OTHERS["url"]}"\nhttp_headers = {{ "X-Key" = "header-of-another" }}\n'
            "[mcp_servers.old.env]\nOLD_KEY = 'variable-of-another'\nN = \"envsix\"\n",
            "utf-8",
        )
        self.files = [file for file in self.home.rglob("*") if file.is_file()]

    def write(self, name, what, indent):
        (self.home / name).parent.mkdir(parents=True, exist_ok=True)
        (self.home / name).write_text(json.dumps(what, indent=indent), "utf-8")

    def say(self, act, folder, token, reading, replaced=""):
        for name, value in (("token", token), ("reading", reading)):
            (self.bin / name).write_text(value + "\n", "utf-8")
        env = os.environ | {
            "HOME": str(self.home), "USERPROFILE": str(self.home), "NAMED": "a", "PYTHONIOENCODING": "ascii",
            "FORMA_PROGRAM": "/forma", "FORMA_CREDENTIALS": "/credentials",
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
        }  # fmt: skip
        command = [sys.executable, "-B", str(HERE / "agents.py"), act, str(folder), "tried", "http://127.0.0.1:1/mcp"]
        command += [str(self.bin / "token"), str(self.bin / "reading"), "look", "{}", replaced]
        done = subprocess.run(command, env=env, capture_output=True, encoding="utf-8", check=False)
        return done.stdout + done.stderr


def forms(secret):
    return {secret, json.dumps(secret)[1:-1], json.dumps(secret, ensure_ascii=False)[1:-1]}


class NothingSecretIsSaid(unittest.TestCase):
    def tools(self, folder):
        start = [{"type": "command", "command": "{python}", "args": ["{hooks}/start.py", "${NAMED}"]}]
        tell = [{"type": "http", "url": "{server}/caller", "headers": {"Authorization": "Bearer {token}"}}]
        made = {
            "command": {"Claude Code": {"SessionStart": [{"hooks": start}]}},
            "every_agent": {
                "Claude Code": {"PreToolUse": [{"matcher": "mcp__{name}__.*", "hooks": tell}], "Stop": [{"hooks": start}]},
                "Codex": {"SessionStart": [{"hooks": start}]},
                "Antigravity": {"PreToolUse": [{"matcher": "*", "hooks": start}]},
            },
        }  # fmt: skip
        for name, hooks in made.items():
            (folder / name / "hooks").mkdir(parents=True)
            (folder / name / "hooks.json").write_text(json.dumps(hooks), "utf-8")
            (folder / name / "hooks/start.py").write_text("", "utf-8")
        return [HERE, *(folder / name for name in made), *(place for place in BESIDE if place.is_dir())]

    def test_no_token_in_show_put_ask_and_out(self):
        with tempfile.TemporaryDirectory() as tools:
            for tool in self.tools(Path(tools)):
                for kind, (token, reading, token2, reading2) in TOKENS.items():
                    for indent in (2, None):
                        with (
                            self.subTest(tool=tool.parent.name if tool.name == "deploy" else tool.name, kind=kind),
                            tempfile.TemporaryDirectory() as folder,
                        ):
                            self.all_acts(Machine(Path(folder), indent), tool, [token, reading], [token2, reading2])

    def all_acts(self, machine, tool, first, second):
        def written():
            return "".join(file.read_text("utf-8") for file in machine.files)

        secrets = {form for secret in first + second for form in forms(secret)}
        acts = [("show", first, "old"), ("put", first, ""), ("show", second, "")]
        acts += [("put", second, "old"), ("ask", second, ""), ("show", first, ""), ("out", first, "")]
        for act, (token, reading), replaced in acts:
            said = machine.say(act, tool, token, reading, replaced)
            self.assertNotIn("Traceback", said)
            self.assertRegex(said, "NOT answered" if act == "ask" else "<token>|only a token changes")
            words = said.replace("<token>", "").replace("<hidden>", "")
            # Where agents speak too, a short word may be anything.
            others = [one for one in SECRETS_OF_OTHERS if act in ("show", "out") or len(one) > 7]
            for secret in secrets.union(others):
                if len(secret) > 3:
                    self.assertNotIn(secret, words, act)
                else:
                    self.assertNotRegex(words, rf"Bearer {secret}|\"{secret}\"", act)
            if act == "put":
                # They do stand in the files, so there was something to hide.
                state = json.loads((machine.home / ".claude.json").read_text("utf-8"))
                self.assertEqual(state["mcpServers"]["tried"]["headers"]["Authorization"], f"Bearer {token}")
                codex = tomllib.loads((machine.home / ".codex/config.toml").read_text("utf-8"))
                self.assertEqual(codex["mcp_servers"]["tried"]["http_headers"]["Authorization"], f"Bearer {reading}")
        self.assertFalse(any(form in written() for form in secrets if len(form) > 3))

    def test_what_is_cut_leaves_no_half_of_a_token(self):
        with tempfile.TemporaryDirectory() as folder:
            machine = Machine(Path(folder), 2)
            token = "".join(f"{n:03}" for n in range(200))
            machine.say("put", HERE, token, token)
            said = machine.say("ask", HERE, token, token)
            self.assertIn("NOT answered", said)
            self.assertNotRegex(said, r"\d{9}")

    def test_a_changed_token_is_said_without_it(self):
        with tempfile.TemporaryDirectory() as folder:
            machine = Machine(Path(folder), 2)
            machine.say("put", HERE, "Write0123456789", "Read0123456789")
            self.assertIn("only a token changes", machine.say("show", HERE, "Write9876543210", "Read9876543210"))


if __name__ == "__main__":
    unittest.main()
