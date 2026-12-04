"""Offline isolation probe for Claude Code (M4 gate G1, partial evidence only).

Runs `claude -p` against a fake API on 127.0.0.1 with a placeholder key, a throwaway home and
config directory, and canary files, then reports what the client would have sent to a model.
No model, account, real vault or internet is involved: other traffic goes to a dead proxy.
It does NOT cover claude.ai sign-in, so it says nothing about account connectors.

Run from PowerShell: python scripts/m4-offline-probe.py
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MCP = r'''
import json, sys
name = sys.argv[1]
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    method = m.get("method")
    if method == "initialize":
        r = {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {"tools": {}},
             "serverInfo": {"name": name, "version": "0"}}
    elif method == "tools/list":
        r = {"tools": [{"name": "probe_" + name.replace("-", "_"), "description": "probe",
                        "inputSchema": {"type": "object"}}]}
    else:
        r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
'''

REQUESTS = []


class Api(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        if "/v1/messages" not in self.path or "count_tokens" in self.path:
            self.send_response(404)
            self.end_headers()
            return
        REQUESTS.append(body)
        msg = {"id": "msg_probe", "type": "message", "role": "assistant", "model": body.get("model"),
               "content": [], "stop_reason": None, "stop_sequence": None,
               "usage": {"input_tokens": 1, "output_tokens": 1}}
        if not body.get("stream"):
            msg.update(content=[{"type": "text", "text": "ok"}], stop_reason="end_turn")
            data, kind = json.dumps(msg).encode(), "application/json"
        else:
            events = [
                {"type": "message_start", "message": msg},
                {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
                {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "ok"}},
                {"type": "content_block_stop", "index": 0},
                {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None},
                 "usage": {"output_tokens": 1}},
                {"type": "message_stop"},
            ]
            data = "".join("event: %s\ndata: %s\n\n" % (e["type"], json.dumps(e)) for e in events).encode()
            kind = "text/event-stream"
        self.send_response(200)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def put(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def hook(marker):
    command = 'echo ran>> "%s"' % marker.as_posix()
    return {"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": command}]}]}}


def run(label, flags, extra_env, port):
    root = pathlib.Path(tempfile.mkdtemp(prefix="km-probe-"))
    home, config, project = root / "home", root / "config", root / "project"
    server = root / "mcp.py"
    put(server, MCP)

    def stdio(name):
        return {"command": sys.executable, "args": [str(server), name]}

    # canaries that an isolated session must not pick up
    put(config / "CLAUDE.md", "CANARY-USER-INSTRUCTIONS")
    put(config / "settings.json", json.dumps(hook(root / "user-hook")))
    put(config / "skills" / "canary-skill" / "SKILL.md",
        "---\nname: canary-skill\ndescription: CANARY-USER-SKILL\n---\nx\n")
    put(config / ".claude.json", json.dumps({"mcpServers": {"canary-user": stdio("canary-user")}}))
    put(root / "CLAUDE.md", "CANARY-PARENT-INSTRUCTIONS")
    # project level: this is what the acceptance project is allowed to contribute
    put(project / ".claude" / "settings.local.json", json.dumps(hook(root / "project-hook")))
    put(project / ".mcp.json", json.dumps({"mcpServers": {"kaiwen-memory": stdio("kaiwen-memory")}}))
    put(project / "isolation.json", json.dumps({"autoMemoryEnabled": False}))
    home.mkdir()

    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("CLAUDE", "ANTHROPIC", "MCP_", "ENABLE_CLAUDEAI", "MSYS"))}
    env.update(
        HOME=str(home), USERPROFILE=str(home), APPDATA=str(home / "roaming"),
        LOCALAPPDATA=str(home / "local"), CLAUDE_CONFIG_DIR=str(config),
        ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % port, ANTHROPIC_API_KEY="offline-placeholder",
        HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9", NO_PROXY="127.0.0.1",
        DISABLE_AUTOUPDATER="1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", **extra_env)

    del REQUESTS[:]
    claude = shutil.which("claude")
    done = subprocess.run([claude, "-p", "ping", *flags], cwd=project, env=env, capture_output=True,
                          text=True, encoding="utf-8", errors="replace", timeout=180,
                          stdin=subprocess.DEVNULL)
    sent = json.dumps(REQUESTS)
    tools = sorted({t.get("name") for r in REQUESTS for t in r.get("tools", [])})
    print("== %s: exit %s, requests to fake API: %d" % (label, done.returncode, len(REQUESTS)))
    if done.returncode or not REQUESTS:
        print((done.stderr or done.stdout)[:600])
    print("   tools offered (%d): %s" % (len(tools), ", ".join(tools)))
    for canary in ("USER-INSTRUCTIONS", "PARENT-INSTRUCTIONS", "USER-SKILL"):
        print("   %-20s sent: %s" % (canary, "CANARY-" + canary in sent))
    print("   user-level hook ran: %s | project hook ran: %s"
          % ((root / "user-hook").exists(), (root / "project-hook").exists()))
    print("   auto-memory section sent: %s" % ("MEMORY.md" in sent))
    print("   plugin marketplace cloned: %s" % (config / "plugins" / "marketplaces").exists())
    shutil.rmtree(root, ignore_errors=True)


ISOLATED_FLAGS = [
    "--setting-sources", "project,local", "--settings", "isolation.json",
    "--strict-mcp-config", "--mcp-config", ".mcp.json", "--tools", "Skill",
    "--disallowedTools", "Bash,PowerShell,Read,Grep,Glob,Edit,Write,NotebookEdit,WebFetch,WebSearch,Task,Agent",
]
ISOLATED_ENV = {"ENABLE_CLAUDEAI_MCP_SERVERS": "false", "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1"}

if __name__ == "__main__":
    api = ThreadingHTTPServer(("127.0.0.1", 0), Api)
    threading.Thread(target=api.serve_forever, daemon=True).start()
    print(subprocess.run([shutil.which("claude"), "--version"], capture_output=True, text=True).stdout.strip())
    run("control (no isolation flags)", [], {}, api.server_port)
    run("launcher flags", ISOLATED_FLAGS, ISOLATED_ENV, api.server_port)
    run("launcher flags, marketplace auto-install off", ISOLATED_FLAGS,
        dict(ISOLATED_ENV, CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL="1"), api.server_port)
    api.shutdown()
