"""Loopback Git HTTPS test. Only a fabricated pair and a temporary repository."""
# @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
# @see docs/specs/420-git-helper/design.md [DES-OVR]
import base64
import http.server
import os
from pathlib import Path
import shlex
import ssl
import subprocess
import sys
import tempfile
import threading
from urllib.parse import urlsplit

CLI = sys.argv[1]
PAIR = b"fixture:fixture-only"
GIT = "/usr/bin/git"


def require(ok):
    if not ok:
        raise RuntimeError("fixture check failed")


# @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
# @see docs/specs/420-git-helper/design.md [DES-OVR]
def execute(args, env, cwd, data=b"", success=True):
    result = subprocess.run(args, env=env, cwd=cwd, input=data,
                            capture_output=True, timeout=10)
    require((result.returncode == 0) == success)
    for marker in (PAIR.split(b":")[1], base64.b64encode(PAIR)):
        require(marker not in result.stdout and marker not in result.stderr)
    return result.stdout


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        url = urlsplit(self.path)
        if url.path not in ("/demo.git/info/refs", "/demo.git/git-receive-pack"):
            self.send_error(404)
            return
        auth = "Basic " + base64.b64encode(PAIR).decode("ascii")
        if self.headers.get("Authorization") != auth:
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="fixture"')
            self.end_headers()
            return
        size = int(self.headers.get("Content-Length", 0))
        require(0 <= size < 65536)
        env = dict(self.server.fixture_env, GIT_PROJECT_ROOT=str(self.server.root),
                   GIT_HTTP_EXPORT_ALL="1", REMOTE_USER="fixture", REQUEST_METHOD=self.command,
                   PATH_INFO=url.path, QUERY_STRING=url.query, CONTENT_LENGTH=str(size),
                   CONTENT_TYPE=self.headers.get("Content-Type", ""))
        raw = execute([GIT, "http-backend"], env, self.server.root, self.rfile.read(size))
        header, body = raw.split(b"\r\n\r\n", 1)
        self.send_response(200)
        for line in header.decode("ascii").splitlines():
            key, value = line.split(": ", 1)
            require(key.lower() != "status")
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(body)

    do_POST = do_GET


def run(root):
    env = dict(HOME=str(root), PATH="/usr/bin:/bin", GIT_CONFIG_NOSYSTEM="1",
               GIT_CONFIG_GLOBAL="/dev/null", GIT_TERMINAL_PROMPT="0",
               GIT_ALLOW_PROTOCOL="https", NO_PROXY="127.0.0.1")
    main, linked = root / "main", root / "linked"

    def git(*args, cwd=linked, data=b"", success=True):
        return execute([GIT, *args], env, cwd, data, success)

    git("init", "--template=", "-b", "main", "main", cwd=root)
    git("init", "--template=", "--bare", "demo.git", cwd=root)
    git("-c", "user.name=Synthetic", "-c", "user.email=synthetic@example.com",
        "commit", "--allow-empty", "-m", "fixture", cwd=main)
    git("worktree", "add", "-b", "topic", str(linked), cwd=main)
    cert, key = root / "cert.pem", root / "key.pem"
    policy = root / "openssl.cnf"
    policy.write_text("[req]\ndistinguished_name=dn\nx509_extensions=ext\n"
                      "[dn]\n[ext]\nsubjectAltName=IP:127.0.0.1\n"
                      "basicConstraints=critical,CA:TRUE\nextendedKeyUsage=serverAuth\n")
    execute(["/usr/bin/openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes", "-x509",
             "-days", "1", "-subj", "/CN=127.0.0.1", "-config", policy,
             "-keyout", key, "-out", cert], env, root)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    recorder = root / "recorder"
    calls = root / "calls"
    recorder.write_text('#!/bin/sh\ncat >/dev/null\necho called >> "$HOME/calls"\n')
    recorder.chmod(0o700)
    git("config", "--local", "credential.helper", str(recorder))
    config = main / ".git/config"
    original = config.read_bytes()
    with http.server.HTTPServer(("127.0.0.1", 0), Handler) as server:
        server.root = root
        server.fixture_env = env.copy()
        server.socket = tls.wrap_socket(server.socket, server_side=True)
        host = "127.0.0.1:" + str(server.server_port)
        env.update(OXIDEVAULT_ACCESS_DIR=os.environ["OXIDEVAULT_ACCESS_DIR"],
                   GIT_SSL_CAINFO=str(cert))
        # A global host-specific reset belongs to a different file.
        inherited = root / "global"
        contents = (f'[credential "https://{host}"]\n'
                    f'    helper =\n    helper = {recorder}\n').encode()
        inherited.write_bytes(contents)
        env["GIT_CONFIG_GLOBAL"] = str(inherited)
        plan = execute([CLI, "git-credential", "setup", host], env, linked).decode()
        require(config.read_bytes() == original)
        commands = [shlex.split(row) for row in plan.splitlines() if row.startswith("git config ")]
        name = "credential.https://" + host + ".helper"
        require(commands == [["git", "config", "--local", "--add", name, ""],
                             ["git", "config", "--local", "--add", name, CLI + " git-credential"],
                             ["git", "config", "--local", "--fixed-value", "--unset-all", name, CLI + " git-credential"],
                             ["git", "config", "--local", "--fixed-value", "--unset-all", name, ""]])
        for command in commands[:2]:
            git(*command[1:])
        for folder in (main, linked):
            execute([CLI, "diagnose", "--git", host], env, folder)
        git("credential", "fill", data=b"protocol=https\nhost=other.example.test\n\n", success=False)
        other_port = 8443 if server.server_port != 8443 else 9443
        git("credential", "fill", data=f"protocol=https\nhost=127.0.0.1:{other_port}\n\n".encode(),
            success=False)
        require(calls.read_bytes() == b"called\ncalled\n")
        calls.unlink()
        obj = git("hash-object", "-w", "--stdin", data=b"sample").strip().decode()
        ref = "refs/tags/fixture"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            git("push", "https://" + host + "/demo.git", obj + ":" + ref)
        finally:
            server.shutdown()
            thread.join()
        require(git("rev-parse", ref, cwd=root / "demo.git").strip().decode() == obj)
        require(not calls.exists())
        for command in commands[2:]:
            git(*command[1:])
        require(config.read_bytes() == original and inherited.read_bytes() == contents)
        for folder in (main, linked):
            git("credential", "fill", data=("protocol=https\nhost="+host+"\n\n").encode(),
                cwd=folder, success=False)
            # The inherited host helper and the repository-wide helper both run.
            require(calls.read_bytes() == b"called\ncalled\n")
            calls.unlink()


with tempfile.TemporaryDirectory(dir="/private/tmp") as tmp:
    run(Path(tmp))
require(not Path(tmp).exists())
