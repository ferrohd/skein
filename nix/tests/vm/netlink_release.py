# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Binds a generic netlink socket to each port ID given and closes it, in the network namespace it runs in.

The kernel then tells its netlink users that a socket with that port ID was released (NETLINK_URELEASE), as when a
process that holds one exits. A VM test runs it in one namespace with the port IDs of a process in another (ADR-160).
"""

import socket
import sys

# NETLINK_GENERIC (include/uapi/linux/netlink.h), which Python's socket module does not name.
NETLINK_GENERIC = 16

for port in map(int, sys.argv[1:]):
    with socket.socket(socket.AF_NETLINK, socket.SOCK_RAW, NETLINK_GENERIC) as sock:
        sock.bind((port, 0))
