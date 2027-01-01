# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-reboot (#278): node 4 of nodes 1, 4 and 7 in line goes off and comes back, a cycle at a time, and both
its neighbours peer with its new instance again on each band.

Node 4's new instance has new radios and interfaces, so a station it lists as ESTAB is a peering its neighbour made
with the new instance, whatever the neighbour still holds of the old one. Each cycle waits for:
- mesh24: both peerings, from the moment node 4 is on the air;
- mesh5: node 4's join after a CAC of its own (ADR-109), then both peerings.
Each neighbour's journal since the cycle tells whether it got node 4's CLOSE and whether it peered again: its peering
milestones (node_state.py's MILESTONES, SAE's steps too with skein.staticMesh.debug) go into the cycle's outcome. A
`stalled-` cycle stalls node 4's supplicants through its new peerings (STALL); `fast-retransmission` is no power event:
node 4 joins again with SAE retransmitting at once (FAST_RETRANSMISSION), and the cycle after it shows what its
neighbours kept of that peering.

With check off (experiments), a cycle that does not recover is recorded, not failed: $out/sim-reboot holds each
cycle's outcome (result.json), every node's supplicant journals, whole, and the run's directory.

Node 4's stations are read from simhost in its namespace, not in its container (#546): a cycle polls them until PEERED
after mesh5's join, up to 160 s after node 4 is on again, so a poll may meet the next cycle's power event, and a
command in its container could hold up the halt. The container is entered only between node 4's power events: for its
journal, from the cycle's event, once logged, until MESH5_JOINED after, well before the next cycle's; for the fast
retransmission's wpa_cli, in a cycle without one; for the dump of a cycle that does not recover, only when no cycle
follows; for the record, after the last cycle. Its neighbours have no power events.

params: scenario (the run), cycles (their kinds, in order), cycle_starts (each cycle's first power event, in seconds
of the run), check, node_state (node_state.py, the dump of a wait that times out), guest_files (guest_files.py, which
reads a file or a long output whole).
"""

import json
import re
import runpy
import shlex
import tempfile
import time
from collections.abc import Callable
from datetime import timedelta

node_state = runpy.run_path(params["node_state"])
guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
NODES = (1, 4, 7)
REBOOTED = 4
NEIGHBOURS = (1, 7)
BANDS = ("mesh24", "mesh5")
SUFFIX = {"mesh24": "24", "mesh5": "05"}
# The peerings after node 4 is on again: mesh24 joins at its boot; mesh5 after a CAC of its own, 60 s (ADR-109).
PEERED = timedelta(seconds=60)
MESH5_JOINED = timedelta(seconds=100)
OUT = "/tmp/sim-reboot"
# A loaded node: node 4's supplicants stopped for 1.5 s and run for 20 ms in turn for about 100 s, through both bands'
# new peerings. Each answer from a neighbour waits up to 1.5 s, beyond SAE's retransmission period (1 s,
# dot11RSNASAERetransPeriod), and its event loop runs an expired timer before it reads its sockets (eloop.c), as the lag
# of a loaded simhost does (about 1 s seen in sim-power, #361). The processes are found by name in node 4's namespace.
STALL = (
    "supplicants() { for p in $(ip netns pids skein-4); do"
    ' [ "$(cat /proc/$p/comm 2>/dev/null)" = wpa_supplicant ] && echo $p; done; };'
    " for i in $(seq 66); do p=$(supplicants); kill -STOP $p; sleep 1.5; kill -CONT $p; sleep 0.02; done"
)
# Node 4 leaves and joins a band again with SAE's retransmission period at 1 ms (BAND replaced), so it sends its Confirm
# again before its neighbour's can reach it, as a supplicant on a loaded node or medium does a second later.
FAST_RETRANSMISSION = (
    "pid=$(systemctl show -p MainPID --value skein-static-wpa-BAND);"
    ' cli="$(dirname "$(readlink /proc/$pid/exe)")/wpa_cli -p /run/wpa_supplicant -s /tmp -i BAND";'
    " $cli set dot11RSNASAERetransPeriod 1 && $cli mesh_group_remove BAND && $cli mesh_group_add 0"
)
# The lines of a neighbour's journal that tell what became of node 4's peering.
MILESTONES = re.compile(node_state["MILESTONES"])


def mac(node: int, band: str) -> str:
    """The 04 §9 MAC of node N's band."""
    return f"02:73:00:{node:02x}:00:{SUFFIX[band]}"


