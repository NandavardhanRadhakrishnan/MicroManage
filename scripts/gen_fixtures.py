#!/usr/bin/env python3
"""Generate MicroManage's synthetic fixture transcripts.

Every id, path and timestamp is invented and fixed, so running this twice gives
byte-identical files. The output is committed under
crates/micromanage-core/tests/fixtures/claude/. Tests never read a real ~/.claude.

The line shapes copy Claude Code 2.1.x transcripts: one line per content block
of an API response, each repeating the full usage; tool results as user lines;
subagents in <session>/subagents/agent-<id>.jsonl plus .meta.json.

Usage: python -I scripts/gen_fixtures.py [output_dir]
       python -I scripts/gen_fixtures.py --long N DIR

--long writes one recorded session of N steps, each with one Read, and a
compaction halfway, into DIR/projects. It is for checking the app by hand, and
leaves the committed fixtures alone.
"""

import hashlib
import json
import os
import shutil
import sys
from datetime import datetime, timedelta, timezone

VERSION = "2.1.317"
CWD = "/work/alpha"
BASE = datetime(2026, 11, 2, 9, 0, 0, tzinfo=timezone.utc)
OPUS, SONNET, HAIKU = "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"
SESSION_DAY = {}  # session id -> day offset, so sessions spread over weeks


def h(*parts, n=24):
    return hashlib.sha256("/".join(parts).encode()).hexdigest()[:n]


def uuid_of(*parts):
    x = h(*parts, n=32)
    return f"{x[:8]}-{x[8:12]}-{x[12:16]}-{x[16:20]}-{x[20:]}"


class Clock:
    def __init__(self, start):
        self.ms = 0
        self.start = start

    def adv(self, ms):
        self.ms += ms

    def iso(self):
        t = self.start + timedelta(milliseconds=self.ms)
        return t.strftime("%Y-%m-%dT%H:%M:%S.") + f"{t.microsecond // 1000:03d}Z"


class Transcript:
    """One .jsonl file: the top-level session (agent_id None) or a subagent."""

    def __init__(self, clock, session_id, agent_id=None, cwd=CWD, branch="main", version=VERSION):
        self.clock = clock
        self.session_id = session_id
        self.agent_id = agent_id
        self.cwd = cwd
        self.branch = branch
        self.version = version
        self.lines = []
        self.n = 0
        self.last_uuid = None

    # -- helpers -------------------------------------------------------------
    def _base(self, typ):
        self.n += 1
        u = uuid_of(self.session_id, self.agent_id or "main", str(self.n))
        d = {"parentUuid": self.last_uuid, "isSidechain": self.agent_id is not None}
        if self.agent_id:
            d["agentId"] = self.agent_id
        d.update({"type": typ, "uuid": u, "timestamp": self.clock.iso(), "userType": "external",
                  "entrypoint": "cli", "cwd": self.cwd, "sessionId": self.session_id,
                  "version": self.version, "gitBranch": self.branch})
        self.last_uuid = u
        return d

    def raw(self, obj):
        self.lines.append(json.dumps(obj, separators=(",", ":"), ensure_ascii=False))

    def meta_line(self, typ, **fields):
        """A metadata line that the parser must ignore."""
        self.raw({"type": typ, **fields, "sessionId": self.session_id})

    # -- conversation lines --------------------------------------------------
    def user(self, text, origin=None, is_meta=False):
        d = self._base("user")
        d["message"] = {"role": "user", "content": text}
        if is_meta:
            d["isMeta"] = True
        if origin:
            d["origin"] = origin
        self.raw(d)

    def response(self, key, model, blocks, usage, stop="tool_use", step=400, grow_output_from=None):
        """One API response written as one line per content block.

        Every line repeats the full usage. With grow_output_from, the earlier lines
        carry that smaller output count and only the last line has the final one,
        as happens in real transcripts.
        """
        mid = "msg_" + h(self.session_id, self.agent_id or "main", key)
        ids = []
        for i, b in enumerate(blocks):
            if i:
                self.clock.adv(step)
            d = self._base("assistant")
            u = dict(usage)
            if grow_output_from is not None and i < len(blocks) - 1:
                u["output_tokens"] = grow_output_from
            content = []
            if b[0] == "text":
                content = [{"type": "text", "text": b[1]}]
            elif b[0] == "thinking":
                content = [{"type": "thinking", "thinking": "", "signature": h(mid, str(i), n=40)}]
            elif b[0] == "tool_use":
                tid = "toolu_" + h(self.session_id, self.agent_id or "main", key, str(i))
                ids.append(tid)
                content = [{"type": "tool_use", "id": tid, "name": b[1], "input": b[2]}]
            last = i == len(blocks) - 1
            d["message"] = {"model": model, "id": mid, "type": "message", "role": "assistant",
                            "content": content, "stop_reason": stop if last else None,
                            "stop_sequence": None, "usage": usage_obj(u)}
            d["apiBlockIndex"] = i
            d["requestId"] = "req_" + h(mid, n=24)
            self.raw(d)
        return ids

    def result(self, tool_use_id, text, tool_use_result=None, permission="config", is_error=False):
        d = self._base("user")
        block = {"tool_use_id": tool_use_id, "type": "tool_result", "content": text}
        if is_error:
            block["is_error"] = True
        d["message"] = {"role": "user", "content": [block]}
        if tool_use_result is not None:
            d["toolUseResult"] = tool_use_result
        if permission == "config":
            d["permissionDecision"] = {"decision": "accept", "source": "config", "reasonType": "classifier"}
        elif permission == "user":
            d["permissionDecision"] = {"decision": "accept", "source": "user_temporary",
                                       "grantScope": "once", "reasonCode": "unknown"}
        self.raw(d)

    def system_turn(self, duration_ms):
        d = self._base("system")
        d.update({"subtype": "turn_duration", "durationMs": duration_ms, "isMeta": False})
        self.raw(d)

    def text(self):
        return "".join(line + "\n" for line in self.lines)


def usage_obj(u):
    out = {"input_tokens": u["input_tokens"],
           "cache_creation_input_tokens": u.get("cache_creation_input_tokens", 0),
           "cache_read_input_tokens": u.get("cache_read_input_tokens", 0),
           "output_tokens": u["output_tokens"]}
    if "thinking_tokens" in u:
        out["output_tokens_details"] = {"thinking_tokens": u["thinking_tokens"]}
    out.update({"service_tier": "standard",
                "cache_creation": {"ephemeral_1h_input_tokens": 0,
                                   "ephemeral_5m_input_tokens": u.get("cache_creation_input_tokens", 0)},
                "speed": "standard"})
    return out


