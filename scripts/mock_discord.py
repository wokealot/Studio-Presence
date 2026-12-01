#!/usr/bin/env python3
"""Mock Discord IPC endpoint on a Unix socket (Linux/macOS), for tests.

    python3 mock_discord.py /run/user/1000/discord-ipc-0

Accepts the handshake, acknowledges SET_ACTIVITY and prints each activity.
"""
import json
import os
import socket
import struct
import sys

path = sys.argv[1]
if os.path.exists(path):
    os.unlink(path)
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(path)
server.listen(1)


def read_exact(conn, n):
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            return None
        data += chunk
    return data


def send(conn, op, payload):
    body = json.dumps(payload).encode()
    conn.sendall(struct.pack("<II", op, len(body)) + body)


while True:
    conn, _ = server.accept()
    while True:
        header = read_exact(conn, 8)
        if header is None:
            break
        op, length = struct.unpack("<II", header)
        payload = json.loads(read_exact(conn, length) or b"null")
        if op == 0:
            print("handshake", payload.get("client_id"), flush=True)
            send(conn, 1, {"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}})
        else:
            activity = payload["args"].get("activity")
            print("activity", json.dumps(activity, ensure_ascii=False) if activity else "cleared", flush=True)
            send(conn, 1, {"cmd": payload["cmd"], "nonce": payload["nonce"], "data": {}})
    conn.close()
