# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""A minimal client of wmediumd's wserver socket (the Mininet-WiFi fork, 08 §2.3), run inside the VM by the test
`wmediumd`: it sends one update request and prints the result of the reply.

The wire format is the fork's wmediumd/wserver_messages.h at the pinned commit (nix/pkgs/wmediumd/version.nix) with
Skein's patches (nix/pkgs/wmediumd/patches.nix): packed structs in network byte order, starting with a one-byte type. A
reply has the request's type + 1, echoes the request and appends a one-byte result.

Usage: wserver.py snr FROM TO SNR_DB | snr-one-way FROM TO SNR_DB | gray FROM TO 0|1 | errprob FROM TO PROBABILITY
                  | position STATION X_M Y_M Z_M
"""

import socket
import struct
import sys

# WSERVER_SOCKET_PATH, fixed at compile time.
SOCKET_PATH = "/var/run/wmediumd.sock"

# WSERVER_*_REQUEST_TYPE.
SNR_UPDATE = 1
ERRPROB_UPDATE = 9
POSITION_UPDATE = 13
# Skein's patch 0001 (ADR-087).
ONE_WAY_SNR_UPDATE = 25
# Skein's patch 0011 (ADR-204): FROM -> TO gray (1) or not (0).
ONE_WAY_GRAY_UPDATE = 27

# WUPDATE_* results.
RESULTS = {0: "success", 1: "interface-not-found", 2: "interface-duplicate", 3: "wrong-mode"}


def mac(text: str) -> bytes:
    raw = bytes.fromhex(text.replace(":", ""))
    if len(raw) != 6:
        raise ValueError(f"not a MAC address: {text}")
    return raw


def fixed_point(probability: float) -> int:
    """custom_floating_point_to_fixed_point() of the fork: 1 integer bit, 31 fraction bits."""
    if not 0.0 <= probability <= 1.0:
        raise ValueError(f"not a probability: {probability}")
    whole = int(probability)
    return (whole << 31) + int((probability - whole) * (1 << 31))


def request(args: list[str]) -> bytes:
    match args:
        case ["snr", sender, receiver, snr_db]:
            return struct.pack("!B6s6si", SNR_UPDATE, mac(sender), mac(receiver), int(snr_db))
        case ["snr-one-way", sender, receiver, snr_db]:
            return struct.pack("!B6s6si", ONE_WAY_SNR_UPDATE, mac(sender), mac(receiver), int(snr_db))
        case ["gray", sender, receiver, ("0" | "1") as gray]:
            return struct.pack("!B6s6sB", ONE_WAY_GRAY_UPDATE, mac(sender), mac(receiver), int(gray))
        case ["errprob", sender, receiver, probability]:
            return struct.pack("!B6s6sI", ERRPROB_UPDATE, mac(sender), mac(receiver), fixed_point(float(probability)))
        case ["position", station, x, y, z]:
            return struct.pack("!B6sfff", POSITION_UPDATE, mac(station), float(x), float(y), float(z))
    raise SystemExit(__doc__)


def call(message: bytes) -> str:
    size = 1 + len(message) + 1
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.connect(SOCKET_PATH)
        sock.sendall(message)
        reply = b""
        while len(reply) < size:
            chunk = sock.recv(size - len(reply))
            if not chunk:
                raise SystemExit(f"short reply: {reply.hex()}")
            reply += chunk
    if reply[0] != message[0] + 1 or reply[1:-1] != message:
        raise SystemExit(f"reply {reply.hex()} does not answer request {message.hex()}")
    return RESULTS[reply[-1]]


if __name__ == "__main__":
    print(call(request(sys.argv[1:])))