def U(i, out, cw=0, cr=0, think=None):
    u = {"input_tokens": i, "output_tokens": out, "cache_creation_input_tokens": cw,
         "cache_read_input_tokens": cr}
    if think is not None:
        u["thinking_tokens"] = think
    return u


def agent_id(session, name):
    return "a" + h(session, name, n=16)


def meta(agent_type, description, tool_use_id, depth=1, background=False, finished=True,
         picked=SONNET):
    m = {"agentType": agent_type, "isBuiltIn": False, "description": description}
    if tool_use_id is not None:
        m["toolUseId"] = tool_use_id
    m.update({"spawnDepth": depth, "requestShape": "background" if background else "foreground",
              "requestNonInteractive": True, "pickedEffortModel": picked, "finished": finished})
    return m


def sync_agent_result(aid, description, prompt, model):
    return {"status": "completed", "isAsync": False, "agentId": aid, "description": description,
            "prompt": prompt, "resolvedModel": model, "outputFile": f"/tmp/claude/{aid}.output",
            "canReadOutputFile": True}


class Session:
    def __init__(self, project, session_id, day, cwd=CWD, branch="main"):
        self.project = project
        self.session_id = session_id
        self.clock = Clock(BASE + timedelta(days=day))
        self.main = Transcript(self.clock, session_id, cwd=cwd, branch=branch)
        self.subagents = []  # (agent_id, Transcript, meta)
        self.cwd = cwd
        self.branch = branch

    def child(self, name, meta_obj, version=VERSION):
        aid = agent_id(self.session_id, name)
        t = Transcript(self.clock, self.session_id, agent_id=aid, cwd=self.cwd, branch=self.branch,
                       version=version)
        self.subagents.append((aid, t, meta_obj))
        return aid, t

    def write(self, root):
        pdir = os.path.join(root, "projects", self.project)
        os.makedirs(pdir, exist_ok=True)
        write(os.path.join(pdir, self.session_id + ".jsonl"), self.main.text())
        for aid, t, m in self.subagents:
            sdir = os.path.join(pdir, self.session_id, "subagents")
            os.makedirs(sdir, exist_ok=True)
            write(os.path.join(sdir, f"agent-{aid}.jsonl"), t.text())
            if m is not None:
                write(os.path.join(sdir, f"agent-{aid}.meta.json"),
                      json.dumps(m, indent=2) + "\n")


def write(path, text):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


# ---------------------------------------------------------------------------
# Sessions
# ---------------------------------------------------------------------------

def s_orchestrator():
    """Foreground Agent + older Task spawn, split responses, detector cases."""
    s = Session("-work-alpha", "s-orchestrator", day=0)
    m = s.main
    m.meta_line("custom-title", customTitle="Review parser")
    m.user("Review the parser changes and add tests.", origin={"kind": "human"})
    s.clock.adv(3000)
    [read1] = m.response("m1", OPUS, [("thinking",), ("text", "Reading the parser first."),
                                      ("tool_use", "Read", {"file_path": "/work/alpha/src/parser.rs"})],
                         U(10, 120, cw=2000, think=40))
    s.clock.adv(200)
    m.result(read1, "fn parse() {}", {"type": "text", "file": {"filePath": "/work/alpha/src/parser.rs"}})
    m.meta_line("api-request", id=uuid_of("req", "1"), timestamp=s.clock.iso(), version=VERSION,
                params={"model": OPUS, "max_tokens": 128000})
    s.clock.adv(2000)
    [grep1] = m.response("m2", OPUS, [("tool_use", "Grep", {"pattern": "fn parse", "path": "/work/alpha/src"})],
                         U(5, 60, cr=2000))  # no thinking field: missing, not 0
    s.clock.adv(300)
    m.result(grep1, "src/parser.rs:1")
    s.clock.adv(4000)
    rev_prompt = "Review /work/alpha/src/parser.rs for bugs. Report findings."
    tw_prompt = "Write tests for the parser in /work/alpha/tests/parser_test.rs."
    spawn_rev, spawn_tw = m.response(
        "m3", OPUS,
        [("tool_use", "Agent", {"description": "Review parser changes", "subagent_type": "code-reviewer",
                                "prompt": rev_prompt}),
         ("tool_use", "Task", {"description": "Write parser tests", "subagent_type": "test-writer",
                               "prompt": tw_prompt})],
        U(5, 300, cr=2100, think=90), grow_output_from=7)
    t_spawn = s.clock.ms

    # code-reviewer: rediscovery of parser.rs, sibling overlap on lexer.rs, permission wait.
    rev_id, r = s.child("code-reviewer", meta("code-reviewer", "Review parser changes", spawn_rev,
                                              picked=HAIKU))
    s.clock.adv(500)
    r.user(rev_prompt)
    s.clock.adv(2500)
    [ra] = r.response("r1", SONNET, [("tool_use", "Read", {"file_path": "/work/alpha/src/parser.rs"})],
                      U(3, 80, cw=1500, think=20))
    s.clock.adv(150)
    r.result(ra, "fn parse() {}")
    s.clock.adv(1800)
    [rb] = r.response("r2", SONNET, [("tool_use", "Read", {"file_path": "/work/alpha/src/lexer.rs"})],
                      U(3, 70, cr=1500, think=15))
    s.clock.adv(150)
    r.result(rb, "fn lex() {}")
    s.clock.adv(2000)
    [rc] = r.response("r3", SONNET, [("tool_use", "Bash", {"command": "cargo test -p parser"})],
                      U(3, 50, cr=1600, think=10))
    s.clock.adv(20000)  # the user took 20 s to approve
    r.result(rc, "test result: ok", {"stdout": "test result: ok", "stderr": "", "interrupted": False},
             permission="user")
    s.clock.adv(3000)
    r.response("r4", SONNET, [("text", "Found 2 issues in parser.rs.")], U(3, 200, cr=1700, think=60),
               stop="end_turn")
    t_rev_end = s.clock.ms

    # test-writer ran in parallel; its clock starts back at the spawn.
    s.clock.ms = t_spawn
    tw_id, w = s.child("test-writer", meta("test-writer", "Write parser tests", spawn_tw))
    s.clock.adv(700)
    w.user(tw_prompt)
    s.clock.adv(2000)
    [wa] = w.response("w1", SONNET, [("tool_use", "Read", {"file_path": "/work/alpha/src/lexer.rs"})],
                      U(4, 90, cw=1400, think=30))
    s.clock.adv(120)
    w.result(wa, "fn lex() {}")
    s.clock.adv(3000)
    [wb] = w.response("w2", SONNET, [("tool_use", "Write", {"file_path": "/work/alpha/tests/parser_test.rs",
                                                            "content": "#[test] fn t() {}"})],
                      U(4, 400, cr=1400, think=50))
    s.clock.adv(100)
    w.result(wb, "File created")
    s.clock.adv(1500)
    w.response("w2b", SONNET, [("text", "Wrote 1 test.")], U(4, 30, cr=1500, think=5), stop="end_turn")
    t_tw_end = s.clock.ms

    s.clock.ms = t_tw_end + 50
    m.result(spawn_tw, "Wrote 1 test.", sync_agent_result(tw_id, "Write parser tests", tw_prompt, SONNET))
    s.clock.ms = t_rev_end + 50
    m.result(spawn_rev, "Found 2 issues in parser.rs.",
             sync_agent_result(rev_id, "Review parser changes", rev_prompt, SONNET))
    s.clock.adv(2500)
    # repeated work: the parent reads lexer.rs, which both children read.
    [read2] = m.response("m4", OPUS, [("tool_use", "Read", {"file_path": "/work/alpha/src/lexer.rs"})],
                         U(5, 40, cr=2600, think=10))
    s.clock.adv(100)
    m.result(read2, "fn lex() {}")
    s.clock.adv(2000)
    m.response("m5", OPUS, [("text", "Done: 2 issues, 1 test.")], U(5, 150, cr=2700, think=0), stop="end_turn")
    s.clock.adv(10)
    m.system_turn(s.clock.ms)
    m.meta_line("last-prompt", lastPrompt="Review the parser changes and add tests.", leafUuid=m.last_uuid)
    return s


