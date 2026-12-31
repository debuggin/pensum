"""Puts servers into made-up settings of all agents, looks for every secret in all that is said, and for what is left.

python deploy/test_agents.py    on any system; nothing outside a temporary folder is touched

It takes the hooks beside it and made-up ones of each form there is.
"""

import itertools
import json
import os
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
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

    def say(self, act, folder, token, reading, replaced="", name="tried"):
        for file, value in (("token", token), ("reading", reading)):
            (self.bin / file).write_text(value + "\n", "utf-8")
        env = os.environ | {
            "HOME": str(self.home), "USERPROFILE": str(self.home), "NAMED": "a", "PYTHONIOENCODING": "ascii",
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
        }  # fmt: skip
        command = [sys.executable, "-B", str(HERE / "agents.py"), act, str(folder), name, "http://127.0.0.1:1/mcp"]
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
        return [HERE, *(folder / name for name in made)]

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


class NothingIsLeft(unittest.TestCase):
    """Several servers, each put in and taken out as if it were the only one."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.machine = Machine(self.folder, 2)
        self.home = self.machine.home
        self.first = self.files()

    def files(self):
        return {str(file.relative_to(self.home)): file.read_bytes() for file in self.home.rglob("*") if file.is_file()}

    def tool(self, name, hooks):
        """A server with these hooks, whose programs are only their names."""
        folder = self.folder / name
        (folder / "hooks").mkdir(parents=True, exist_ok=True)
        (folder / "hooks.json").write_text(json.dumps(hooks), "utf-8")
        (folder / "hooks" / f"{name}.py").write_text(name, "utf-8")
        return folder

    def act(self, act, name, token=None, replaced=""):
        said = self.machine.say(act, self.folder / name, token or f"Token-of-{name}", f"Reading-{name}", replaced, name)
        self.assertNotIn("Traceback", said)
        self.assertNotIn("agents: ", said)

    def three(self):
        for name in ("red", "green", "blue"):
            start = [{"type": "command", "command": "{python}", "args": [f"{{hooks}}/{name}.py", "{token}"]}]
            self.tool(name, {"Claude Code": {"SessionStart": [{"hooks": start}]}})

    def rounds(self):
        self.three()
        into = ("red", "green", "blue")
        for out in itertools.permutations(into):
            with self.subTest(out=out):
                for name in into:
                    self.act("put", name)
                inside = set(into)
                for name in out:
                    self.act("out", name)
                    inside.remove(name)
                    text = b"".join(self.files().values()).decode("utf-8")
                    for one in into:
                        self.assertEqual(
                            f"Token-of-{one}" in text or f"Reading-{one}" in text, one in inside, f"{one}, {name} out"
                        )
                self.assertEqual(self.files(), self.first)

    def test_files_are_as_before_and_no_copy_has_a_token_of_what_is_out(self):
        self.rounds()

    def test_hooks_that_the_tool_no_longer_has_go(self):
        start = {"type": "command", "command": "{python}", "args": ["{hooks}/red.py"]}
        now = {"Claude Code": {"PreToolUse": [{"matcher": "Bash", "hooks": [start]}]}}
        self.tool("red", now)
        self.act("put", "red")
        wanted = self.files()
        self.act("out", "red")
        kinds = [start | {"if": f"Bash({one} *)"} for one in ("git", "rm")]
        before = {"PreToolUse": [{"matcher": "Bash", "hooks": kinds}], "Stop": [{"hooks": [start]}]}
        self.tool("red", {"Claude Code": before})
        self.act("put", "red")
        self.tool("red", now)
        self.act("put", "red")
        self.assertEqual(self.files(), wanted)
        self.act("out", "red")
        self.assertEqual(self.files(), self.first)

    def test_files_that_were_made_here_go(self):
        for file in (".claude/settings.json", ".codex/config.toml", ".gemini/config/mcp_config.json"):
            (self.home / file).unlink()
        self.first = self.files()
        # The programs that stand for the agents say these files, and are not there to do it.
        self.rounds()

    def test_a_new_token_takes_the_place_of_the_old_one_in_every_copy(self):
        self.three()
        for name in ("red", "green"):
            self.act("put", name)
        self.act("put", "red", "Newer-token")
        self.assertNotIn(b"Token-of-red", b"".join(self.files().values()))

    def test_a_copy_goes_also_when_the_file_has_changed_since(self):
        self.three()
        self.act("put", "red")
        state = self.home / ".claude.json"
        state.write_text(json.dumps(json.loads(state.read_text("utf-8")) | {"more": 1}, indent=2), "utf-8")
        self.act("out", "red")
        self.assertEqual(set(self.files()), set(self.first))
        self.assertEqual(json.loads(state.read_text("utf-8"))["more"], 1)

    def test_the_copy_of_a_projects_file_goes_too(self):
        self.three()
        project = self.folder / "project"
        project.mkdir()
        (project / ".mcp.json").write_text(json.dumps({"mcpServers": {"old": OTHERS}}), "utf-8")
        self.machine.write(".claude.json", json.loads(self.first[".claude.json"]) | {"projects": {str(project): {}}}, 2)
        names = set(self.files())
        self.act("put", "red", replaced="old")
        self.assertTrue(any(".mcp.json.before-" in name for name in self.files()))
        self.act("out", "red")
        self.assertEqual(set(self.files()), names)

    def test_the_hooks_of_an_older_version_go(self):
        def start(program, **more):
            return {
                **more,
                "hooks": [{"type": "command", "command": "{python}", "args": ["-I", f"{{hooks}}/{program}"]}],
            }

        def hooks():
            return json.loads((self.home / ".claude/settings.json").read_text("utf-8")).get("hooks", {})

        theirs = [{"hooks": [{"type": "prompt", "prompt": "of somebody else"}]}]
        settings = json.loads(self.first[str(Path(".claude/settings.json"))]) | {"hooks": {"Stop": theirs}}
        self.machine.write(".claude/settings.json", settings, 2)
        self.first = self.files()
        old = {"PostToolUse": [start("one.py", matcher="a"), start("one.py", matcher="b")], "Stop": [start("one.py")]}
        self.tool("one", {"Claude Code": old})
        new = {"Earlier programs": ["one.py"], "Claude Code": {"Stop": [start("new.py")]}}
        for last in ("put", "out"):
            with self.subTest(last):
                self.tool("one", {"Claude Code": old})
                self.act("put", "one")
                self.tool("two", {"Claude Code": {"Stop": [start("two.py")]}})
                self.act("put", "two")
                (self.tool("one", new) / "hooks/new.py").write_text("new", "utf-8")
                self.act(last, "one")
                self.assertEqual(set(hooks()), {"Stop"})
                self.assertNotIn(
                    "one.py", "".join(file.read_text("utf-8") for file in self.home.rglob("settings.json*"))
                )
                self.assertEqual("new.py" in json.dumps(hooks()), last == "put")
                self.assertFalse((self.home / ".claude/hooks/one.py").exists())
                self.assertEqual((self.home / ".claude/hooks/new.py").exists(), last == "put")
                self.act("out", "one")
                self.act("out", "two")
                self.assertEqual(self.files(), self.first)

    def test_install_keeps_additions_to_hooks_across_all_agents(self):
        said = self.machine.say("put", HERE, "Write0123456789", "Read0123456789", name="tried")
        self.assertNotIn("Traceback", said)
        self.assertNotIn("agents: ", said)

        claude_path = self.home / ".claude/settings.json"
        claude = json.loads(claude_path.read_text("utf-8"))
        claude["hooks"]["UserPromptSubmit"][0]["hooks"][0]["args"] += ["--news", "Lead?", "Review"]
        claude["hooks"]["UserPromptSubmit"][0]["hooks"][0]["statusMessage"] = "checking"
        claude["hooks"]["PreToolUse"][0]["hooks"][0]["headers"]["X-Note"] = "kept"
        claude_path.write_text(json.dumps(claude, indent=2), "utf-8")

        codex_path = self.home / ".codex/hooks.json"
        codex = json.loads(codex_path.read_text("utf-8"))
        codex_hook = codex["hooks"]["UserPromptSubmit"][0]["hooks"][0]
        codex_hook["command"] = codex_hook["command"].replace(" codex", ' --news Lead? "In Review" codex')
        codex_hook["statusMessage"] = "checking"
        codex_path.write_text(json.dumps(codex, indent=2), "utf-8")

        agy_path = self.home / ".gemini/config/hooks.json"
        agy = json.loads(agy_path.read_text("utf-8"))
        agy_hook = agy["tried"]["PreInvocation"][0]
        agy_hook["command"] = agy_hook["command"].replace(" antigravity", ' --news Lead? "In Review" antigravity')
        agy_hook["statusMessage"] = "checking"
        agy_path.write_text(json.dumps(agy, indent=2), "utf-8")

        expected = self.files()
        shown = self.machine.say("show", HERE, "Write0123456789", "Read0123456789", name="tried")
        self.assertIn("nothing to change", shown)
        for _ in range(2):
            said = self.machine.say("put", HERE, "Write0123456789", "Read0123456789", name="tried")
            self.assertNotIn("Traceback", said)
            self.assertNotIn("agents: ", said)
            self.assertEqual(self.files(), expected)

        said = self.machine.say("put", HERE, "Write9876543210", "Read9876543210", name="tried")
        self.assertNotIn("Traceback", said)
        self.assertNotIn("agents: ", said)
        self.assertNotIn(b"Write0123456789", b"".join(self.files().values()))
        self.assertNotIn(b"Read0123456789", b"".join(self.files().values()))

        claude_now = json.loads(claude_path.read_text("utf-8"))
        self.assertEqual(claude_now["hooks"]["UserPromptSubmit"][0]["hooks"][0]["args"][-3:], ["--news", "Lead?", "Review"])
        self.assertEqual(claude_now["hooks"]["UserPromptSubmit"][0]["hooks"][0]["statusMessage"], "checking")
        self.assertEqual(claude_now["hooks"]["PreToolUse"][0]["hooks"][0]["headers"]["X-Note"], "kept")
        self.assertEqual(claude_now["hooks"]["PreToolUse"][0]["hooks"][0]["headers"]["Authorization"], "Bearer Write9876543210")

        codex_now = json.loads(codex_path.read_text("utf-8"))
        self.assertEqual(len(codex_now["hooks"]["UserPromptSubmit"]), 1)
        self.assertIn('--news Lead? "In Review" codex', codex_now["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"])
        self.assertEqual(codex_now["hooks"]["UserPromptSubmit"][0]["hooks"][0]["statusMessage"], "checking")

        agy_now = json.loads(agy_path.read_text("utf-8"))
        self.assertEqual(len(agy_now["tried"]["PreInvocation"]), 1)
        self.assertIn('--news Lead? "In Review" antigravity', agy_now["tried"]["PreInvocation"][0]["command"])
        self.assertEqual(agy_now["tried"]["PreInvocation"][0]["statusMessage"], "checking")

        after_rotate = self.files()
        self.machine.say("put", HERE, "Write9876543210", "Read9876543210", name="tried")
        self.assertEqual(self.files(), after_rotate)

        said = self.machine.say("out", HERE, "Write9876543210", "Read9876543210", name="tried")
        self.assertNotIn("Traceback", said)
        self.assertNotIn("agents: ", said)
        self.assertEqual(self.files(), self.first)

    def test_upgrade_updates_template_while_keeping_additions_and_cleans_earlier_codex(self):
        v1 = {
            "Claude Code": {
                "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "{python}", "args": ["-I", "{hooks}/red.py"], "timeout": 5}]}]
            },
            "Codex": {
                "UserPromptSubmit": [{"hooks": [{"type": "command", "command": '{python} -I "{hooks}/red.py" codex', "timeout": 5}]}]
            },
            "Antigravity": {
                "PreInvocation": [{"type": "command", "command": '{python} -I "{hooks}/red.py" antigravity', "timeout": 5}],
                "PreToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": "{python}", "args": ["-I", "{hooks}/red.py"], "timeout": 5}]}],
            },
        }
        v2 = {
            "Earlier programs": ["old.py"],
            "Claude Code": {
                "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "{python}", "args": ["-I", "-S", "{hooks}/red.py"], "timeout": 10}]}]
            },
            "Codex": {
                "UserPromptSubmit": [{"hooks": [{"type": "command", "command": '{python} -I -S "{hooks}/red.py" codex', "timeout": 10}]}]
            },
            "Antigravity": {
                "PreInvocation": [{"type": "command", "command": '{python} -I -S "{hooks}/red.py" antigravity', "timeout": 10}],
                "PreToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": "{python}", "args": ["-I", "-S", "{hooks}/red.py"], "timeout": 10}]}],
            },
        }
        self.tool("red", v1)
        self.act("put", "red")

        # Add user args on all three, plus an earlier Codex hook entry to be cleaned up on upgrade.
        claude_path = self.home / ".claude/settings.json"
        claude = json.loads(claude_path.read_text("utf-8"))
        claude["hooks"]["UserPromptSubmit"][0]["hooks"][0]["args"] += ["--news", "Lead?"]
        claude_path.write_text(json.dumps(claude, indent=2), "utf-8")

        codex_path = self.home / ".codex/hooks.json"
        codex = json.loads(codex_path.read_text("utf-8"))
        codex["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"] = codex["hooks"]["UserPromptSubmit"][0]["hooks"][0][
            "command"
        ].replace(" codex", " --news Lead? codex")
        codex["hooks"]["Stop"] = [{"hooks": [{"type": "command", "command": 'python -I "/old/old.py" codex'}]}]
        codex_path.write_text(json.dumps(codex, indent=2), "utf-8")

        agy_path = self.home / ".gemini/config/hooks.json"
        agy = json.loads(agy_path.read_text("utf-8"))
        agy["red"]["PreInvocation"][0]["command"] = agy["red"]["PreInvocation"][0]["command"].replace(
            " antigravity", " --news Lead? antigravity"
        )
        agy["red"]["PreToolUse"][0]["hooks"][0]["args"] += ["--news", "Lead?"]
        agy_path.write_text(json.dumps(agy, indent=2), "utf-8")

        self.tool("red", v2)
        self.act("put", "red")

        claude_now = json.loads(claude_path.read_text("utf-8"))["hooks"]["UserPromptSubmit"][0]["hooks"][0]
        self.assertEqual(claude_now["args"][:2], ["-I", "-S"])
        self.assertEqual(claude_now["args"][-2:], ["--news", "Lead?"])
        self.assertEqual(claude_now["timeout"], 10)

        codex_now = json.loads(codex_path.read_text("utf-8"))["hooks"]
        self.assertNotIn("Stop", codex_now)
        self.assertEqual(len(codex_now["UserPromptSubmit"]), 1)
        self.assertIn(" -I -S ", codex_now["UserPromptSubmit"][0]["hooks"][0]["command"])
        self.assertTrue(codex_now["UserPromptSubmit"][0]["hooks"][0]["command"].endswith(" --news Lead? codex"))
        self.assertEqual(codex_now["UserPromptSubmit"][0]["hooks"][0]["timeout"], 10)

        agy_now = json.loads(agy_path.read_text("utf-8"))["red"]
        self.assertIn(" -I -S ", agy_now["PreInvocation"][0]["command"])
        self.assertTrue(agy_now["PreInvocation"][0]["command"].endswith(" --news Lead? antigravity"))
        self.assertEqual(agy_now["PreInvocation"][0]["timeout"], 10)
        self.assertEqual(agy_now["PreToolUse"][0]["hooks"][0]["args"][:2], ["-I", "-S"])
        self.assertEqual(agy_now["PreToolUse"][0]["hooks"][0]["args"][-2:], ["--news", "Lead?"])

        self.act("out", "red")
        self.assertEqual(self.files(), self.first)


if __name__ == "__main__":
    unittest.main()