def in_container(node: int, command: str) -> str:
    return node_state["in_container"](node, command)


def in_namespace(node: int, command: str) -> str:
    return node_state["in_namespace"](node, command)


def maybe(command: str) -> str:
    """The output of a command, or nothing if it fails."""
    status, out = machine.execute(command)
    return out if status == 0 else ""


def plinks(node: int, band: str) -> dict[str, str]:
    """The mesh stations of a node's band: MAC -> plink state, from its namespace, which holds the band's netdev."""
    found: dict[str, str] = {}
    station = None
    for line in maybe(in_namespace(node, f"iw dev {band} station dump")).splitlines():
        if match := re.match(r"Station ([0-9a-f:]{17})", line):
            station = match.group(1)
        elif station and (match := re.match(r"\s*mesh plink:\s*(\S+)", line)):
            found[station] = match.group(1)
    return found


def peered(band: str) -> set[int]:
    """The neighbours node 4's new instance has an established peering with on a band."""
    stations = plinks(REBOOTED, band)
    return {n for n in NEIGHBOURS if stations.get(mac(n, band)) == "ESTAB"}


def wall_clock() -> float:
    return float(machine.succeed("date +%s.%N"))


def wait_until(condition: Callable[[], bool], deadline: float) -> float | None:
    """Polls `condition()` until it holds or the VM's clock passes `deadline`; returns the time it held."""
    while True:
        now = wall_clock()
        if condition():
            return now
        if now > deadline:
            return None
        time.sleep(1)


def power_line(kind: str, nth: int) -> str:
    """skein-sim's line for node 4's `nth` power event of `kind`, once done."""
    pattern = rf": event .*kind={kind} event={kind} on node {REBOOTED}"
    machine.wait_until_succeeds(
        f"[ $(journalctl -u {UNIT} -o cat | grep -cE {shlex.quote(pattern)}) -ge {nth} ]",
        timeout=timedelta(seconds=300),
    )
    lines = machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E {shlex.quote(pattern)}").splitlines()
    return lines[nth - 1]


def run_seconds(line: str, field: str) -> float | None:
    match = re.search(rf"\b{field}=([0-9.]+)", line)
    return float(match.group(1)) if match else None


def journal_since(node: int, band: str, since: float) -> str:
    """A band's supplicant journal in a node's container since `since`, read whole (guest_files.py): a piece the
    console dropped could hide the join or a milestone. Nothing, as from `maybe`, when the container is not running."""
    journal = f"journalctl -u skein-static-wpa-{band} -o short-unix --since=@{int(since)} --no-pager -q"
    return guest_files["output"](machine, in_container(node, journal) + " || true").decode()


def mesh5_joined_since(since: float) -> bool:
    return "MESH-GROUP-STARTED" in journal_since(REBOOTED, "mesh5", since)


def dump(nodes: tuple[int, ...] = NODES) -> str:
    return "\n".join(node_state["dump"](machine, node) for node in nodes)


machine.wait_for_unit("multi-user.target")
results: list[dict[str, object]] = []
seen = {"reboot": 0, "node_up": 0}

