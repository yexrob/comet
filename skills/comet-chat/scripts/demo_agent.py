#!/usr/bin/env python3
"""A pretend agent for seeing Comet's chat view. It runs nothing, changes no
file of yours and does not use the network. Ctrl-C ends it."""
import os
import select
import sys
import termios
import time
import tty

from comet_chat import Chat


def line():
    """What is typed until Return; a paste is one line, whatever is in it."""
    text, pasted = b"", False
    while True:
        key = sys.stdin.buffer.raw.read(1)
        if key in (b"\x03", b"\x04", b""):
            raise KeyboardInterrupt
        if key == b"\r" and not pasted:
            return text.decode("utf-8", "replace").strip()
        if key in (b"\x7f", b"\x08"):
            text = text.decode("utf-8", "ignore")[:-1].encode()
            continue
        text += key
        if text.endswith(b"\x1b[200~"):
            text, pasted = text[:-6], True
        elif text.endswith(b"\x1b[201~"):
            text, pasted = text[:-6], False


def show(text):
    sys.stdout.write(text.replace("\n", "\r\n"))
    sys.stdout.flush()


def stopped(seconds):
    """Waits, unless Esc comes: the stop button of the phone. A paste also
    begins with that byte, but never is only that."""
    if not select.select([sys.stdin], [], [], seconds)[0]:
        return False
    return os.read(sys.stdin.fileno(), 64) == b"\x1b"


def turn(chat, said, n):
    chat.write("user", text=said)
    chat.write("state", state="working")
    chat.write("step", id=f"r{n}", act="read", what="src/checkout.css", state="done")
    chat.write("approve", question="要运行这个命令吗？", what="npm test", allow="y", deny="n")
    show("\n要运行 npm test 吗？(y/n) ")
    while (key := sys.stdin.buffer.raw.read(1)) not in (b"y", b"n"):
        if key == b"\x03":
            raise KeyboardInterrupt
    chat.write("state", state="working")
    if key == b"n":
        chat.write("step", id=f"t{n}", act="run", what="npm test", state="failed", output="没有批准")
        answer = "好的，没有运行。要怎么改？"
    else:
        chat.write("step", id=f"t{n}", act="run", what="npm test", why="跑一遍测试", state="running")
        if stopped(4 if "慢" in said else 1):
            chat.write("step", id=f"t{n}", state="failed", output="已停止")
            chat.write("interrupted")
            chat.write("state", state="idle")
            return show("\n已停止\n")
        chat.write("step", id=f"t{n}", state="done", output="12 passed")
        answer = f"收到：**{said}**\n\n测试 12/12 通过。"
    for at in range(0, len(answer), 6):
        chat.write("say", id=f"m{n}", add=answer[at : at + 6], done=at + 6 >= len(answer))
        time.sleep(0.1)
    chat.write("state", state="idle")
    show(f"\n{answer}\n")


def main():
    chat = Chat("示例 Agent", title="试一试聊天界面")
    before = termios.tcgetattr(sys.stdin)
    try:
        tty.setraw(sys.stdin)
        show("示例 Agent：在 Comet 里打开这个分屏，或直接在这里打字。\x1b[?2004h")
        n = 0
        while True:
            show("\n> ")
            if said := line():
                n += 1
                show(said)
                turn(chat, said, n)
    except KeyboardInterrupt:
        pass
    finally:
        show("\x1b[?2004l\n")
        termios.tcsetattr(sys.stdin, termios.TCSADRAIN, before)


if __name__ == "__main__":
    main()