def s_background():
    """Background spawn, task-notification wake, handback, coordinator message."""
    s = Session("-work-alpha", "s-background", day=2)
    m = s.main
    m.user("Update the docs in the background.", origin={"kind": "human"})
    s.clock.adv(2000)
    prompt = "Update README.md for the new parser API."
    [spawn] = m.response("b1", OPUS, [("tool_use", "Agent", {"description": "Update docs", "subagent_type": "doc-writer",
                                                             "prompt": prompt, "run_in_background": True})],
                         U(6, 90, cw=1800, think=20))
    aid = agent_id("s-background", "doc-writer")
    s.clock.adv(300)
    m.result(spawn, "Async agent launched successfully.",
             {"isAsync": True, "status": "async_launched", "agentId": aid, "description": "Update docs",
              "resolvedModel": HAIKU, "prompt": prompt, "outputFile": f"/tmp/claude/{aid}.output",
              "canReadOutputFile": True, "canContinueAgent": True})
    s.clock.adv(1500)
    m.response("b2", OPUS, [("text", "Started the doc writer.")], U(6, 20, cr=1800, think=0), stop="end_turn")
    t_parent_idle = s.clock.ms

    _, c = s.child("doc-writer", meta("doc-writer", "Update docs", spawn, background=True, picked=HAIKU))
    s.clock.ms = t_parent_idle - 1200
    c.user(prompt)
    s.clock.adv(2000)
    [ca] = c.response("d1", HAIKU, [("tool_use", "Read", {"file_path": "/work/alpha/README.md"})],
                      U(2, 60, cw=900, think=10))
    s.clock.adv(100)
    c.result(ca, "# Alpha")
    s.clock.adv(4000)
    [hb1] = c.response("d2", HAIKU, [("tool_use", "SubagentHandback", {"message": "README updated."})],
                       U(2, 40, cr=900, think=5))
    s.clock.adv(80)
    c.result(hb1, '{"success":true}', {"success": True, "message": "Delivered"})
    s.clock.adv(500)
    c.response("d3", HAIKU, [("text", "Handed back.")], U(2, 5, cr=950, think=0), stop="end_turn")
    t_hb1 = s.clock.ms

    # Parent wakes on the completion notice, then sends a follow-up.
    s.clock.ms = t_hb1 + 1000
    m.user(f"<task-notification>\n<task-id>{aid}</task-id>\n<status>completed</status>\n"
           f"<summary>README updated.</summary>\n</task-notification>",
           origin={"kind": "task-notification"})
    s.clock.adv(2500)
    [send] = m.response("b3", OPUS, [("tool_use", "SendMessage", {"to": aid, "message": "Also update CHANGELOG.md."})],
                        U(6, 50, cr=1900, think=10))
    s.clock.adv(200)
    m.result(send, "Message sent.", {"success": True, "message": "Message sent"})
    s.clock.adv(1000)
    m.response("b4", OPUS, [("text", "Asked for the changelog too.")], U(6, 15, cr=1950, think=0), stop="end_turn")
    t_parent_idle2 = s.clock.ms

    s.clock.ms = t_parent_idle2 - 500
    c.user("The coordinator sent a message while you were working:\nAlso update CHANGELOG.md.",
           origin={"kind": "coordinator"}, is_meta=True)
    s.clock.adv(2000)
    [cb] = c.response("d4", HAIKU, [("tool_use", "Edit", {"file_path": "/work/alpha/CHANGELOG.md",
                                                          "old_string": "", "new_string": "- parser"})],
                      U(2, 70, cr=1000, think=10))
    s.clock.adv(90)
    c.result(cb, "Edited")
    s.clock.adv(1500)
    [hb2] = c.response("d5", HAIKU, [("tool_use", "SubagentHandback", {"message": "CHANGELOG updated."})],
                       U(2, 30, cr=1100, think=5))
    s.clock.adv(80)
    c.result(hb2, '{"success":true}', {"success": True, "message": "Delivered"})
    s.clock.adv(400)
    c.response("d6", HAIKU, [("text", "Done.")], U(2, 4, cr=1150, think=0), stop="end_turn")
    t_hb2 = s.clock.ms

    s.clock.ms = t_hb2 + 800
    m.user(f"<task-notification>\n<task-id>{aid}</task-id>\n<status>completed</status>\n"
           f"<summary>CHANGELOG updated.</summary>\n</task-notification>",
           origin={"kind": "task-notification"})
    s.clock.adv(1800)
    m.response("b5", OPUS, [("text", "Docs and changelog are updated.")], U(6, 25, cr=2000, think=0), stop="end_turn")
    return s


