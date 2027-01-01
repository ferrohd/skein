# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""A receiver of wmediumd's frame records (Skein's patch 0006, ADR-112), run inside the VM by the test `wmediumd`: it
binds the socket wmediumd sends its records to (`-f`), waits for some, and prints each as a JSON line.

The record is the patch's frames.h: little-endian, a 48-byte header, 8 bytes per attempt, then the frame's first bytes.

Usage: frames.py SOCKET COUNT TIMEOUT_S
"""

import json
import os
import socket
import struct
import sys

HEADER = struct.Struct("<4sHHQIIIIi6sHBBH")
ATTEMPT = struct.Struct("<bBHI")


def decode(datagram: bytes) -> dict:
    (magic, version, header, start_ns, charge_us, lost, freq, flags, signal, transmitter, length, count, _, prefix) = (
        HEADER.unpack_from(datagram)
    )
    attempts = [ATTEMPT.unpack_from(datagram, HEADER.size + ATTEMPT.size * i) for i in range(count)]
    return {
        "magic": magic.decode(),
        "version": version,
        "header": header,
        "start_ns": start_ns,
        "charge_us": charge_us,
        "lost": lost,
        "freq": freq,
        "flags": flags,
        "signal": signal,
        "transmitter": ":".join(f"{b:02x}" for b in transmitter),
        "length": length,
        "attempts": [{"index": i, "tries": t, "flags": f, "txtime_us": d} for i, t, f, d in attempts],
        "prefix": datagram[header : header + prefix].hex(),
        "raw": datagram.hex(),
    }


def main() -> None:
    path, count, timeout = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    if os.path.exists(path):
        os.unlink(path)
    receiver = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
    receiver.bind(path)
    receiver.settimeout(timeout)
    try:
        for _ in range(count):
            print(json.dumps(decode(receiver.recv(4096))), flush=True)
    except TimeoutError:
        pass
    finally:
        os.unlink(path)


main()
