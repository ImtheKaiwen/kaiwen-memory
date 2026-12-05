"""Offline test of pty_drive against a mock program. No client, model or network is involved.
Run from PowerShell: python scripts/test_pty_drive.py"""
import os
import sys
import tempfile
import time
import unittest

import pty_drive

MOCK = r"""
import msvcrt, sys
mode, log = sys.argv[1], sys.argv[2]
line = "C:/leftover" if mode == "dirty" else ""
def draw():
    shown = line
    if mode == "rewrite" and line.startswith("/"): shown = "C:/Program Files/Git" + line
    if mode == "drop" and line: shown = line[:-1]
    if mode == "placeholder" and not line: shown = 'Try "do something"'
    if mode == "dialog" and not line: shown = "1. Yes, continue"
    if mode == "wrap":
        shown = "\r\n  ".join(shown[i:i + 20] for i in range(0, len(shown), 20))
    if mode == "ask":
        shown += "\r\n\r\nDo you want to proceed?"
    mark = "> "
    if mode.startswith("codex"):
        mark = "› "
        if not line: shown = "Ask Codex to do anything"
        if mode == "codex-ask": shown += "\r\n\r\n  enter select · esc back"
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stdout.write("\x1b[2J\x1b[1;1Hmock client\x1b[3;1H" + mark + shown); sys.stdout.flush()
draw()
while True:
    ch = msvcrt.getwch()
    if ch == "\r":
        with open(log, "a", encoding="utf-8") as f: f.write(repr(line) + "\n")
        line = ""
    else:
        line += ch
    draw()
"""


class PtyDriveTest(unittest.TestCase):
    def setUp(self):
        os.environ.pop("MSYSTEM", None)
        self.dir = tempfile.mkdtemp()
        self.mock = os.path.join(self.dir, "mock.py")
        self.log = os.path.join(self.dir, "submitted.log")
        with open(self.mock, "w", encoding="utf-8") as f:
            f.write(MOCK)

    def start(self, mode):
        d = pty_drive.Driver([sys.executable, self.mock, mode, self.log])
        self.addCleanup(d.kill)
        return d

    def submitted(self):
        time.sleep(1.0)
        if not os.path.exists(self.log):
            return []
        with open(self.log, encoding="utf-8") as f:
            return f.read().splitlines()

    def test_every_allowed_command_arrives_byte_for_byte(self):
        d = self.start("echo")
        for name in pty_drive.ALLOWED:
            d.command(name)
        self.assertEqual(self.submitted(), [repr("/" + n) for n in pty_drive.ALLOWED])

    def test_nothing_is_submitted_when_the_screen_differs(self):
        for mode in ("rewrite", "drop", "dirty"):
            with self.subTest(mode):
                d = self.start(mode)
                # the reader must see the prompt, or a refusal proves nothing
                self.assertTrue(d.wait_input("C:/leftover" if mode == "dirty" else "", timeout=8))
                with self.assertRaises(pty_drive.Refused):
                    d.command("status", timeout=4)
                self.assertEqual(self.submitted(), [])

    def test_placeholder_is_an_empty_input(self):
        d = self.start("placeholder")
        d.command("status")
        self.assertEqual(self.submitted(), [repr("/status")])

    def test_codex_prompt_is_read_and_its_dialogs_block_typing(self):
        d = self.start("codex")
        d.command("status")
        d.prompt("merhaba")
        self.assertEqual(self.submitted(), [repr("/status"), repr("merhaba")])
        d = self.start("codex-ask")
        self.assertTrue(d.wait_input("Ask Codex to do anything", timeout=8))
        with self.assertRaises(pty_drive.Refused):
            d.prompt("hello", timeout=3)
        self.assertEqual(len(self.submitted()), 2)

    def test_a_dialog_is_confirmed_only_on_the_expected_choice(self):
        d = self.start("dialog")
        with self.assertRaises(pty_drive.Refused):
            d.confirm("2. No", timeout=4)
        self.assertEqual(self.submitted(), [])
        d = self.start("dialog")
        d.confirm("1. Yes, continue")
        self.assertEqual(self.submitted(), [repr("")])

    def test_a_wrapped_prompt_is_verified_and_submitted_once(self):
        d = self.start("wrap")
        text = "Lantern i\u00e7in bir karar verdim: ad\u0131 HERON olacak, yedi g\u00fcn saklanacak."
        d.prompt(text)
        self.assertEqual(self.submitted(), [repr(text)])

    def test_a_prompt_is_not_typed_into_a_dialog_or_as_a_command(self):
        d = self.start("ask")
        self.assertTrue(d.wait_input("", timeout=8))
        for bad in ("hello there", "/status", "two\nlines"):
            with self.assertRaises(pty_drive.Refused):
                d.prompt(bad, timeout=3)
        self.assertEqual(self.submitted(), [])

    def test_free_text_and_msys_are_refused(self):
        d = self.start("echo")
        for bad in ("/status", "hello", "status now", "C:/Program Files/Git/status"):
            with self.assertRaises(pty_drive.Refused):
                d.command(bad)
        os.environ["MSYSTEM"] = "MINGW64"
        self.addCleanup(os.environ.pop, "MSYSTEM", None)
        with self.assertRaises(pty_drive.Refused):
            pty_drive.Driver([sys.executable, self.mock, "echo", self.log])
        self.assertEqual(self.submitted(), [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