def s_solo():
    """No subagents. A second human turn after a minute of waiting."""
    s = Session("-work-alpha", "s-solo", day=3)
    m = s.main
    m.user("What does lexer.rs do?", origin={"kind": "human"})
    s.clock.adv(1500)
    [r] = m.response("o1", SONNET, [("tool_use", "Read", {"file_path": "/work/alpha/src/lexer.rs"})],
                     U(8, 50, cw=1200, think=10))
    s.clock.adv(100)
    m.result(r, "fn lex() {}")
    s.clock.adv(2500)
    m.response("o2", SONNET, [("text", "It splits input into tokens.")], U(8, 120, cr=1200, think=30),
               stop="end_turn")
    s.clock.adv(60000)
    m.user("Thanks.", origin={"kind": "human"})
    s.clock.adv(1200)
    m.response("o3", SONNET, [("text", "You're welcome.")], U(8, 10, cr=1300, think=0), stop="end_turn")
    return s


def s_respawn():
    """The same agent type is spawned twice for the same work."""
    s = Session("-work-alpha", "s-respawn", day=9)
    m = s.main
    m.user("Review the parser.", origin={"kind": "human"})
    prompt = "Review /work/alpha/src/parser.rs for bugs."
    for k in ("1", "2"):
        s.clock.adv(2000)
        [sp] = m.response("p" + k, OPUS, [("tool_use", "Agent", {"description": "Review parser",
                                                                 "subagent_type": "code-reviewer",
                                                                 "prompt": prompt})],
                          U(5, 60, cw=1000 if k == "1" else 0, cr=0 if k == "1" else 1000, think=10))
        aid, c = s.child("code-reviewer-" + k, meta("code-reviewer", "Review parser", sp))
        s.clock.adv(400)
        c.user(prompt)
        s.clock.adv(3000)
        c.response("c" + k, SONNET, [("text", "Looks fine.")], U(3, 40, cw=800, think=10), stop="end_turn")
        s.clock.adv(50)
        m.result(sp, "Looks fine.", sync_agent_result(aid, "Review parser", prompt, SONNET))
    s.clock.adv(1500)
    m.response("p3", OPUS, [("text", "Reviewed.")], U(5, 10, cr=1100, think=0), stop="end_turn")
    return s


def s_nested():
    """Child spawns a grandchild (spawnDepth 2)."""
    s = Session("-work-alpha", "s-nested", day=10)
    m = s.main
    m.user("Plan the refactor.", origin={"kind": "human"})
    s.clock.adv(2000)
    plan_prompt = "Plan the lexer refactor."
    [sp] = m.response("n1", OPUS, [("tool_use", "Agent", {"description": "Plan refactor", "subagent_type": "planner",
                                                          "prompt": plan_prompt})],
                      U(5, 50, cw=1000, think=10))
    pid, p = s.child("planner", meta("planner", "Plan refactor", sp))
    s.clock.adv(300)
    p.user(plan_prompt)
    s.clock.adv(2000)
    res_prompt = "Find every caller of lex()."
    [sp2] = p.response("q1", SONNET, [("tool_use", "Agent", {"description": "Find callers",
                                                             "subagent_type": "researcher", "prompt": res_prompt})],
                       U(3, 40, cw=700, think=10))
    gid, g = s.child("researcher", meta("researcher", "Find callers", sp2, depth=2, picked=HAIKU))
    s.clock.adv(300)
    g.user(res_prompt)
    s.clock.adv(1500)
    [ga] = g.response("g1", HAIKU, [("tool_use", "Grep", {"pattern": "lex\\(", "path": "/work/alpha"})],
                      U(2, 30, cw=500, think=5))
    s.clock.adv(200)
    g.result(ga, "src/parser.rs:3")
    s.clock.adv(1000)
    g.response("g2", HAIKU, [("text", "One caller: parser.rs.")], U(2, 20, cr=500, think=0), stop="end_turn")
    s.clock.adv(50)
    p.result(sp2, "One caller: parser.rs.", sync_agent_result(gid, "Find callers", res_prompt, HAIKU))
    s.clock.adv(1500)
    p.response("q2", SONNET, [("text", "Plan: move lex() into its own module.")], U(3, 90, cr=800, think=20),
               stop="end_turn")
    s.clock.adv(50)
    m.result(sp, "Plan: move lex() into its own module.", sync_agent_result(pid, "Plan refactor", plan_prompt, SONNET))
    s.clock.adv(1000)
    m.response("n2", OPUS, [("text", "Here is the plan.")], U(5, 30, cr=1100, think=0), stop="end_turn")
    return s


def s_unfinished():
    """A background subagent that never finished."""
    s = Session("-work-alpha", "s-unfinished", day=16)
    m = s.main
    m.user("Run the long audit in the background.", origin={"kind": "human"})
    s.clock.adv(1500)
    prompt = "Audit every file under /work/alpha/src."
    [sp] = m.response("u1", OPUS, [("tool_use", "Agent", {"description": "Audit sources", "subagent_type": "auditor",
                                                          "prompt": prompt, "run_in_background": True})],
                      U(5, 50, cw=900, think=10))
    aid = agent_id("s-unfinished", "auditor")
    s.clock.adv(200)
    m.result(sp, "Async agent launched successfully.",
             {"isAsync": True, "status": "async_launched", "agentId": aid, "description": "Audit sources",
              "resolvedModel": SONNET, "prompt": prompt, "outputFile": f"/tmp/claude/{aid}.output",
              "canReadOutputFile": True, "canContinueAgent": True})
    s.clock.adv(800)
    m.response("u2", OPUS, [("text", "Audit started.")], U(5, 10, cr=900, think=0), stop="end_turn")
    _, c = s.child("auditor", meta("auditor", "Audit sources", sp, background=True, finished=False))
    s.clock.adv(-500)
    c.user(prompt)
    s.clock.adv(2000)
    [ca] = c.response("x1", SONNET, [("tool_use", "Glob", {"pattern": "**/*.rs", "path": "/work/alpha/src"})],
                      U(3, 30, cw=600, think=5))
    s.clock.adv(100)
    c.result(ca, "src/parser.rs\nsrc/lexer.rs")
    return s


