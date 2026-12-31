"""Runs the hook as Claude Code, Codex and Antigravity do, as a program of its own, against a server that answers what each test wants, or does harm.

python deploy/hooks/test_pensum_hook.py    on any system; nothing outside a temporary folder is touched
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

HOOK = Path(__file__).with_name("pensum_hook.py")
# The hook with another time limit: a loaded machine makes also a healthy server late, and only two tests are about that.
START = "import runpy, sys; hook = runpy.run_path(sys.argv[1]); hook['main'].__globals__.update(TIME=float(sys.argv[2])); hook['main']()"
BOUNDARY = '{"type":"system","subtype":"compact_boundary"}\n'


class Fake:
    """A server: `answers` gives for a tool and its arguments the text, or a function that does something else with the line."""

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
        self.items = []
        self.pensum, self.another = Fake(self.of_pensum), Fake(lambda *_: "")
        self.addCleanup(self.pensum.close)
        self.addCleanup(self.another.close)
        # Whatever happens, no other server hears of it.
        self.addCleanup(lambda: self.assertEqual(self.another.asked, []))
        self.settle(self.pensum.port)

    def settle(self, port):
        def entry(port):
            headers = {"Authorization": "Bearer t", "Project": "alpha"}
            return {"type": "http", "url": f"http://127.0.0.1:{port}/mcp", "headers": headers}

        servers = {"pensum": entry(port), "another": entry(self.another.port)}
        (self.folder / ".claude.json").write_text(json.dumps({"mcpServers": servers}), "utf-8")

    # What the server answers, in the words of the real one

    def of_pensum(self, tool, given):
        own = ["Yours:", *(f"{item} | {why}" for item, why in self.items), ""] if self.items else []
        return "\n".join([*own, "What can start in alpha, the most urgent first:", "P1. x:", "p-zzzzz task: other"])

    # Running it

    def run_hook(self, event, raw=None, args=(), **more):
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
            [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit), *args],
            input=raw, capture_output=True, timeout=60,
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

    def message(self, prompt="may the branch be deleted now?", agent=None):
        event = {"hook_event_name": "UserPromptSubmit", "prompt": prompt}
        return self.run_hook(event | ({"agent_id": agent} if agent else {}))

    def act(self, tool, given, **more):
        return self.run_hook({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": given, **more})

    def compaction(self):
        return self.run_hook({"hook_event_name": "SessionStart", "source": "compact"})

    def log(self):
        file = self.folder / "pensum_hook.log"
        return file.read_text("utf-8").splitlines() if file.exists() else []


class Ordinary(HookTest):
    def test_news_of_own_tasks_once_and_nothing_of_what_is_only_held(self):
        self.items = [
            ("p-22223 task P1: Bench", 'claimed by you since x; a/b/c says: which "colour"?'),
            ("p-22224 task P1: Lamp", "claimed by you since x"),
        ]
        self.assertEqual(
            self.message(),
            'Your tasks, news in pensum:\np-22223 task P1: Bench | claimed by you since x; a/b/c says: which "colour"?',
        )
        self.assertEqual(self.message(), "")
        self.items[0] = (self.items[0][0], "claimed by you since x; a/b/c says: and by when?")
        self.assertIn("by when", self.message())

    def test_news_with_prefixes(self):
        self.items = [
            ("p-22223 task P1: Bench", "a says: Lead? Which colour?"),
            ("p-22224 task P1: Lamp", "a says: Review ready"),
            ("p-22225 task P1: Table", "a says: Starting Review"),
            ("p-22226 task P1: Gate", "given back by b"),
        ]
        said = self.run_hook({"hook_event_name": "UserPromptSubmit"}, args=("--news", "Lead?", "Review"))
        self.assertIn("Lead? Which colour?", said)
        self.assertIn("Review ready", said)
        self.assertNotIn("Starting Review", said)
        self.assertIn("given back by b", said)
        self.assertEqual([call[0] for call in self.pensum.asked], ["next"])

    def test_news_without_prefixes(self):
        self.items = [("p-22223 task P1: Bench", "a says: Halfway")]
        self.assertIn("a says: Halfway", self.message())

    def test_return_and_replies_are_separate_news(self):
        def news(comment):
            self.items = [("p-22223 task P1: Bench", f"given back by a; b says: {comment}")]
            return self.run_hook({"hook_event_name": "UserPromptSubmit"}, args=("--news", "Lead?", "Review"))

        self.assertEqual(news("Starting"), "Your tasks, news in pensum:\np-22223 task P1: Bench | given back by a")
        self.assertEqual(news("Halfway"), "")
        for reply in ("Lead? Which colour?", "Review ready"):
            self.assertEqual(news(reply), f"Your tasks, news in pensum:\np-22223 task P1: Bench | b says: {reply}")
            self.assertEqual(news(reply), "")

    def test_five_lines_at_most(self):
        self.items = [(f"p-2222{n} task P1: T", f"a says: {n}") for n in range(2, 9)]
        self.assertEqual(sum(" | " in line for line in self.message().splitlines()), 5)

    def test_the_settings_of_a_project_hold_below_its_folder_too(self):
        own = json.loads((self.folder / ".claude.json").read_text())["mcpServers"]
        own["pensum"]["headers"]["Project"] = "of the project"
        (self.folder / ".mcp.json").write_text(json.dumps({"mcpServers": own}))
        deeper = self.folder / "a" / "b"
        deeper.mkdir(parents=True)
        self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": "go on with it", "cwd": str(deeper)})
        self.assertEqual(self.pensum.asked[-1][2]["Project"], "of the project")

    def test_a_folder_without_a_project_is_told_once_to_the_main_agent(self):
        settings = self.folder / ".claude.json"
        settings.write_text(settings.read_text().replace(', "Project": "alpha"', ""))
        event = {"hook_event_name": "UserPromptSubmit", "prompt": "go on"}
        self.assertEqual(self.run_hook(event, CLAUDE_CODE_ENTRYPOINT="sdk-cli"), "")
        self.assertEqual(self.message(agent="a7"), "")
        self.assertIn("header Project", self.run_hook(event, CLAUDE_CODE_ENTRYPOINT="cli"))
        self.assertEqual(self.message(), "", "said once")
        self.transcript.write_text(BOUNDARY)
        self.assertIn("header Project", self.message(), "again after a compaction")
        self.assertEqual(self.pensum.asked, [])

    def test_it_asks_nothing_for_an_order(self):
        self.act("Agent", {"description": "look", "prompt": "find the callers of x"})
        self.assertEqual(self.pensum.asked, [])

    def test_an_order_without_a_task_is_named_once(self):
        self.assertIn("names no task", self.act("Agent", {"description": "look", "prompt": "find the callers of x"}))
        self.assertEqual(self.act("Agent", {"description": "look", "prompt": "and those of y"}), "")
        self.transcript.write_text(BOUNDARY)
        self.assertEqual(self.act("Agent", {"description": "work", "prompt": "take p-2z25b"}), "")

    def test_a_subagent_has_its_own_view_and_its_own_name(self):
        self.items = [("p-22223 task P1: Bench", "a says: x")]
        self.message()
        own = self.folder / "talk" / "subagents" / "agent-a7.jsonl"
        own.parent.mkdir(parents=True)
        own.write_text(BOUNDARY)
        self.assertIn("p-22223", self.message(agent="a7"))
        self.assertEqual(self.pensum.asked[-1][2]["Pensum-Conversation"], "s1/a7")

    def run_concurrent(self, count, event, args=(), **more):
        event = {
            "session_id": "s1",
            "transcript_path": str(self.transcript),
            "cwd": str(self.folder),
            "model": "m",
            **event,
        }
        kept = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        raw = json.dumps(event).encode()
        env = {**kept, "CLAUDE_CONFIG_DIR": str(self.folder), **more}
        procs = [
            subprocess.Popen(
                [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit), *args],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )  # fmt: skip
            for _ in range(count)
        ]
        done = [None] * count

        def collect(i, proc):
            done[i] = (*proc.communicate(raw, timeout=60), proc.returncode)

        threads = [threading.Thread(target=collect, args=(i, proc)) for i, proc in enumerate(procs)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()

        results = []
        for out, err, code in done:
            self.assertEqual((code, err), (0, b""))
            if not out:
                results.append("")
            else:
                said = json.loads(out)["hookSpecificOutput"]
                self.assertEqual(said["hookEventName"], event["hook_event_name"])
                results.append(said["additionalContext"])
        return results

    def test_concurrent_messages_show_news_once(self):
        self.items = [
            ("p-22223 task P1: Bench", "given back by antigravity/m/c1; antigravity/m/c1 says: Halfway"),
            ("p-22224 task P1: Lamp", "given back by antigravity/m/c2; antigravity/m/c2 says: Partial"),
        ]
        barrier = threading.Barrier(4, timeout=15)
        original = self.of_pensum

        def held_reply(tool, given):
            barrier.wait()
            return original(tool, given)

        synced = Fake(held_reply)
        self.addCleanup(synced.close)
        self.settle(synced.port)

        outs = self.run_concurrent(4, {"hook_event_name": "UserPromptSubmit", "prompt": "notice"}, args=("--news", "Lead?", "Review"))
        self.assertEqual(sum("p-22223 task P1: Bench | given back by antigravity/m/c1" in text for text in outs), 1, outs)
        self.assertEqual(sum("p-22224 task P1: Lamp | given back by antigravity/m/c2" in text for text in outs), 1, outs)

        # Another message appended before the host writes the first hook's output still does not repeat it.
        self.settle(self.pensum.port)
        with open(self.transcript, "a", encoding="utf-8") as file:
            file.write('{"type":"user","content":"another notice"}\n')
        self.assertEqual(
            self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": "another"}, args=("--news", "Lead?", "Review")),
            "",
        )

        # After a real compaction, the news is shown again.
        with open(self.transcript, "a", encoding="utf-8") as file:
            file.write(BOUNDARY)
        after = self.run_hook({"hook_event_name": "UserPromptSubmit", "prompt": "after"}, args=("--news", "Lead?", "Review"))
        self.assertIn("p-22223 task P1: Bench | given back by antigravity/m/c1", after)

        # A new matching reply arriving under concurrent hooks is also shown once.
        self.items[0] = ("p-22223 task P1: Bench", "given back by antigravity/m/c1; antigravity/m/c1 says: Lead? Which?")
        barrier = threading.Barrier(4, timeout=15)
        self.settle(synced.port)
        outs = self.run_concurrent(4, {"hook_event_name": "UserPromptSubmit", "prompt": "reply"}, args=("--news", "Lead?", "Review"))
        self.assertEqual(sum("antigravity/m/c1 says: Lead? Which?" in text for text in outs), 1, outs)
        self.assertEqual(sum("given back by" in text for text in outs), 0, outs)

    def test_concurrent_orders_are_named_once(self):
        outs = self.run_concurrent(3, {"hook_event_name": "PreToolUse", "tool_name": "Agent", "tool_input": {"prompt": "look"}})
        self.assertEqual(sum("names no task" in text for text in outs), 1, outs)

    def test_unwritable_shown_dir_still_shows_news(self):
        # If the shown-state path cannot be created, the hook still runs and emits news without blocking or failing.
        self.items = [("p-22223 task P1: Bench", "a says: x")]
        (self.folder / "pensum_hook_shown").write_text("blocked", "utf-8")
        self.assertIn("p-22223", self.message())


class AfterCompaction(HookTest):
    def test_all_of_its_tasks_and_what_waits(self):
        self.assertEqual(self.compaction(), "", "it has none")
        self.items = [
            ("p-22223 task P1: Bench", "claimed by you since x"),
            ("p-22224 task P1: Lamp", "claimed by you since x; a/b/c says: by when?"),
        ]
        shown = self.compaction().splitlines()
        self.assertTrue(shown[0].startswith("Your tasks, and what waits for your answer, from pensum"))
        self.assertEqual(shown[1:], [" | ".join(item) for item in self.items])
        self.assertEqual(self.message(), "", "nothing twice on the turn after")

    def test_too_much_is_counted(self):
        self.items = [(f"p-22223 task P1: {n} {'y' * 200}", "claimed by you since x") for n in range(100)]
        shown = self.compaction()
        self.assertLess(len(shown), 10000)
        lines = shown.splitlines()
        self.assertEqual(lines[-1], f"and {100 - len(lines[1:-1])} more, which next shows")

    def test_a_server_that_is_down(self):
        self.settle(1)
        self.assertRegex(self.compaction(), r"^pensum: .*ask it yourself\.$")


class Harm(HookTest):
    """Whatever the server does, the agent works on: no error, no wait, one line with the cause, once, and the cause in the log."""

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
        self.settle(bad.port)

    def test_down(self):
        free = Fake(None)
        free.close()
        self.settle(free.port)
        self.suffers("pensum: ")

    def test_slow(self):
        self.limit = 3
        self.answers(lambda handler: time.sleep(30))
        self.suffers("pensum: no answer in time")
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
        self.suffers("pensum: no answer in time")
        self.assertLess(self.took, 20)

    def test_refuses_the_token(self):
        self.answers(lambda handler: send(handler, b"a valid bearer token is needed", 401))
        self.suffers("pensum: it refuses the token")

    def test_broken(self):
        self.answers(lambda handler: send(handler, b"", 500))
        self.suffers("pensum: it answers with 500")

    def test_closes_at_once(self):
        self.answers(lambda handler: handler.connection.close())
        self.suffers("pensum: ")

    def test_refuses_the_call(self):
        self.answers(ValueError("limit is wrong"))
        self.suffers("pensum: it refuses next: limit is wrong")

    def test_fails_at_the_call(self):
        body = {"jsonrpc": "2.0", "id": 1, "error": {"code": -32603, "message": "the store broke"}}
        self.answers(lambda handler: send(handler, json.dumps(body).encode()))
        self.suffers("pensum: it fails at next: the store broke")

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
                (self.folder / "pensum_hook.log").unlink(missing_ok=True)
                self.answers(lambda handler, body=body: send(handler, body))
                self.suffers("pensum: ")

    def test_a_huge_answer(self):
        self.answers("\n".join(["Yours:", *(f"p-22223 task P1: {'z' * 5000} | a says: x" for _ in range(400))]))
        self.assertLess(len(self.message()), 800)

    def test_another_form_of_answer_is_no_news(self):
        self.answers("something about p-22223 | a says: x")
        self.assertEqual(self.message(), "")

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
        self.items = [('p-22223 task P1: \u202egrün \U0001f4a1 \u0000\u2028 "x" \\', "a says: x")]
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
                self.assertIn("a says: x", shown)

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
        self.items = [("p-22223 task P1: Bench", "a says: x")]
        for content in (
            b"",
            b'{"cut off in the mid',
            b"\xff\x00" * 1000,
            BOUNDARY.encode() * 3,
            b"x" * 9_000_000 + BOUNDARY.encode(),
        ):
            with self.subTest(content[:20]):
                self.transcript.write_bytes(content)
                self.assertIn("p-22223", self.message())
        self.transcript.unlink()
        self.assertIn("p-22223", self.message())

    def test_the_mark_across_a_seam_of_reading(self):
        for past in range(0, 60, 7):
            with self.subTest(past):
                self.items = [("p-22223 task P1: Bench", "a says: x")]
                before = b'{"old":"a says: x"}\n'
                self.transcript.write_bytes(before + BOUNDARY.encode() + b"x" * ((4 << 20) - past))
                self.assertIn("p-22223", self.message())

    def test_a_log_that_cannot_be_written(self):
        (self.folder / "pensum_hook.log").mkdir()
        self.answers(lambda handler: send(handler, b"", 500))
        self.assertIn("pensum: it answers with 500", self.message())

    def test_concurrent_errors_are_shown_and_logged_once(self):
        barrier = threading.Barrier(3, timeout=15)

        def fail_together(handler):
            barrier.wait()
            send(handler, b"", 500)

        self.answers(fail_together)
        event = {"hook_event_name": "UserPromptSubmit", "session_id": "s1", "transcript_path": str(self.transcript), "cwd": str(self.folder), "model": "m", "prompt": "hi"}
        kept = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        env = {**kept, "CLAUDE_CONFIG_DIR": str(self.folder)}
        raw = json.dumps(event).encode()
        procs = [
            subprocess.Popen(
                [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )  # fmt: skip
            for _ in range(3)
        ]
        done = [None] * 3

        def collect(i, proc):
            done[i] = (*proc.communicate(raw, timeout=60), proc.returncode)

        threads = [threading.Thread(target=collect, args=(i, proc)) for i, proc in enumerate(procs)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()

        outs = []
        for out, err, code in done:
            self.assertEqual((code, err), (0, b""))
            outs.append(json.loads(out)["hookSpecificOutput"]["additionalContext"] if out else "")
        self.assertEqual(sum("pensum: it answers with 500" in text for text in outs), 1, outs)
        self.assertEqual(len(self.log()), 1)



class Elsewhere(HookTest):
    """In Codex and Antigravity, with their own settings, transcripts and answers."""

    def setUp(self):
        super().setUp()
        self.items = [("p-22223 task P1: Bench", "a says: x"), ("p-22224 task P1: Lamp", "claimed by you since x")]
        self.header, self.typed = 'Project = "alpha"', True
        self.transcript.write_text("")

    def of_pensum(self, tool, given):
        if "Project" not in self.pensum.asked[-1][2] and "project" not in given:
            return ValueError("project: say which: alpha or beta or gamma. Or set it once")
        return super().of_pensum(tool, given)

    def write(self, *records):
        with open(self.transcript, "a", encoding="utf-8") as file:
            file.writelines(json.dumps(record, separators=(",", ":"), ensure_ascii=False) + "\n" for record in records)

    def run_in(self, program, event):
        address = f"http://127.0.0.1:{self.pensum.port}/mcp"
        (self.folder / "config.toml").write_text(
            f'[mcp_servers.pensum]\nurl = "{address}"\n[mcp_servers.pensum.http_headers]\nAuthorization = "Bearer t"\n{self.header}\n'
        )
        config = self.folder / ".gemini" / "config"
        config.mkdir(parents=True, exist_ok=True)
        headers = {"Authorization": "Bearer t"} | ({"Project": "alpha"} if self.header else {})
        (config / "mcp_config.json").write_text(json.dumps({"mcpServers": {"pensum": {"serverUrl": address, "headers": headers}}}))
        home = {"CODEX_HOME": str(self.folder), "USERPROFILE": str(self.folder), "HOME": str(self.folder)}
        done = subprocess.run(
            [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit), program],
            input=json.dumps(event).encode(), capture_output=True, timeout=60, env={**os.environ, **home},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )  # fmt: skip
        self.assertEqual((done.returncode, done.stderr), (0, b""))
        return json.loads(done.stdout) if done.stdout else ""

    def codex(self, name="UserPromptSubmit", **more):
        event = {"hook_event_name": name, "transcript_path": str(self.transcript), "session_id": "s1", "model": "g"}
        if not self.transcript.exists() or not self.transcript.read_text():
            self.write({"type": "session_meta", "payload": {"originator": "codex-tui" if self.typed else "codex_exec", "source": "cli"}})
        said = self.run_in("codex", {**event, "cwd": str(self.folder), **more})
        if not said:
            return ""
        said = said["hookSpecificOutput"]
        self.assertEqual(said["hookEventName"], name)
        self.write({"type": "response_item", "payload": {"content": [{"text": said["additionalContext"]}]}})
        return said["additionalContext"]

    def antigravity(self, *records):
        own = self.folder / "brain" / "c1"
        own.mkdir(parents=True, exist_ok=True)
        (self.folder / "history.jsonl").write_text('{"conversationId":"%s"}' % ("c1" if self.typed else "c0"))
        self.write(*records)
        event = {"hookEventName": "PreInvocation", "transcriptPath": str(self.transcript), "artifactDirectoryPath": str(own)}
        said = self.run_in("antigravity", {**event, "conversationId": "c1", "rootConversationId": "c1", "cwd": str(self.folder)})
        if not said:
            return ""
        text = said["injectSteps"][0]["systemMessage"]["systemMessage"]
        self.write({"type": "SYSTEM_MESSAGE", "content": f"by a hook:\n{text}\n</SYSTEM_MESSAGE>"})
        return text

    WRITTEN = {"type": "USER_INPUT", "content": "<USER_REQUEST>\ngo on\n</USER_REQUEST>"}
    ANSWER = {"type": "PLANNER_RESPONSE", "content": "done"}

    def asked_as(self, *who):
        headers = self.pensum.asked[-1][2]
        self.assertEqual(tuple(headers[f"Pensum-{name}"] for name in ("Runner", "Model", "Conversation")), who)

    def test_codex_at_a_message_and_after_a_compaction(self):
        self.assertEqual(self.codex(), "Your tasks, news in pensum:\np-22223 task P1: Bench | a says: x")
        self.asked_as("codex", "g", "s1")
        self.assertEqual(self.codex(), "", "said once")
        self.write({"type": "compacted", "payload": {}})
        self.assertEqual(self.codex("SessionStart", source="compact").splitlines()[1:], [" | ".join(item) for item in self.items])
        self.assertEqual(self.codex(), "", "nothing twice on the turn after")
        self.codex("SessionStart", source="compact", agent_id="a7")
        self.asked_as("codex", "g", "a7")

    def test_codex_reads_the_project_of_a_folder(self):
        self.header = ""
        deeper = self.folder / "a" / "b"
        deeper.mkdir(parents=True)
        self.assertIn(".codex/config.toml", self.codex(cwd=str(deeper)))
        self.assertEqual(self.codex(cwd=str(deeper)), "", "said once")
        (self.folder / ".git").mkdir()
        for folder, name in ((self.folder, "beta"), (deeper, "gamma")):
            (folder / ".codex").mkdir()
            (folder / ".codex" / "config.toml").write_text(f'[mcp_servers.pensum.http_headers]\nProject = "{name}"\n')
        self.assertIn("p-22223", self.codex(cwd=str(deeper)))
        self.assertEqual(self.pensum.asked[-1][2]["Project"], "gamma")
        self.assertEqual(self.pensum.asked[-1][2]["Authorization"], "Bearer t")
        self.codex("SessionStart", cwd=str(deeper.parent))
        self.assertEqual(self.pensum.asked[-1][2]["Project"], "beta")

    def test_antigravity_before_the_model_is_asked(self):
        self.assertEqual(self.antigravity(self.WRITTEN), "Your tasks, news in pensum:\np-22223 task P1: Bench | a says: x")
        self.asked_as("antigravity", "not told", "c1")
        asked = len(self.pensum.asked)
        self.assertEqual(self.antigravity(self.ANSWER), "")
        self.assertEqual(len(self.pensum.asked), asked, "nobody wrote anything")
        self.assertEqual(self.antigravity(self.WRITTEN), "", "said once")
        # The compaction in the middle of the work comes after the hook, so the model answers once before the next one.
        shown = self.antigravity({"type": "CHECKPOINT", "content": "# Resuming"}, self.ANSWER)
        self.assertEqual(shown.splitlines()[1:], [" | ".join(item) for item in self.items])
        self.assertEqual(self.antigravity(self.WRITTEN), "", "nothing twice")
        self.items[0] = (self.items[0][0], "a says: y")
        message = "[Message] timestamp=1 sender=a priority=HIGH content=go on\n</SYSTEM_MESSAGE>"
        self.assertIn("a says: y", self.antigravity(self.ANSWER, {"type": "SYSTEM_MESSAGE", "content": message}))

    def test_antigravity_shows_the_tasks_without_a_project_too(self):
        self.header = ""
        said = self.antigravity(self.WRITTEN).splitlines()
        self.assertIn("name the project in each call", said[0])
        self.assertEqual(said[1:], ["Your tasks, news in pensum:", "p-22223 task P1: Bench | a says: x"])
        self.assertEqual(self.pensum.asked[-1][1], {"limit": 1, "project": "alpha"})
        self.assertEqual(self.antigravity(self.ANSWER, self.WRITTEN), "", "said once")
        self.assertIn("p-22224", self.antigravity({"type": "CHECKPOINT", "content": "# Resuming"}))

    def test_one_that_an_agent_started_is_not_told_to_set_the_project(self):
        self.header, self.typed = "", False
        self.assertEqual(self.codex(), "")
        self.assertEqual(self.codex(transcript_path=None), "")
        self.transcript.write_text("")
        self.assertEqual(self.antigravity(self.WRITTEN).splitlines()[0], "Your tasks, news in pensum:")

    def test_down(self):
        self.pensum.close()
        self.assertIn("pensum: ", self.codex())
        self.assertEqual(self.codex(), "", "said once")
        self.assertEqual(len(self.log()), 1)
        self.transcript.write_text("")
        self.assertIn("pensum: ", self.antigravity({"type": "CHECKPOINT", "content": "# Resuming"}, self.WRITTEN))
        self.assertEqual(self.antigravity(self.ANSWER, self.WRITTEN), "", "said once")

    def test_concurrent_hooks_in_codex_and_antigravity(self):
        self.items = [
            ("p-22223 task P1: Bench", "given back by a; a says: Halfway"),
            ("p-22224 task P1: Lamp", "given back by b; b says: Partial"),
        ]
        barrier = threading.Barrier(3, timeout=15)

        def held_reply(tool, given):
            barrier.wait()
            return HookTest.of_pensum(self, tool, given)

        synced = Fake(held_reply)
        self.addCleanup(synced.close)
        address = f"http://127.0.0.1:{synced.port}/mcp"
        (self.folder / "config.toml").write_text(
            f'[mcp_servers.pensum]\nurl = "{address}"\n[mcp_servers.pensum.http_headers]\nAuthorization = "Bearer t"\nProject = "alpha"\n'
        )
        config = self.folder / ".gemini" / "config"
        config.mkdir(parents=True, exist_ok=True)
        (config / "mcp_config.json").write_text(
            json.dumps({"mcpServers": {"pensum": {"serverUrl": address, "headers": {"Authorization": "Bearer t", "Project": "alpha"}}}})
        )
        home = {**os.environ, "CODEX_HOME": str(self.folder), "USERPROFILE": str(self.folder), "HOME": str(self.folder)}

        def launch(program, raw):
            procs = [
                subprocess.Popen(
                    [sys.executable, "-I", "-S", "-c", START, str(HOOK), str(self.limit), "--news", "Lead?", "Review", program],
                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=home,
                    creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                )  # fmt: skip
                for _ in range(3)
            ]
            done = [None] * 3

            def collect(i, proc):
                done[i] = (*proc.communicate(raw, timeout=60), proc.returncode)

            threads = [threading.Thread(target=collect, args=(i, proc)) for i, proc in enumerate(procs)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
            return done

        # Codex: 3 concurrent UserPromptSubmit runs
        self.write({"type": "session_meta", "payload": {"originator": "codex-tui", "source": "cli"}})
        codex_event = json.dumps({"hook_event_name": "UserPromptSubmit", "transcript_path": str(self.transcript), "session_id": "s1", "model": "g", "cwd": str(self.folder)}).encode()
        codex_outs = []
        for out, err, code in launch("codex", codex_event):
            self.assertEqual((code, err), (0, b""))
            codex_outs.append(json.loads(out)["hookSpecificOutput"]["additionalContext"] if out else "")
        self.assertEqual(sum("p-22223 task P1: Bench | given back by a" in text for text in codex_outs), 1, codex_outs)
        self.assertEqual(sum("p-22224 task P1: Lamp | given back by b" in text for text in codex_outs), 1, codex_outs)

        # Antigravity: 3 concurrent PreInvocation runs
        agy_transcript = self.folder / "agy.jsonl"
        agy_transcript.write_text(json.dumps(self.WRITTEN, separators=(",", ":")) + "\n", "utf-8")
        own = self.folder / "brain" / "c1"
        own.mkdir(parents=True, exist_ok=True)
        (self.folder / "history.jsonl").write_text('{"conversationId":"c1"}')
        barrier = threading.Barrier(3, timeout=15)
        agy_event = json.dumps({
            "hookEventName": "PreInvocation",
            "transcriptPath": str(agy_transcript),
            "artifactDirectoryPath": str(own),
            "conversationId": "c1",
            "rootConversationId": "c1",
            "cwd": str(self.folder),
        }).encode()
        agy_outs = []
        for out, err, code in launch("antigravity", agy_event):
            self.assertEqual((code, err), (0, b""))
            agy_outs.append(json.loads(out)["injectSteps"][0]["systemMessage"]["systemMessage"] if out else "")
        self.assertEqual(sum("p-22223 task P1: Bench | given back by a" in text for text in agy_outs), 1, agy_outs)
        self.assertEqual(sum("p-22224 task P1: Lamp | given back by b" in text for text in agy_outs), 1, agy_outs)


if __name__ == "__main__":
    unittest.main()
