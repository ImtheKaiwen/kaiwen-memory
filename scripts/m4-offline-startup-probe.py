"""Does an interactive start send a model request by itself? Offline check for M4 gate G1.

Starts the interactive client in a ConPTY with a placeholder subscription token, a throwaway
configuration and a fake API on 127.0.0.1 (other traffic goes to a dead proxy), types nothing,
and counts /v1/messages requests with and without CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC.
Run from PowerShell: python scripts/m4-offline-startup-probe.py
"""
import importlib.util
import json
import os
import pathlib
import shutil
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

import pty_drive

spec = importlib.util.spec_from_file_location("probe", pathlib.Path(__file__).with_name("m4-offline-probe.py"))
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)


def run(label, extra, port):
    root = pathlib.Path(tempfile.mkdtemp(prefix="km-start-"))
    home, config, project = root / "home", root / "config", root / "project"
    for d in (home, config, project):
        d.mkdir()
    seeded = {"hasCompletedOnboarding": True, "lastOnboardingVersion": "2.1.81", "theme": "dark",
              "projects": {project.resolve().as_posix(): {"hasTrustDialogAccepted": True}}}
    (config / ".claude.json").write_text(json.dumps(seeded), encoding="utf-8")
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("CLAUDE", "ANTHROPIC", "MCP_", "ENABLE_CLAUDEAI", "MSYS"))}
    env.update(HOME=str(home), USERPROFILE=str(home), CLAUDE_CONFIG_DIR=str(config),
               ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % port, CLAUDE_CODE_OAUTH_TOKEN="offline-placeholder",
               HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9", NO_PROXY="127.0.0.1",
               DISABLE_AUTOUPDATER="1", ENABLE_CLAUDEAI_MCP_SERVERS="false",
               CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL="1", **extra)
    del probe.REQUESTS[:]
    d = pty_drive.Driver([shutil.which("claude"), "--strict-mcp-config"], cwd=str(project), env=env)
    try:
        ready = d.wait_idle(60)
        time.sleep(15)
    finally:
        d.kill()
    quota = [r for r in probe.REQUESTS if r.get("max_tokens") == 1]
    print("== %s: input box reached: %s | model requests: %d | max_tokens=1: %d"
          % (label, ready, len(probe.REQUESTS), len(quota)))
    if not ready:
        print(d.text()[-800:])
    time.sleep(1)
    shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    api = ThreadingHTTPServer(("127.0.0.1", 0), probe.Api)
    threading.Thread(target=api.serve_forever, daemon=True).start()
    run("variable unset", {}, api.server_port)
    run("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1", {"CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}, api.server_port)
    api.shutdown()
