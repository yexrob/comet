#!/usr/bin/env python3
"""Writes a conversation for Comet's chat view, and checks one.

    from comet_chat import Chat
    chat = Chat("My Agent")
    chat.write("user", text="hi")

    python3 comet_chat.py check ~/.comet/chats/1234.jsonl
"""
import atexit
import json
import os
import sys
from pathlib import Path

ACTS = {"read", "search", "edit", "create", "run", "web", "delegate", "other"}
# For each event: the fields it must have, and those it may have.
EVENTS = {
    "hello": ({"agent"}, {"format", "cwd", "title"}),
    "user": ({"text"}, {"id", "images", "queued"}),
    "say": (set(), {"id", "text", "add", "done"}),
    "step": (set(), {"id", "act", "what", "why", "tool", "state", "output", "old", "new", "images"}),
    "state": ({"state"}, set()),
    "approve": ({"question"}, {"what", "allow", "deny"}),
    "question": ({"questions"}, {"id"}),
    "answer": ({"id", "answers"}, set()),
    "artifact": (set(), {"path", "url"}),
    "title": ({"text"}, set()),
    "cwd": ({"path"}, set()),
    "compacted": (set(), set()),
    "interrupted": (set(), set()),
    "clear": (set(), set()),
}


class Chat:
    """The conversation of one agent. Never raises: without the file the agent
    works on, and Comet shows its terminal."""

    def __init__(self, agent, pid=None, title=None, cwd=None):
        folder = Path(os.environ.get("COMET_CHATS") or Path.home() / ".comet" / "chats")
        self.path = folder / f"{pid or os.getpid()}.jsonl"
        self.file = None
        try:
            folder.mkdir(mode=0o700, parents=True, exist_ok=True)
            # One left by an earlier process of this number is not ours.
            self.path.unlink(missing_ok=True)
            self.file = os.open(self.path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_APPEND, 0o600)
        except OSError:
            return
        atexit.register(self.close)
        self.write("hello", format=1, agent=agent, cwd=cwd or os.getcwd(), title=title)

    def write(self, type, **fields):
        if self.file is None:
            return
        if isinstance(fields.get("output"), str):
            fields["output"] = fields["output"][-4000:]
        event = {"type": type, **{k: v for k, v in fields.items() if v is not None}}
        try:
            os.write(self.file, (json.dumps(event, ensure_ascii=False) + "\n").encode("utf-8", "replace"))
        except OSError:
            self.close()

    def close(self):
        if self.file is not None:
            os.close(self.file)
            self.file = None
            self.path.unlink(missing_ok=True)


def check(path):
    data = Path(path).read_bytes()
    bad = []
    if data and not data.endswith(b"\n"):
        bad.append("最后一行没有换行，Comet 会一直等它写完")
    waiting = None
    for n, raw in enumerate(data.splitlines(), 1):
        try:
            event = json.loads(raw)
        except ValueError as error:
            bad.append(f"第 {n} 行不是 JSON：{error}")
            continue
        kind = event.get("type") if isinstance(event, dict) else None
        if n == 1 and (kind != "hello" or len(raw) > 4000):
            bad.append("第 1 行必须是 hello，且不超过 4,000 字节")
        if kind not in EVENTS:
            bad.append(f"第 {n} 行：不认识的 type {kind!r}")
            continue
        must, may = EVENTS[kind]
        fields = set(event) - {"type"}
        for name in sorted(must - fields):
            bad.append(f"第 {n} 行：{kind} 缺少 {name}")
        for name in sorted(fields - must - may):
            bad.append(f"第 {n} 行：{kind} 没有 {name} 这个字段")
        if kind == "step" and event.get("act", "other") not in ACTS:
            bad.append(f"第 {n} 行：act 只能是 {'、'.join(sorted(ACTS))}")
        states = {"step": {"running", "done", "failed"}, "state": {"working", "idle", "waiting"}}.get(kind)
        if states and event.get("state", next(iter(states))) not in states:
            bad.append(f"第 {n} 行：state 只能是 {'、'.join(sorted(states))}")
        if kind == "say" and not {"text", "add"} & fields:
            bad.append(f"第 {n} 行：say 要有 text 或 add")
        if "images" in fields and not (isinstance(event["images"], list) and all(isinstance(p, str) for p in event["images"])):
            bad.append(f"第 {n} 行：images 要是路径的数组")
        if kind == "artifact" and not {"path", "url"} & fields:
            bad.append(f"第 {n} 行：artifact 要有 path 或 url")
        if kind == "approve":
            waiting = n
        elif kind in ("state", "interrupted", "clear"):
            waiting = None
        elif waiting and kind in ("say", "step", "user"):
            bad.append(f"第 {n} 行：第 {waiting} 行的 approve 之后还没有 state，卡片不会收起")
            waiting = None
    return bad


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] != "check":
        sys.exit(__doc__)
    found = check(sys.argv[2])
    print("\n".join(found) or "没有问题")
    sys.exit(bool(found))
