#!/usr/bin/env python3
"""A stand-in for the Studio plugin, for testing the companion without Studio.

    python mock_studio.py pair 123456          # code shown by the desktop app
    python mock_studio.py demo                 # connect and act like someone scripting
    python mock_studio.py bench                # time connect and activity round trips

The token is kept in mock_studio_token.txt next to this script.
"""
import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request

PORT = int(os.environ.get("SP_PORT", 47821))
TOKEN_FILE = pathlib.Path(__file__).with_name("mock_studio_token.txt")


def call(method, path, body=None, token=None):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=method)
    request.add_header("Content-Type", "application/json")
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    data = json.dumps(body).encode() if body is not None else None
    try:
        with urllib.request.urlopen(request, data, timeout=5) as response:
            return response.status, json.loads(response.read() or b"{}")
    except urllib.error.HTTPError as error:
        return error.code, json.loads(error.read() or b"{}")


def script(session, name, line, column, editing=True):
    return {
        "session_id": session,
        "activity": {
            "kind": "script",
            "active": True,
            "script": {
                "name": name, "class": "ModuleScript", "path": f"ServerScriptService.Services.{name}",
                "line": line, "column": column, "total_lines": 240, "editing": editing,
            },
        },
    }


def connect(token, place="Anime RPG", place_id=1234567):
    status, body = call("POST", "/v1/session/connect", {
        "protocol": 1, "plugin_version": "0.1.0",
        "place": {"place_name": place, "project_name": place, "place_id": place_id},
    }, token)
    if status != 200:
        sys.exit(f"connect failed: {status} {body}")
    return body["session_id"]


def main():
    command = sys.argv[1] if len(sys.argv) > 1 else "demo"
    if command == "pair":
        status, body = call("POST", "/v1/pair", {"code": sys.argv[2]})
        if status != 200:
            sys.exit(f"pairing failed: {status} {body}")
        TOKEN_FILE.write_text(body["token"])
        print("paired")
        return
    token = TOKEN_FILE.read_text().strip()
    if command == "bench":
        start = time.perf_counter()
        session = connect(token)
        print(f"connect: {(time.perf_counter() - start) * 1000:.1f} ms")
        timings = []
        for line in range(1, 51):
            start = time.perf_counter()
            call("POST", "/v1/session/activity", script(session, "CombatService", line, 1), token)
            timings.append((time.perf_counter() - start) * 1000)
        timings.sort()
        print(f"activity round trip: median {timings[len(timings) // 2]:.2f} ms, worst {timings[-1]:.2f} ms over {len(timings)} requests")
        call("POST", "/v1/session/disconnect", {"session_id": session}, token)
        return
    session = connect(token)
    print("connected; press Ctrl+C to stop")
    call("POST", "/v1/session/activity", script(session, "CombatService", 148, 24), token)
    try:
        while True:
            time.sleep(15)
            call("POST", "/v1/session/heartbeat", {"session_id": session}, token)
    except KeyboardInterrupt:
        call("POST", "/v1/session/disconnect", {"session_id": session}, token)


if __name__ == "__main__":
    main()
