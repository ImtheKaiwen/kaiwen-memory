"""Run the isolated client in your own terminal while automation can type into it.

You see the real client and your keys go straight to it. Automation (command files in <workdir>)
can only submit a natural-language prompt or an allowed slash command, both verified on screen
first, or stop the client. It has no way to press Enter on a dialog: permission prompts are yours.
Usage (PowerShell): python scripts/m4-bridge.py <workdir> [launcher arguments]
"""
import glob
import json
import msvcrt
import os
import shutil
import sys
import threading
import time

import pty_drive

LAUNCHER = r"C:\kaiwen-test\km-accept\start-claude.ps1"
ARROWS = {"H": "\x1b[A", "P": "\x1b[B", "M": "\x1b[C", "K": "\x1b[D"}


def main():
    work = sys.argv[1]
    os.makedirs(work, exist_ok=True)
    for old in glob.glob(os.path.join(work, "in-*.json")):
        os.remove(old)
    size = shutil.get_terminal_size((120, 40))
    pty_drive.COLS, pty_drive.ROWS = max(size.columns, 80), max(size.lines, 30)
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

    class Mirrored(pty_drive.Screen):
        def feed(self, data):
            sys.stdout.write(data)
            sys.stdout.flush()
            super().feed(data)

    pty_drive.Screen = Mirrored
    d = pty_drive.Driver(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", LAUNCHER,
                          *sys.argv[2:]])
    log = open(os.path.join(work, "bridge.log"), "a", encoding="utf-8")

    def note(text):
        log.write("%s %s\n" % (time.strftime("%H:%M:%S"), text))
        log.flush()

    note("started")

    def keyboard():
        while d.proc.isalive():
            if not msvcrt.kbhit():
                time.sleep(0.02)
                continue
            ch = msvcrt.getwch()
            if ch in ("\x00", "\xe0"):
                ch = ARROWS.get(msvcrt.getwch(), "")
            if ch:
                if d.dialog_open():
                    note("keyboard answered a dialog: %r" % ch)
                d.proc.write(ch)

    threading.Thread(target=keyboard, daemon=True).start()
    done, last = set(), None
    while d.proc.isalive():
        for f in sorted(glob.glob(os.path.join(work, "in-*.json"))):
            if f in done:
                continue
            done.add(f)
            with open(f, encoding="utf-8-sig") as src:
                c = json.load(src)
            try:
                if c["op"] == "prompt":
                    d.prompt(c["arg"])
                elif c["op"] == "command":
                    d.command(c["arg"])
                elif c["op"] == "kill":
                    d.kill()
                note("ok %s" % c["op"])
            except pty_drive.Refused as e:
                note("REFUSED %s" % e)
        state = d.text()
        if state != last:
            last = state
            with open(os.path.join(work, "screen.txt"), "w", encoding="utf-8") as out:
                out.write(state)
        time.sleep(0.3)
    note("client exited")


if __name__ == "__main__":
    main()
