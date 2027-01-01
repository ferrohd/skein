# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""What a sim node's mesh looks like from inside its container, for the VM tests' waits that time out (#278).

The sim VM tests load it with runpy from params["node_state"], as kernel.py loads check.py. `dump` runs each command in
the node's container, with the container's own tools, and labels its output:
- per band, its wpa_supplicant: the unit's state, the last lines of its journal and the last of its peering milestones
  (MILESTONES), over every boot of the container; the process's state and kernel wait channel, and its netlink sockets
  with their queued bytes (Rmem) and drops, which tell a stalled event loop from frames that never came; its control
  socket's `ping` and `all_sta`, with the wpa_cli of the running binary;
- per band, mac80211's mesh stations (`iw station dump`: plink state, inactive time, counters);
- batman's neighbours and originators.
`in_container` and `in_namespace` are the command lines the tests reach a node with: in its container, or from simhost
in its network namespace.
"""

import shlex
from typing import Protocol

BANDS = ("mesh24", "mesh5")

# The lines of a supplicant's journal that tell what became of its peerings (an extended regex, for grep -E and re):
# with skein.staticMesh.debug (`-dd`), its SAE states and retransmissions, the frames it refused or dropped
# (src/ap/ieee802_11.c, src/common/sae.c, wpa_supplicant/mesh_mpm.c of wpa_supplicant 2.12.2); always, the peering
# events.
MILESTONES = (
    "SAE: State|SAE: Peer .* state=|retransmit timer|Group information not yet initialized|Sync > dot11RSNASAESync"
    "|Silently ignore|re-use of previous|temporarily disabled|SAE not yet accepted|doing reauthentication"
    "|not yet known|authentication reply: .*resp=[1-9]|auth_transaction=[0-9] status_code=[1-9]|closed with reason"
    "|MESH-|new peer notification|MPM: Received PLINK action"
)

# A band's wpa_supplicant process (BAND replaced): its state, its netlink sockets as /proc/net/netlink lists them (the
# socket inode is the 10th column) and its control socket (ctrl_interface, 04 §4.1). wpa_cli waits 10 s for a reply; its
# own socket goes to /tmp, as nixpkgs' default directory for it (/run/wpa_supplicant/client) does not exist here.
SUPPLICANT = r"""
pid=$(systemctl show -p MainPID --value skein-static-wpa-BAND)
if [ -z "$pid" ] || [ "$pid" = 0 ]; then echo "no process"; exit 0; fi
echo "pid $pid: $(grep '^State:' /proc/$pid/status), wchan $(cat /proc/$pid/wchan)"
inodes=$(for fd in /proc/$pid/fd/*; do readlink "$fd"; done | sed -n 's/^socket:\[\([0-9]*\)\]$/\1/p' | tr '\n' ' ')
awk -v inodes="$inodes" \
  'BEGIN { n = split(inodes, list, " "); for (i = 1; i <= n; i++) ours[list[i]] } NR == 1 || ($10 in ours)' \
  /proc/net/netlink
cli="$(dirname "$(readlink /proc/$pid/exe)")/wpa_cli -p /run/wpa_supplicant -s /tmp -i BAND"
echo "ping: $($cli ping)"
echo "all_sta:"
$cli all_sta
"""


class Machine(Protocol):
    """What `dump` needs of the test driver's machine."""

    def execute(self, command: str) -> tuple[int, str]: ...


def in_container(node: int, command: str) -> str:
    """The command line that runs a shell command in node N's container, with its own tools."""
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def in_namespace(node: int, command: str) -> str:
    """The command line that runs a shell command from simhost in node N's network namespace, with simhost's tools.
    The testbed keeps the namespace from its setup to its teardown. Unlike a process in the node's container, the
    command neither dies with the container nor holds up its halt (#546)."""
    return f"ip netns exec skein-{node} sh -c " + shlex.quote(command)


def dump(machine: Machine, node: int, lines: int = 200) -> str:
    """Node N's wpa_supplicants, mesh stations and batman tables, each output under what it shows."""
    shown: list[tuple[str, str]] = []
    for band in BANDS:
        unit = f"skein-static-wpa-{band}"
        journal = f"journalctl -u {unit} -o short-monotonic --no-pager"
        shown += [
            (f"{unit}, its last {lines} lines", f"systemctl is-active {unit}; {journal} -n {lines}"),
            (
                f"{unit}, its last {lines} milestones",
                f"{journal} | grep -E {shlex.quote(MILESTONES)} | tail -n {lines}",
            ),
            (f"{band}'s wpa_supplicant process", SUPPLICANT.replace("BAND", band)),
            (f"{band}'s stations", f"iw dev {band} station dump"),
        ]
    shown += [
        ("batman's neighbours", "batctl meshif bat0 neighbors"),
        ("batman's originators", "batctl meshif bat0 originators"),
    ]
    parts = []
    for label, command in shown:
        _, out = machine.execute(in_container(node, command))
        parts.append(f"--- node {node}: {label}\n{out}")
    return "\n".join(parts)