def s_unknown_format():
    """A subagent file in an unknown format: no usage, version 9.0.0."""
    s = Session("-work-alpha", "s-unknown-format", day=17)
    m = s.main
    m.user("Check the build.", origin={"kind": "human"})
    s.clock.adv(1000)
    prompt = "Run the build and report."
    [sp] = m.response("k1", OPUS, [("tool_use", "Agent", {"description": "Check build", "subagent_type": "builder",
                                                          "prompt": prompt})],
                      U(5, 40, cw=800, think=10))
    aid, c = s.child("builder", meta("builder", "Check build", sp), version="9.0.0")
    s.clock.adv(300)
    c.user(prompt)
    s.clock.adv(1000)
    c.response("k2", SONNET, [("text", "Build is green.")], U(3, 20, cw=500, think=0), stop="end_turn")
    # Version 9.0.0 renamed usage: drop it from the assistant line.
    line = json.loads(c.lines[-1])
    line["message"]["token_usage"] = line["message"].pop("usage")
    c.lines[-1] = json.dumps(line, separators=(",", ":"))
    s.clock.adv(50)
    m.result(sp, "Build is green.", sync_agent_result(aid, "Check build", prompt, SONNET))
    s.clock.adv(800)
    m.response("k3", OPUS, [("text", "Build is green.")], U(5, 10, cr=800, think=0), stop="end_turn")
    return s