with subtest("a run starts, and node 4 peers with both neighbours on both bands"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    # t = 0 is when every container has booted, as skein-sim logs the testbed up.
    (up,) = machine.succeed(f"journalctl -u {UNIT} -o short-unix | grep 'testbed up'").splitlines()
    t0 = float(up.split()[0])
    for band in BANDS:
        if wait_until(lambda band=band: peered(band) == set(NEIGHBOURS), t0 + 150) is None:
            machine.log(dump())
            raise AssertionError(f"node 4 never peered on {band}")

for index, (kind, start) in enumerate(zip(params["cycles"], params["cycle_starts"], strict=True)):
    with subtest(f"cycle {index + 1}, {kind} of node 4 at {start} s: both neighbours peer with it again"):
        # Just before the cycle's first event (a lost CLOSE cuts link 4–7 1 s before the reboot).
        mark = t0 + start - 3
        while wall_clock() < mark:
            time.sleep(1)
        if kind.startswith("stalled-"):
            machine.succeed(
                f"systemd-run --unit=stall-{index} --setenv=PATH=/run/current-system/sw/bin sh -c {shlex.quote(STALL)}"
            )
        if kind == "fast-retransmission":
            # Not a power event: the same instance joins again.
            for band in BANDS:
                machine.succeed(in_container(REBOOTED, FAST_RETRANSMISSION.replace("BAND", band)))
            on = wall_clock()
            outcome: dict[str, object] = {"cycle": index + 1, "kind": kind, "event": "joined again"}
        else:
            power = "node_up" if kind.endswith("crash") else "reboot"
            seen[power] += 1
            line = power_line(power, seen[power])
            on = t0 + (run_seconds(line, "on_s") or 0.0)
            outcome = {"cycle": index + 1, "kind": kind, "event": line.split(": event ")[-1]}
        mesh24 = wait_until(lambda: peered("mesh24") == set(NEIGHBOURS), on + PEERED.total_seconds())
        outcome["mesh24_peered_s"] = None if mesh24 is None else round(mesh24 - on, 1)
        outcome["mesh24_peers"] = sorted(peered("mesh24"))
        joined = wait_until(lambda mark=mark: mesh5_joined_since(mark), on + MESH5_JOINED.total_seconds())
        outcome["mesh5_joined_s"] = None if joined is None else round(joined - on, 1)
        if joined is not None:
            mesh5 = wait_until(lambda: peered("mesh5") == set(NEIGHBOURS), joined + PEERED.total_seconds())
            outcome["mesh5_peered_s"] = None if mesh5 is None else round(mesh5 - joined, 1)
        outcome["mesh5_peers"] = sorted(peered("mesh5"))
        # What each neighbour logged of node 4 since the cycle began.
        for neighbour in NEIGHBOURS:
            for band in BANDS:
                logged = [
                    line
                    for line in journal_since(neighbour, band, mark).splitlines()
                    if mac(REBOOTED, band) in line and MILESTONES.search(line)
                ]
                outcome[f"node{neighbour}_{band}"] = logged
        results.append(outcome)
        machine.log(json.dumps(outcome, indent=1))
        recovered = outcome["mesh24_peers"] == list(NEIGHBOURS) and outcome["mesh5_peers"] == list(NEIGHBOURS)
        if not recovered:
            # Node 4's container only when no cycle follows: its waits may have run into the next cycle's power event.
            # So with check on, a failing cycle that is not the last logs no dump of node 4.
            machine.log(dump(NODES if index == len(params["cycles"]) - 1 else NEIGHBOURS))
            if params["check"]:
                raise AssertionError(f"cycle {index + 1} ({kind}): node 4 not peered again: {outcome}")

with subtest("the record: each cycle's outcome and every node's supplicant journals"):
    machine.succeed(f"mkdir -p {OUT}/journals")
    with tempfile.NamedTemporaryFile("w", suffix=".json") as record:
        json.dump(results, record, indent=1)
        record.flush()
        machine.copy_from_host(record.name, f"{OUT}/result.json")
    machine.log(dump())
    for node in NODES:
        for band in BANDS:
            machine.execute(
                in_container(node, f"journalctl -u skein-static-wpa-{band} -o short-unix --no-pager")
                + f" > {OUT}/journals/node{node}-{band}.log"
            )
    machine.execute(f"journalctl -u {UNIT} -o short-unix --no-pager > {OUT}/journals/skein-sim.log")
    machine.execute(f"cp -r /var/lib/skein-sim/runs/sim-reboot {OUT}/runs")
    machine.copy_from_machine(OUT, "")

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    assert "stopped; testbed removed" in machine.succeed(f"journalctl -u {UNIT} -o cat")
