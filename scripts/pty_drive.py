"""Drive an interactive client in a Windows ConPTY without a shell in the input path.

Slash commands are limited to ALLOWED and named without the slash, so no shell can rewrite them;
prompt() takes natural-language text that must not start with a slash. Either is typed, read back from the rendered screen, and Enter is sent only if the input
line is exactly that command; otherwise the process is killed with nothing submitted.
Needs pywinpty. Run from PowerShell; refuses to run under Git Bash (MSYS)."""
import os
import re
import threading
import time

from winpty import PtyProcess

ROWS, COLS = 60, 160
ALLOWED = ("status", "mcp", "hooks", "memory", "context", "plugin", "exit",
           "apps", "plugins", "skills", "new", "quit")  # the second row is Codex only
# What an empty input box shows: Claude Code's hint, then Codex's placeholder.
PLACEHOLDERS = ('Try "', "Ask Codex to do anything")
# Footers of a client asking for a decision: Claude Code first, then Codex.
DIALOGS = ("Do you want to", "Enter to confirm", "Would you like to", "enter select",
           "enter continue", "enter to confirm", "enter to submit", "esc to cancel")
PROMPT = re.compile(r"^\s*[\u2502|]?\s*[>\u276f\u203a](?:\s(.*?))?\s*[\u2502|]?\s*$")


class Refused(RuntimeError):
    pass


class Screen:
    def __init__(s):
        s.g = [[" "] * COLS for _ in range(ROWS)]
        s.r = s.c = 0
        s.history = []
        s.buf = ""
    def scroll(s):
        s.history.append("".join(s.g.pop(0)).rstrip())
        s.g.append([" "] * COLS)
    def lf(s):
        if s.r == ROWS - 1: s.scroll()
        else: s.r += 1
    def feed(s, data):
        data = s.buf + data
        i, n = 0, len(data)
        token = re.compile(r"\x1b\[([?>=<]?)([\d;]*)([ -/]*)([@-~])|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][AB0]|\x1b[=>78M]")
        while i < n:
            ch = data[i]
            if ch == "\x1b":
                m = token.match(data, i)
                if not m:
                    if n - i < 64: break
                    i += 1; continue
                if m.group(4): s.csi(m.group(1), m.group(2), m.group(4))
                i = m.end(); continue
            if ch == "\r": s.c = 0
            elif ch == "\n": s.lf()
            elif ch == "\b": s.c = max(0, s.c - 1)
            elif ch >= " ":
                if s.c >= COLS: s.c = 0; s.lf()
                s.g[s.r][s.c] = ch; s.c += 1
            i += 1
        s.buf = data[i:]
    def csi(s, private, params, cmd):
        if private: return
        p = [int(x) if x else 0 for x in params.split(";")]
        one = p[0] or 1
        if cmd in "Hf":
            s.r = min(ROWS - 1, (p[0] or 1) - 1); s.c = min(COLS - 1, (p[1] if len(p) > 1 and p[1] else 1) - 1)
        elif cmd == "A": s.r = max(0, s.r - one)
        elif cmd == "B": s.r = min(ROWS - 1, s.r + one)
        elif cmd == "C": s.c = min(COLS - 1, s.c + one)
        elif cmd == "D": s.c = max(0, s.c - one)
        elif cmd == "G": s.c = min(COLS - 1, one - 1)
        elif cmd == "d": s.r = min(ROWS - 1, one - 1)
        elif cmd == "X": s.g[s.r][s.c:s.c + one] = [" "] * len(s.g[s.r][s.c:s.c + one])
        elif cmd == "K":
            a, b = {0: (s.c, COLS), 1: (0, s.c + 1), 2: (0, COLS)}.get(p[0], (0, 0))
            s.g[s.r][a:b] = [" "] * (min(b, COLS) - a)
        elif cmd == "J":
            if p[0] in (2, 3): s.g = [[" "] * COLS for _ in range(ROWS)]
            elif p[0] == 0:
                s.g[s.r][s.c:] = [" "] * (COLS - s.c)
                for r in range(s.r + 1, ROWS): s.g[r] = [" "] * COLS
    def text(s):
        return "\n".join(s.history[-200:] + ["".join(r).rstrip() for r in s.g]).rstrip()