def s_truncated():
    """The file ends with half a JSON line."""
    s = Session("-work-alpha", "s-truncated", day=18)
    m = s.main
    m.user("Summarise parser.rs.", origin={"kind": "human"})
    s.clock.adv(1000)
    m.response("t1", SONNET, [("text", "It parses.")], U(4, 20, cw=600, think=0), stop="end_turn")
    s.clock.adv(30000)
    m.user("And lexer.rs?", origin={"kind": "human"})
    m.lines[-1] = m.lines[-1][: len(m.lines[-1]) // 2]
    return s


def s_orphan():
    """A subagent whose toolUseId matches no call in the parent."""
    s = Session("-work-alpha", "s-orphan", day=23)
    m = s.main
    m.user("Quick question about tests.", origin={"kind": "human"})
    s.clock.adv(1000)
    m.response("z1", SONNET, [("text", "Tests live in tests/.")], U(4, 20, cw=600, think=0), stop="end_turn")
    _, c = s.child("lost", meta("helper", "Lost spawn", "toolu_" + h("no-such-call")))
    s.clock.adv(200)
    c.user("Look for test helpers.")
    s.clock.adv(1000)
    c.response("z2", HAIKU, [("text", "None found.")], U(2, 10, cw=300, think=0), stop="end_turn")
    return s


def s_resumed(solo):
    """Starts with copies of the first two messages of s-solo (same ids)."""
    s = Session("-work-alpha", "s-resumed", day=24)
    m = s.main
    copied = 0
    for line in solo.main.lines:
        d = json.loads(line)
        if d.get("type") == "assistant" and copied < 2:
            d["sessionId"] = "s-resumed"
            m.raw(d)
            copied += 1
    s.clock.ms = 0
    m.user("Carry on with lexer.rs.", origin={"kind": "human"})
    s.clock.adv(1500)
    m.response("y1", SONNET, [("text", "Continuing.")], U(9, 30, cr=1300, think=0), stop="end_turn")
    return s


def s_worktree():
    """A session in a worktree project, with one subagent."""
    s = Session("-work-alpha--claude-worktrees-feature-x", "s-worktree", day=25,
                cwd="/work/alpha/.claude/worktrees/feature-x", branch="feature-x")
    m = s.main
    m.user("Review this branch.", origin={"kind": "human"})
    s.clock.adv(2000)
    prompt = "Review the feature-x branch."
    [sp] = m.response("f1", OPUS, [("tool_use", "Agent", {"description": "Review branch", "subagent_type": "code-reviewer",
                                                          "prompt": prompt})],
                      U(5, 50, cw=1000, think=10))
    aid, c = s.child("reviewer", meta("code-reviewer", "Review branch", sp))
    s.clock.adv(300)
    c.user(prompt)
    s.clock.adv(4000)
    c.response("f2", SONNET, [("text", "Branch looks good.")], U(3, 60, cw=700, think=15), stop="end_turn")
    s.clock.adv(50)
    m.result(sp, "Branch looks good.", sync_agent_result(aid, "Review branch", prompt, SONNET))
    s.clock.adv(1000)
    m.response("f3", OPUS, [("text", "Reviewed.")], U(5, 10, cr=1000, think=0), stop="end_turn")
    return s


def build():
    solo = s_solo()
    return [s_orchestrator(), s_background(), solo, s_respawn(), s_nested(), s_unfinished(),
            s_unknown_format(), s_truncated(), s_orphan(), s_resumed(solo), s_worktree()]


def digest(message):
    encoded = json.dumps(message, separators=(",", ":"), ensure_ascii=False, sort_keys=True)
    return hashlib.sha256(encoded.encode()).hexdigest()


def recorded(t, prefix, count, compact=None):
    """Writes `count` recorded steps. `compact` is the step after a compaction.

    With it, results also vary in size, the cache is cut a quarter of the way
    in, and every third call names a value from the result 1, 5 or 20 steps
    before."""
    def record(kind, **fields):
        t.raw(dict(t._base("api-request" + kind), **fields))

    def text(value):
        return {"type": "text", "text": value}

    prompt = "Check the files"
    t.user(prompt)
    first = {"role": "user", "content": [text("Reminder"), text(prompt)]}
    record("-blob", hash=digest(first), message=first)
    tail = [first]
    base, keep = None, 0
    for n in range(1, count + 1):
        key = prefix + str(n)
        t.clock.adv(1000)
        if n == 1 or key == "c4":
            tools = [{"name": name, "input_schema": {}} for name in ("Read", "Grep", "Agent")]
            if key == "c4":
                tools.pop()
            shape = {"system": [text("Review files")], "tools": tools}
            record("-shape", shapeHash=digest(shape), shape=shape)
        if key == "d4":
            keep = 1
        if key == "d6" or n == compact:
            t.raw(dict(t._base("system"), subtype="compact_boundary"))
            base, keep = None, 0
            tail = [{"role": "user", "content": "Earlier work"}]
            record("-blob", hash=digest(tail[0]), message=tail[0])
        if key == "g5":
            base, keep, tail = "g1", 1, []
        if key not in ("g2", "g3"):
            fields = {"base": base, "keep": keep} if base else {}
            last = keep + len(tail) - 1
            record("", id=key, querySource="agent", shapeHash=digest(shape),
                   params={"model": SONNET}, tail=["missing"] if key == "g4" else list(map(digest, tail)),
                   cacheControl=[{"path": ["system", 0], "value": {}},
                                 {"path": ["messages", last, "content", 0], "value": {}}], **fields)
            base, keep = key, last + 1
        names = ["Read"]
        if prefix == "a":
            names = ["Read", "Grep"] if n == 1 else []
        if prefix == "p":
            names = ["Agent"]
        calls = []
        results = []
        for i, name in enumerate(names or [None]):
            args = {"file_path": "demo.rs"}
            if compact and n % 3 == 0:
                args["offset_of"] = "mark_" + str(n - (1, 5, 20)[n // 3 % 3])
            if name == "Agent":
                args = {"subagent_type": "reviewer", "prompt": prompt, "description": "Review"}
            block = ("tool_use", name, args) if name else ("text", "Done")
            read = {"c2": 100, "c3": 200, "c5": 99}.get(key, 0)
            if compact:
                read = 0 if n == count // 4 else 100 * (n - (compact if n >= compact else 1))
            t.response(key + str(i), SONNET, [block], U(10, 20, 100, read),
                       stop="tool_use" if name else "end_turn")
            line = json.loads(t.lines.pop())
            line["message"]["id"] = "msg_" + key
            line["apiBlockIndex"] = i
            if key != "g2":
                line["requestRef"] = key
            calls.extend(line["message"]["content"])
            t.raw(line)
            if name:
                t.clock.adv(100)
                size = 200 + (n * 2657) % 6800 if compact else 0
                t.result(calls[-1]["id"], ("result " + key + (" mark_" + str(n) if compact else "")).ljust(size, "."))
                results.extend(json.loads(t.lines[-1])["message"]["content"])
        if prefix == "a" and n < count:
            t.user("continue")
            results.append(text("continue"))
        tail = [{"role": "assistant", "content": calls}, {"role": "user", "content": results}]
    return calls[0].get("id")


def lifetime_sessions():
    for name, prefix, count in [("short", "a", 3), ("cache", "c", 5), ("leave", "d", 6),
                                ("gaps", "g", 5), ("parent", "p", 1)]:
        session = Session("-work-beta", "l-" + name, 30, cwd="/work/beta")
        tool = recorded(session.main, prefix, count)
        if name == "parent":
            _, child = session.child("reviewer", meta("reviewer", "Review", tool))
            recorded(child, "r", 2)
        yield session


def references_session():
    """Values that the agent writes again later, and some that it does not."""
    session = Session("-work-beta", "l-refs", 30, cwd="/work/beta")
    t = session.main

    def record(kind, **fields):
        t.raw(dict(t._base("api-request" + kind), **fields))

    report = {"by_file": {"src/only.rs": 3},
              "files": [{"label": "Notice period", "path": "src/limits.rs"},
                        {"label": "Grace days", "path": "src/extra.rs"}],
              "ok": True, "pct": 71.4}
    steps = [
        ([("tool_use", "Read", {"file_path": "src/limits.rs"})],
         "fn burst_limit() {\nRATE_MAX = 4096\nplain words here\nretryAfter src/limits.rs"),
        ([("text", "burst_limit uses RATE_MAX."), ("tool_use", "mcp__ci__report", {"run": "run_77"})],
         json.dumps(report, separators=(",", ":"))),
        ([("text", "The Notice period is 71.45"),
          ("tool_use", "Edit", {"file_path": "src/limits.rs", "new_string": "8192", "old_string": "4096"})],
         "Updated src/limits.rs and src/only.rs"),
        ([("text", "Done")], None),
        ([("text", "RATE_MAX and 4096 stay")], None),
    ]
    shape = {"system": [{"type": "text", "text": "Review files"}],
             "tools": [{"name": name, "input_schema": {}} for name in ("Read", "Edit", "mcp__ci__report")]}
    prompt = "Check src/limits.rs"
    t.user(prompt)
    record("-shape", shapeHash=digest(shape), shape=shape)
    tail = [{"role": "user", "content": prompt}]
    base, keep = None, 0
    for n, (blocks, result) in enumerate(steps, 1):
        key = "f" + str(n)
        t.clock.adv(1000)
        if n == 5:
            t.raw(dict(t._base("system"), subtype="compact_boundary"))
            base, keep = None, 0
            tail = [{"role": "user", "content": "Earlier work on RATE_MAX"}]
            record("-blob", hash=digest(tail[0]), message=tail[0])
        last = keep + len(tail) - 1
        record("", id=key, querySource="agent", shapeHash=digest(shape), params={"model": SONNET},
               tail=list(map(digest, tail)),
               cacheControl=[{"path": ["system", 0], "value": {}},
                             {"path": ["messages", last, "content", 0], "value": {}}],
               **({"base": base, "keep": keep} if base else {}))
        base, keep = key, last + 1
        ids = t.response(key, SONNET, blocks, U(10, 20, 100, 0), stop="tool_use" if result else "end_turn")
        content = []
        for i in range(-len(blocks), 0):
            line = json.loads(t.lines[i])
            line["message"]["id"] = "msg_" + key
            line["requestRef"] = key
            content.extend(line["message"]["content"])
            t.lines[i] = json.dumps(line, separators=(",", ":"), ensure_ascii=False)
        tail = [{"role": "assistant", "content": content}]
        if result:
            t.clock.adv(100)
            t.result(ids[0], result)
            tail.append(json.loads(t.lines[-1])["message"])
    return session


class Recorder:
    """Writes one agent's steps with a recorded request before each, as
    `references_session` does, so that its context can be rebuilt."""

    def __init__(self, t, shape):
        self.t, self.shape = t, shape
        self.tail, self.base, self.keep = [], None, 0
        self.record("-shape", shapeHash=digest(shape), shape=shape)

    def record(self, kind, **fields):
        self.t.raw(dict(self.t._base("api-request" + kind), **fields))

    def user(self, text, origin=None, is_meta=False, sent=None):
        """`sent` is the request's copy when it differs from the transcript's,
        as a subagent's brief does: real requests end it with a line break."""
        self.t.user(text, origin=origin, is_meta=is_meta)
        message = json.loads(self.t.lines[-1])["message"]
        if sent is not None:
            message = {"role": "user", "content": [{"type": "text", "text": sent}]}
            self.record("-blob", hash=digest(message), message=message)
        self.tail.append(message)

    def step(self, key, blocks, results=()):
        """`results` has one (text, toolUseResult) per call, in order."""
        t = self.t
        t.clock.adv(1000)
        last = self.keep + len(self.tail) - 1
        self.record("", id=key, querySource="agent", shapeHash=digest(self.shape), params={"model": SONNET},
                    tail=list(map(digest, self.tail)),
                    cacheControl=[{"path": ["system", 0], "value": {}},
                                  {"path": ["messages", last, "content", 0], "value": {}}],
                    **({"base": self.base, "keep": self.keep} if self.base else {}))
        self.base, self.keep = key, last + 1
        ids = t.response(key, SONNET, blocks, U(10, 20, 100, 0), stop="tool_use" if results else "end_turn")
        content = []
        for i in range(-len(blocks), 0):
            line = json.loads(t.lines[i])
            line["message"]["id"] = "msg_" + key
            line["requestRef"] = key
            content.extend(line["message"]["content"])
            t.lines[i] = json.dumps(line, separators=(",", ":"), ensure_ascii=False)
        self.tail = [{"role": "assistant", "content": content}]
        for tid, (text, tur) in zip(ids, results):
            t.clock.adv(100)
            t.result(tid, text, tur)
            self.tail.append(json.loads(t.lines[-1])["message"])
        return ids


def handoff_session():
    """A parent that reads two files, briefs a background reviewer with values
    from them, gets a handback, sends a follow-up and gets a second handback.
    The reviewer repeats two of the parent's calls, and the parent repeats one
    of the reviewer's."""
    session = Session("-work-beta", "l-handoff", 30, cwd="/work/beta")
    shape = {"system": [{"type": "text", "text": "Review files"}],
             "tools": [{"name": name, "input_schema": {}}
                       for name in ("Read", "Grep", "Agent", "SendMessage", "SubagentHandback")]}
    p = Recorder(session.main, shape)
    limits = "fn burst_limit() {\nRATE_MAX = 4096\n}"
    callers = "src/limits.rs\nsrc/api/handler.rs"
    handler = "fn handle() {\nburst_limit()\n}"
    grep = {"pattern": "burst_limit", "path": "src"}
    brief = ("Review src/limits.rs and its caller src/api/handler.rs.\n"
             "Check burst_limit against RATE_MAX.\n"
             "Keep it short.")
    aid = agent_id("l-handoff", "reviewer")
    p.user("Review the rate limiter", origin={"kind": "human"})
    p.step("h1", [("tool_use", "Read", {"file_path": "src/limits.rs"})], [(limits, None)])
    p.step("h2", [("tool_use", "Grep", grep)], [(callers, None)])
    [spawn] = p.step("h3", [("tool_use", "Agent", {"subagent_type": "reviewer", "prompt": brief,
                                                   "description": "Review limits", "run_in_background": True})],
                     [("Async agent launched successfully.",
                       {"isAsync": True, "status": "async_launched", "agentId": aid, "description": "Review limits",
                        "resolvedModel": SONNET, "prompt": brief})])
    p.step("h4", [("text", "Started the reviewer.")])
    idle = session.clock.ms

    _, t = session.child("reviewer", meta("reviewer", "Review limits", spawn, background=True))
    session.clock.ms = idle - 3000
    c = Recorder(t, shape)
    c.user(brief)
    c.step("k1", [("tool_use", "Read", {"file_path": "src/limits.rs"})], [(limits, None)])
    c.step("k2", [("tool_use", "Grep", grep)], [(callers, None)])
    c.step("k3", [("tool_use", "SubagentHandback", {"message": "RATE_MAX is fine in src/limits.rs"})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("k4", [("text", "Handed back.")])
    back = session.clock.ms

    session.clock.ms = back + 1000
    p.user(f"<task-notification>\n<task-id>{aid}</task-id>\n<status>completed</status>\n"
           f"<summary>RATE_MAX is fine in src/limits.rs</summary>\n</task-notification>",
           origin={"kind": "task-notification"})
    p.step("h5", [("tool_use", "SendMessage", {"to": aid, "message": "Also check src/api/handler.rs line 9."})],
           [("Message sent.", {"success": True, "message": "Message sent"})])
    p.step("h6", [("text", "Asked for the handler too.")])
    idle = session.clock.ms

    session.clock.ms = idle - 500
    c.user("The coordinator sent a message while you were working:\nAlso check src/api/handler.rs line 9.",
           origin={"kind": "coordinator"}, is_meta=True)
    c.step("k5", [("tool_use", "Read", {"file_path": "src/api/handler.rs"})], [(handler, None)])
    c.step("k6", [("tool_use", "SubagentHandback", {"message": "src/api/handler.rs calls burst_limit once"})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("k7", [("text", "Done.")])
    back = session.clock.ms

    session.clock.ms = back + 800
    p.user(f"<task-notification>\n<task-id>{aid}</task-id>\n<status>completed</status>\n"
           f"<summary>src/api/handler.rs calls burst_limit once</summary>\n</task-notification>",
           origin={"kind": "task-notification"})
    p.step("h7", [("tool_use", "Read", {"file_path": "src/api/handler.rs"})], [(handler, None)])
    p.step("h8", [("text", "The limiter is fine.")])
    return session


def foreground_session():
    """A parent that briefs a foreground job-apply agent, as real runs do.
    The brief reaches the child's request with a line break added. The first
    handback arrives as the Agent call's result, the second after a follow-up
    as a task notification, and the third never arrives."""
    session = Session("-work-beta", "l-foreground", 30, cwd="/work/beta")
    shape = {"system": [{"type": "text", "text": "Apply to jobs"}],
             "tools": [{"name": name, "input_schema": {}}
                       for name in ("Read", "Agent", "SendMessage", "SubagentHandback")]}
    p = Recorder(session.main, shape)
    profile = "name: A. Person\nresume: cv/acme_2026.pdf\nnotice: 60 days"
    brief = ("Apply to Acme, Backend Engineer.\n"
             "Use cv/acme_2026.pdf and a 60 days notice period.\n"
             "Stop before Submit.")
    aid = agent_id("l-foreground", "job-apply")
    p.user("Apply to Acme and Globex", origin={"kind": "human"})
    p.step("f1", [("tool_use", "Read", {"file_path": "profile.md"})], [(profile, None)])
    [spawn] = p.step("f2", [("tool_use", "Agent", {"subagent_type": "job-apply", "prompt": brief,
                                                   "description": "Apply to Acme"})])
    start = session.clock.ms

    _, t = session.child("job-apply", meta("job-apply", "Apply to Acme", spawn))
    session.clock.ms = start + 500
    c = Recorder(t, shape)
    c.user(brief, sent=brief + "\n")
    c.step("j1", [("tool_use", "Read", {"file_path": "cv/acme_2026.pdf"})], [("PDF, 2 pages", None)])
    c.step("j2", [("tool_use", "SubagentHandback", {"message": "Acme: stopped at review, cv/acme_2026.pdf"})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("j3", [("text", "Handed back.")])
    back = session.clock.ms

    session.clock.ms = back + 500
    p.t.result(spawn, "Acme: stopped at review, cv/acme_2026.pdf",
               sync_agent_result(aid, "Apply to Acme", brief, SONNET))
    p.tail.append(json.loads(p.t.lines[-1])["message"])
    p.step("f3", [("tool_use", "SendMessage", {"to": aid, "message": "Now apply to Globex."})],
           [("Message sent.", {"success": True, "message": "Message sent"})])
    p.step("f4", [("text", "Asked for Globex.")])
    idle = session.clock.ms

    session.clock.ms = idle - 500
    c.user("The coordinator sent a message while you were working:\nNow apply to Globex.",
           origin={"kind": "coordinator"}, is_meta=True)
    c.step("j4", [("tool_use", "Read", {"file_path": "cv/globex_2026.pdf"})], [("PDF, 1 page", None)])
    c.step("j5", [("tool_use", "SubagentHandback", {"message": "Globex: stopped at review"})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("j6", [("text", "Done.")])
    back = session.clock.ms

    session.clock.ms = back + 800
    p.user(f"<task-notification>\n<task-id>{aid}</task-id>\n<status>completed</status>\n"
           f"<summary>Globex: stopped at review</summary>\n</task-notification>",
           origin={"kind": "task-notification"})
    p.step("f5", [("text", "Both are at review.")])
    end = session.clock.ms

    session.clock.ms = end + 1000
    c.step("j7", [("tool_use", "SubagentHandback", {"message": "Nothing else to apply to"})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    return session


def peer_session():
    """A parent whose job-apply agent's call result only says it started,
    though the call did not ask for the background. Each handback reaches the
    parent as another session's message: synthetic wrapper text, then the
    report, which `origin.handbackReportText` holds alone. A message from
    another session that is no handback comes between them."""
    session = Session("-work-beta", "l-peer", 30, cwd="/work/beta")
    shape = {"system": [{"type": "text", "text": "Apply to jobs"}],
             "tools": [{"name": name, "input_schema": {}}
                       for name in ("Read", "Agent", "SubagentHandback")]}
    p = Recorder(session.main, shape)
    brief = "Apply to Acme and Globex.\nUse cv/acme_2026.pdf for Acme.\nStop before Submit."
    aid = agent_id("l-peer", "job-apply")
    p.user("Apply to Acme and Globex", origin={"kind": "human"})
    [spawn] = p.step("p1", [("tool_use", "Agent", {"subagent_type": "job-apply", "prompt": brief,
                                                   "description": "Apply to jobs"})])
    start = session.clock.ms
    p.t.result(spawn, "Async agent launched successfully.",
               {"isAsync": True, "status": "async_launched", "agentId": aid, "description": "Apply to jobs",
                "prompt": brief, "outputFile": f"/tmp/claude/{aid}.output"})
    p.tail.append(json.loads(p.t.lines[-1])["message"])
    p.step("p2", [("text", "Started job-apply.")])
    idle = session.clock.ms

    _, t = session.child("job-apply", meta("job-apply", "Apply to jobs", spawn))
    session.clock.ms = start + 500
    c = Recorder(t, shape)
    c.user(brief, sent=brief + "\n")
    c.step("q1", [("tool_use", "Read", {"file_path": "cv/acme_2026.pdf"})], [("PDF, 2 pages", None)])
    first = "Acme: stopped at review, cv/acme_2026.pdf"
    c.step("q2", [("tool_use", "SubagentHandback", {"message": first})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("q3", [("tool_use", "Read", {"file_path": "cv/globex_2026.pdf"})], [("PDF, 1 page", None)])
    second = "Globex: stopped at review\nresume: cv/globex_2026.pdf"
    c.step("q4", [("tool_use", "SubagentHandback", {"message": second})],
           [('{"success":true}', {"success": True, "message": "Delivered"})])
    c.step("q5", [("text", "Done.")])
    back = session.clock.ms

    def peer(report):
        body = "A subagent sent a report. The report follows:\n  " + report.replace("\n", "\n  ")
        p.user(body, origin={"kind": "peer", "body": body, "handbackReportText": report}, is_meta=True)

    session.clock.ms = max(idle, back) + 500
    peer(first)
    p.step("p3", [("text", "Acme is at review.")])
    p.user("Another session says hello", origin={"kind": "peer", "body": "Another session says hello"},
           is_meta=True)
    p.step("p4", [("text", "Noted.")])
    peer(second)
    p.step("p5", [("text", "Globex is at review.")])
    return session


def long_session(steps):
    session = Session("-work-beta", "l-long", 30, cwd="/work/beta")
    recorded(session.main, "s", steps, compact=steps // 2 + 1)
    return session


def main():
    if sys.argv[1:2] == ["--long"]:
        if len(sys.argv) != 4 or not sys.argv[2].isdigit() or int(sys.argv[2]) < 2:
            sys.exit("Usage: gen_fixtures.py --long N DIR, where N is 2 or more")
        long_session(int(sys.argv[2])).write(sys.argv[3])
        return
    here = os.path.dirname(os.path.abspath(__file__))
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        here, "..", "crates", "micromanage-core", "tests", "fixtures", "claude")
    projects = os.path.join(out, "projects")
    if os.path.isdir(projects):
        shutil.rmtree(projects)
    for s in build():
        s.write(out)
    for s in [*lifetime_sessions(), references_session(), handoff_session(), foreground_session(), peer_session()]:
        s.write(os.path.join(out, "lifetime"))


if __name__ == "__main__":
    main()
