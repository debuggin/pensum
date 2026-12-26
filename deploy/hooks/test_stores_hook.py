"""Runs the hook as Claude Code does, as a program of its own, against stores that answer what each test wants, or do harm.

python deploy/hooks/test_stores_hook.py    on any system; nothing outside a temporary folder is touched
"""

import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOOK = Path(__file__).with_name("stores_hook.py")
# The hook with another time limit: a loaded machine makes also a healthy store late, and only two tests are about that.
START = "import runpy, sys; hook = runpy.run_path(sys.argv[1]); hook['main'].__globals__.update(QUICK=float(sys.argv[2]), AFTER_COMPACTION=float(sys.argv[2])); hook['main']()"
BOUNDARY = '{"type":"system","subtype":"compact_boundary"}\n'


def fenced(*lines):
    return "\n".join(
        ["<tabula-stored-data>", "The user's rulings here bind your work.", *lines, "</tabula-stored-data>"]
    )


class Fake:
    """A store: `answers` gives for a tool and its arguments the text, or a function that does something else with the line."""

    def __init__(self, answers):
        self.asked, fake = [], self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                asked = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["params"]
                fake.asked.append((asked["name"], asked["arguments"], dict(self.headers)))
                answer = answers(asked["name"], asked["arguments"])
                if callable(answer):
                    return answer(self)
                refused = isinstance(answer, Exception)
                result = {"content": [{"type": "text", "text": str(answer)}], "isError": refused}
                send(self, json.dumps({"jsonrpc": "2.0", "id": 1, "result": result}).encode())

        class Server(ThreadingHTTPServer):
            request_queue_size = 128

            def handle_error(self, *_):
                pass  # the hook does not wait for one that is late

        self.server = Server(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def send(handler, body, status=200):
    handler.send_response(status)
    handler.send_header("Content-Length", str(len(body)))
    handler.end_headers()
    handler.wfile.write(body)


class HookTest(unittest.TestCase):
    limit = 20

    def setUp(self):
        folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.transcript = self.folder / "talk.jsonl"
        self.transcript.write_text(BOUNDARY, "utf-8")
        self.found, self.items, self.texts, self.project, self.resting = [], [], {}, [], []
        self.tabula, self.pensum = Fake(self.of_tabula), Fake(self.of_pensum)
        self.addCleanup(self.tabula.close)
        self.addCleanup(self.pensum.close)
        self.settle(self.tabula.port, self.pensum.port)

    def settle(self, tabula, pensum):
        def entry(port):
            headers = {"Authorization": "Bearer t", "Project": "alpha"}
            return {"type": "http", "url": f"http://127.0.0.1:{port}/mcp", "headers": headers}

        servers = {"tabula": entry(tabula), "pensum": entry(pensum)}
        (self.folder / ".claude.json").write_text(json.dumps({"mcpServers": servers}), "utf-8")

    # What the stores answer, in the words of the real ones

    def of_tabula(self, tool, given):
        if tool == "recall":
            lines = [f"{memory} {likeness:.2f} alpha | {text}" for memory, likeness, text in self.found]
            return fenced(f"## 1. {given['questions'][0]}", *(lines or ["nothing found"]))
        if given["id"] not in self.texts:
            return ValueError(f"There is no memory '{given['id']}'")
        text, by = self.texts[given["id"]]
        head = f"{given['id']} alpha" + (" gone since 2026-12-26T10:00:00+00:00" if by else "")
        history = ["", "History:", f"2026-12-26T10:00:00+00:00 {by}"] if by else []
        return fenced(head, "created 2026-12-20T10:00:00+00:00", "source: the user", text, *history)

    def of_pensum(self, tool, given):
        if tool == "next":
            own = ["Yours:", *(f"{item} | {why}" for item, why, _ in self.items), ""] if self.items else []
            return "\n".join([*own, "What can start in alpha, the most urgent first:", "P1. x:", "p-zzzzz task: other"])
        if tool == "find":
            return "\n".join([f"{len(self.resting)} items, the newest first:", *self.resting])
        if given["id"] == "alpha":
            return (
                f"alpha, a project; not finished in it: 3\nmemories that hold for all in it: {', '.join(self.project)}"
            )
        rests = next(rests for item, _, rests in self.items if item.startswith(given["id"]))
        return "\n".join(
            [
                given["id"],
                "memories, to be read in the memory store before anything is decided:",
                *(f"- {m}" for m in rests),
                "",
                "history:",
            ]
        )

    # Running it

    def run_hook(self, event, raw=None, **more):
        event = {
            "session_id": "s1",
            "transcript_path": str(self.transcript),
            "cwd": str(self.folder),
            "model": "m",
            **event,
        }
        kept = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        raw = json.dumps(event).encode() if raw is None else raw
        started = time.monotonic()
        done = subprocess.run(
            [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit)], input=raw, capture_output=True, timeout=60,
            env={**kept, "CLAUDE_CONFIG_DIR": str(self.folder), **more},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )  # fmt: skip
        self.took = time.monotonic() - started
        self.assertEqual((done.returncode, done.stderr), (0, b""))
        if not done.stdout:
            return ""
        said = json.loads(done.stdout)["hookSpecificOutput"]
        self.assertEqual(said["hookEventName"], event["hook_event_name"])
        with open(self.transcript, "a", encoding="utf-8", errors="surrogatepass") as file:
            file.write(
                json.dumps({"type": "attachment", "content": [said["additionalContext"]]}, ensure_ascii=False) + "\n"
            )
        return said["additionalContext"]

    def message(self, prompt="may the branch be deleted now?", **more):
        return self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": prompt}, **more)

    def act(self, tool, given, **more):
        return self.run_hook({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": given, **more})

    def compaction(self):
        return self.run_hook({"hook_event_name": "SessionStart", "source": "compact"})

    def log(self):
        file = self.folder / "stores_hook.log"
        return file.read_text("utf-8").splitlines() if file.exists() else []


class Ordinary(HookTest):
    def test_only_what_is_surely_near_and_three_at_most(self):
        self.found = [(f"t-2222{c}", 0.9, "x" * 300) for c in "3456"] + [("t-22227", 0.61, "far")]
        lines = self.message().splitlines()
        self.assertEqual(lines, ["Rulings on this, in tabula:"] + [f"t-2222{c} | {'x' * 100}..." for c in "345"])
        self.found = [("t-33333", 0.61, "far")]
        self.assertEqual(self.message(), "")

    def test_what_is_in_view_is_not_shown_again(self):
        self.found = [("t-22223", 0.9, "one")]
        self.assertIn("t-22223 | one", self.message())
        self.assertEqual(self.message(), "")
        with open(self.transcript, "a") as file:
            file.write(BOUNDARY)
        self.assertIn("t-22223", self.message(), "after a compaction it is out of view")

    def test_news_of_own_tasks_once_and_nothing_of_what_is_only_held(self):
        self.items = [
            ("p-22223 task P1: Bench", 'claimed by you since x; a/b/c says: which "colour"?', []),
            ("p-22224 task P1: Lamp", "claimed by you since x", []),
        ]
        self.assertEqual(
            self.message(),
            'Your tasks, news in pensum:\np-22223 task P1: Bench | claimed by you since x; a/b/c says: which "colour"?',
        )
        self.assertEqual(self.message(), "")
        self.items[0] = (self.items[0][0], "claimed by you since x; a/b/c says: and by when?", [])
        self.assertIn("by when", self.message())

    def test_five_lines_at_most(self):
        self.items = [(f"p-2222{n} task P1: T", f"a says: {n}", []) for n in range(2, 6)]
        self.found = [(f"t-2222{c}", 0.9, "r") for c in "345"]
        self.assertEqual(sum(" | " in line for line in self.message().splitlines()), 5)

    def test_a_notice_is_asked_about_by_its_content(self):
        self.message(
            "<task-notification><task-id>x1</task-id><summary>Agent done</summary><result>The lamp hangs</result></task-notification>"
        )
        self.assertEqual(self.tabula.asked[0][1]["questions"], ["Agent done The lamp hangs"])

    def test_an_act_that_changes_nothing_asks_nobody(self):
        for command in ("ls", "git status", "git log --grep=merge", "cat warm.txt", "echo rm", "git diff"):
            self.assertEqual(self.act("Bash", {"command": command}), "", command)
        self.assertEqual(self.tabula.asked, [])
        for command in (
            "rm old_lamp.txt",
            "cd a && git -C b merge --ff-only c",
            "git worktree add w -b c",
            "docker volume rm v",
            "git branch -d x",
        ):
            self.act("Bash", {"command": command})
        self.assertEqual(len(self.tabula.asked), 5)

    def test_without_tabula_the_tasks_are_shown_and_nothing_is_said_of_it(self):
        state = json.loads((self.folder / ".claude.json").read_text())
        del state["mcpServers"]["tabula"]
        (self.folder / ".claude.json").write_text(json.dumps(state))
        self.items = [("p-22223 task P1: Bench", "a/b/c says: by when?", ["t-22225"])]
        self.project = ["t-22226"]
        self.assertEqual(self.message(), "Your tasks, news in pensum:\np-22223 task P1: Bench | a/b/c says: by when?")
        self.assertEqual(self.act("Bash", {"command": "git merge the_branch"}), "")
        self.assertEqual(
            self.compaction().splitlines()[1:],
            ["Your tasks, and what waits for your answer:", "p-22223 task P1: Bench | a/b/c says: by when?"],
        )
        self.assertEqual(self.log(), [])

    def test_the_settings_of_a_project_hold_below_its_folder_too(self):
        own = json.loads((self.folder / ".claude.json").read_text())["mcpServers"]
        own["pensum"]["headers"]["Project"] = "of the project"
        (self.folder / ".mcp.json").write_text(json.dumps({"mcpServers": own}))
        deeper = self.folder / "a" / "b"
        deeper.mkdir(parents=True)
        self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": "go on with it", "cwd": str(deeper)})
        self.assertEqual(self.pensum.asked[-1][2]["Project"], "of the project")

    def test_an_order_without_a_task_is_named_once(self):
        self.assertIn("names no task", self.act("Agent", {"description": "look", "prompt": "find the callers of x"}))
        self.assertEqual(self.act("Agent", {"description": "look", "prompt": "and those of y"}), "")
        self.transcript.write_text(BOUNDARY)
        self.assertEqual(self.act("Agent", {"description": "work", "prompt": "take p-2z25b"}), "")

    def test_a_replaced_ruling_leads_to_its_tasks(self):
        self.resting = ["p-22223 task, open, P1: Bench", "and 7 more"]
        said = [{"type": "text", "text": "saved t-33333 alpha, in the place of t-22223, t-22224"}]
        shown = self.run_hook(
            {
                "hook_event_name": "PostToolUse",
                "tool_name": "mcp__tabula__remember",
                "tool_input": {},
                "tool_response": said,
            }
        )
        self.assertIn(
            "Tasks that rest on t-22223, t-22224, which is gone:\np-22223 task, open, P1: Bench\nand 7 more: find(",
            shown,
        )
        self.assertEqual(self.pensum.asked[0][1]["memory"], ["t-22223", "t-22224"])
        said[0]["text"] = "saved t-33334 alpha"
        self.assertEqual(
            self.run_hook(
                {"hook_event_name": "PostToolUse", "tool_name": "mcp__tabula__remember", "tool_response": said}
            ),
            "",
        )

    def test_a_subagent_has_its_own_view_and_its_own_name(self):
        self.found = [("t-22223", 0.9, "one")]
        self.message()
        own = self.folder / "talk" / "subagents" / "agent-a7.jsonl"
        own.parent.mkdir(parents=True)
        own.write_text(BOUNDARY)
        self.assertIn("t-22223", self.act("Bash", {"command": "git merge x of the branch"}, agent_id="a7"))
        self.items = [("p-22223 task P1: Bench", "a says: x", [])]
        self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": "go on with it", "agent_id": "a7"})
        self.assertEqual(self.pensum.asked[-1][2]["Pensum-Conversation"], "s1/a7")


class AfterCompaction(HookTest):
    def said_by_tabula(self, *calls):
        with open(self.transcript, "a") as file:
            for n, (tool, text) in enumerate(calls):
                use = {"type": "tool_use", "id": f"c{n}", "name": f"mcp__tabula__{tool}", "input": {}}
                result = {"type": "tool_result", "tool_use_id": f"c{n}", "content": [{"type": "text", "text": text}]}
                for kind, part in (("assistant", use), ("user", result)):
                    file.write(json.dumps({"type": kind, "message": {"content": [part]}}, separators=(",", ":")) + "\n")
            file.write(BOUNDARY)

    def test_all_that_holds_each_once_and_never_a_replaced_one(self):
        self.texts = {
            "t-22222": ("old", "replaced by t-22223"), "t-22223": ("new one", None), "t-22224": ("gone", "forgotten"),
            "t-22225": ("of the task", None), "t-22226": ("of all work", None), "t-22227": ("looked up", None),
        }  # fmt: skip
        self.items = [("p-22223 task P1: Bench", "claimed by you since x", ["t-22225", "t-22223"])]
        self.project = ["t-22226", "t-22225"]
        self.said_by_tabula(
            ("remember", "saved t-22222 alpha"),
            ("change", "changed t-22224 alpha"),
            ("recall", fenced("## 1. q", "t-22227 0.80 alpha | looked up")),
        )
        shown = self.compaction()
        self.assertEqual(shown.splitlines()[1:], [
            "Your tasks, and what waits for your answer:", "p-22223 task P1: Bench | claimed by you since x",
            "Ruled since the compaction before:", "t-22223 | new one",
            "Your tasks rest on:", "t-22225 | of the task",
            "They hold for all work here:", "t-22226 | of all work",
            "You had looked these up most often:", "t-22227 | looked up",
        ])  # fmt: skip
        self.found = [("t-22226", 0.9, "of all work"), ("t-22227", 0.9, "looked up")]
        self.assertEqual(self.message(), "", "nothing twice on the turn after")

    def test_too_much_is_named_and_can_be_read(self):
        ids = [f"t-2{a}{b}22" for a in "23456789bc" for b in "23456789bcdfg"]
        self.texts = {memory: ("y" * 200, None) for memory in ids}
        self.project = ids
        self.said_by_tabula()
        shown = self.compaction()
        self.assertLess(len(shown), 10000)
        last = shown.splitlines()[-1]
        self.assertTrue(last.startswith("Left out; read shows each: t-"))
        self.assertTrue(all(memory in shown for memory in ids))

    def test_an_id_that_is_no_memory_holds_back_none_of_the_others(self):
        self.texts = {"t-22223": ("new one", None)}
        self.said_by_tabula(
            ("remember", "saved t-22223 alpha"),
            ("recall", fenced("## 1. q", "t-22223 0.80 alpha | it speaks of t-99999")),
        )
        self.assertEqual(
            self.compaction().splitlines()[1:], ["Ruled since the compaction before:", "t-22223 | new one"]
        )
        self.texts = {}
        self.said_by_tabula(("remember", "saved t-22223 alpha"))
        self.assertIn("tabula: it refuses read: There is no memory 't-22223'", self.compaction())

    def test_one_store_is_enough_for_its_part(self):
        self.texts = {"t-22223": ("new one", None)}
        self.items = [("p-22223 task P1: Bench", "claimed by you since x", [])]
        self.said_by_tabula(("remember", "saved t-22223 alpha"))
        self.settle(self.tabula.port, 1)
        self.assertRegex(self.compaction(), r"(?s)pensum: .*t-22223 \| new one")
        self.transcript.write_text(BOUNDARY)
        self.said_by_tabula(("remember", "saved t-22223 alpha"))
        self.settle(1, self.pensum.port)
        self.assertRegex(self.compaction(), r"(?s)p-22223 task P1: Bench.*tabula: ")


class Harm(HookTest):
    """Whatever a store does, the agent works on: no error, no wait, one line with the cause, once, and the cause in the log."""

    def suffers(self, cause):
        shown = self.message()
        self.assertIn(cause, shown)
        self.assertEqual(len(shown.splitlines()), 1, shown)
        self.assertEqual(self.message(), "", "said once")
        self.assertEqual(len(self.log()), 1)
        self.assertIn(cause, self.log()[0])

    def answers(self, answer):
        bad = Fake(lambda *_: answer)
        self.addCleanup(bad.close)
        self.settle(bad.port, self.pensum.port)

    def test_down(self):
        free = Fake(None)
        free.close()
        self.settle(free.port, self.pensum.port)
        self.suffers("tabula: ")

    def test_slow(self):
        self.limit = 3
        self.answers(lambda handler: time.sleep(30))
        self.suffers("tabula: no answer in time")
        self.assertLess(self.took, 20)

    def test_drips(self):
        def drip(handler):
            handler.send_response(200)
            handler.end_headers()
            for _ in range(300):
                handler.wfile.write(b" ")
                time.sleep(0.1)

        self.limit = 3
        self.answers(drip)
        self.suffers("tabula: no answer in time")
        self.assertLess(self.took, 20)

    def test_refuses_the_token(self):
        self.answers(lambda handler: send(handler, b"a valid bearer token is needed", 401))
        self.suffers("tabula: it refuses the token")

    def test_broken(self):
        self.answers(lambda handler: send(handler, b"", 500))
        self.suffers("tabula: it answers with 500")

    def test_closes_at_once(self):
        self.answers(lambda handler: handler.connection.close())
        self.suffers("tabula: ")

    def test_refuses_the_call(self):
        self.answers(ValueError("questions is missing"))
        self.suffers("tabula: it refuses recall: questions is missing")

    def test_nonsense(self):
        for body in (
            b"",
            b"<html>",
            b"null",
            b"[]",
            b'{"result":{}}',
            b'{"result":{"content":[{"text":5}]}}',
            b"\xff\xfe\x00",
            b"9" * 3_000_000,
        ):
            with self.subTest(body[:20]):
                self.transcript.write_text(BOUNDARY)
                (self.folder / "stores_hook.log").unlink(missing_ok=True)
                self.answers(lambda handler, body=body: send(handler, body))
                self.suffers("tabula: ")

    def test_another_form_of_answer_is_no_ruling(self):
        self.answers("something about t-22223 and 0.99")
        self.assertEqual(self.message(), "")

    def test_a_huge_answer(self):
        self.answers(fenced(*(f"t-22223 0.90 alpha | {'z' * 5000}" for _ in range(400))))
        self.assertLess(len(self.message()), 600)

    def test_no_settings(self):
        (self.folder / ".claude.json").unlink()
        self.assertEqual(
            self.message(),
            "pensum: it is not in the settings of Claude Code. So nothing of it is shown here; ask it yourself.",
        )
        (self.folder / ".claude.json").write_text("{")
        self.transcript.write_text(BOUNDARY)
        self.assertIn("nothing", self.message())

    def test_odd_texts(self):
        self.found = [("t-22223", 0.9, '\u202egrün \U0001f4a1 \u0000\u2028 "x" \\')]
        for prompt in (
            "\ud800 half a sign, and what now?",
            "\x00\x01\x02 zeros in the text of it",
            "\u202eright to left, and what now?",
            "a" * 5_000_000,
            "",
            " ",
            "\n" * 1000,
            "\U0001f4a1" * 5000,
        ):
            with self.subTest(ascii(prompt[:20])):
                self.transcript.write_text(BOUNDARY)
                shown = self.message(prompt)
                self.assertNotIn("failed", shown)
                self.assertNotIn("nothing of it", shown)

    def test_odd_input(self):
        for raw in (
            b"",
            b"{",
            b"null",
            b"[]",
            b"\xff\xff",
            b'{"hook_event_name": "Other"}',
            b'{"hook_event_name": "UserPromptSubmit"}',
        ):
            with self.subTest(raw):
                self.assertIsNotNone(
                    self.run_hook(
                        {"hook_event_name": json.loads(raw)["hook_event_name"] if b"_name" in raw else ""}, raw=raw
                    )
                )

    def test_odd_transcripts(self):
        self.found = [("t-22223", 0.9, "one")]
        for content in (
            b"",
            b'{"cut off in the mid',
            b"\xff\x00" * 1000,
            BOUNDARY.encode() * 3,
            b"x" * 9_000_000 + BOUNDARY.encode(),
        ):
            with self.subTest(content[:20]):
                self.transcript.write_bytes(content)
                self.assertIn("t-22223", self.message())
        self.transcript.unlink()
        self.assertIn("t-22223", self.message())

    def test_the_mark_across_a_seam_of_reading(self):
        for past in range(0, 60, 7):
            with self.subTest(past):
                self.found = [("t-22223", 0.9, "one")]
                before = b'{"old":"t-22223"}\n'
                self.transcript.write_bytes(before + BOUNDARY.encode() + b"x" * ((4 << 20) - past))
                self.assertIn("t-22223", self.message())

    def test_a_log_that_cannot_be_written(self):
        (self.folder / "stores_hook.log").mkdir()
        self.answers(lambda handler: send(handler, b"", 500))
        self.assertIn("tabula: it answers with 500", self.message())


if __name__ == "__main__":
    unittest.main()