def mask(text):
    text = re.sub(r"[\w.+-]+@[\w-]+\.[\w.-]+", "<email>", text)
    text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<id>", text)
    return re.sub(r"https://\S*(oauth|authorize)\S*", "<sign-in url>", text)


class Driver:
    def __init__(self, argv, cwd=None, env=None):
        if os.environ.get("MSYSTEM"):
            raise Refused("running under Git Bash/MSYS; start this from PowerShell")
        self.screen = Screen()
        self.lock = threading.Lock()
        self.proc = PtyProcess.spawn(argv, cwd=cwd, env=env, dimensions=(ROWS, COLS))
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            try:
                data = self.proc.read(65536)
            except (EOFError, OSError):
                return
            with self.lock:
                self.screen.feed(data)

    def text(self):
        with self.lock:
            return mask(self.screen.text())

    def input_line(self):
        """Text in the last prompt line on screen, or None if there is no prompt."""
        with self.lock:
            rows = ["".join(r).rstrip() for r in self.screen.g]
        for row in reversed(rows):
            m = PROMPT.match(row)
            if m:
                return (m.group(1) or "").strip()
        return None

    def wait_input(self, expected, timeout=10.0, settle=1.0):
        """True only if the input line equals `expected` and stays so for `settle` seconds."""
        end, since = time.time() + timeout, None
        while time.time() < end:
            if self.input_line() == expected:
                since = since or time.time()
                if time.time() - since >= settle:
                    return True
            else:
                since = None
            time.sleep(0.1)
        return False

    def wait_idle(self, timeout=10.0):
        """True once the input box is empty or shows only the client's placeholder."""
        end = time.time() + timeout
        while time.time() < end:
            line = self.input_line()
            if line is not None and (line == "" or line.startswith(PLACEHOLDERS)):
                return True
            time.sleep(0.1)
        return False

    def confirm(self, expected, timeout=10.0):
        """Accept a dialog: Enter only while the highlighted choice reads exactly `expected`."""
        if not expected or expected.startswith("/") or not self.wait_input(expected, timeout):
            seen = self.input_line()
            self.kill()
            raise Refused("highlighted line is %r, expected %r; not confirmed" % (seen, expected))
        self.proc.write("\r")

    def dialog_open(self):
        """True while the client asks for a decision; only the person at the keyboard answers it."""
        with self.lock:
            rows = ["".join(r) for r in self.screen.g]
        return any(d in r for r in rows for d in DIALOGS)

    def input_box(self):
        """Everything typed in the input box, wrapped rows joined, without any whitespace."""
        with self.lock:
            rows = ["".join(r).rstrip() for r in self.screen.g]
        for i in range(len(rows) - 1, -1, -1):
            m = PROMPT.match(rows[i])
            if m:
                parts = [m.group(1) or ""]
                for row in rows[i + 1:]:
                    if not row.strip() or row.lstrip().startswith("\u2500"):
                        break
                    parts.append(row)
                return "".join("".join(parts).split())
        return None

    def prompt(self, text, timeout=20.0):
        """Submit one line of natural language, only after the box shows exactly that text."""
        if not text or text.startswith("/") or "\n" in text or "\r" in text:
            raise Refused("not a single line of natural language")
        if self.dialog_open() or not self.wait_idle(timeout):
            raise Refused("client is not waiting for input; nothing typed")
        for ch in text:
            self.proc.write(ch)
            time.sleep(0.02)
        want, end = "".join(text.split()), time.time() + timeout
        while self.input_box() != want and time.time() < end:
            time.sleep(0.2)
        time.sleep(1.0)
        if self.input_box() != want or self.dialog_open():
            seen = self.input_box()
            self.kill()
            raise Refused("input box differs (%r); not submitted" % (seen or "")[:80])
        self.proc.write("\r")

    def command(self, name, timeout=10.0):
        if name not in ALLOWED:
            raise Refused("not an allowed command name: %r" % name)
        if not self.wait_idle(timeout):
            self.kill()
            raise Refused("no empty input line; nothing typed")
        text = "/" + name
        for ch in text:
            self.proc.write(ch)
            time.sleep(0.05)
        if not self.wait_input(text, timeout):
            seen = self.input_line()
            self.kill()
            raise Refused("input line is %r, expected %r; not submitted" % (seen, text))
        self.proc.write("\r")

    def escape(self):
        self.proc.write("\x1b")

    def kill(self):
        if self.proc.isalive():
            self.proc.terminate(force=True)
