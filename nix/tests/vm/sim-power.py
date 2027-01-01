# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-power (S2.09b; 08 §2.4, §4, ADR-108): skein-sim plays a node's power events on the testbed, each logged
once done with when its node went off and came back on the air.

Nodes 1 (with an EUD), 4 and 7 stand 100 m apart in line. Each event is checked by what it does, once skein-sim has
logged it:
- crash of 7 at 60 s: its container's init is killed, and with it every process in it (systemd-nspawn reports it
  terminated by signal KILL), and it stays down, the template's restart cancelled; its namespace holds no radio and no interface but the loopback; node 4 no longer reaches it;
- node_up of 7 at 90 s: its radios are new wiphys of the same names; it boots and node 4 reaches it again;
- node_down of 1 at 180 s: a clean stop, then off the air; its EUD port is down, so its EUD has no carrier;
- node_up of 1 at 210 s: its EUD gets its carrier back, and node 4 reaches it again;
- reboot of 4 at 310 s: a new instance of its container, and its neighbours reach it again.
A node on again has new radios, so its mesh5 joins only after a CAC of its own: nodes share no DFS state (ADR-109), and
the new wiphy inherits nothing from its neighbours, which hold the channel available.
The run's events.csv gives each power event the times its journal line gives (ADR-111), and the metrics have no
interfaces of node 7 while it is off. Its memory.csv holds every node's container from t = 0, read from its cgroup, and
none of node 7's while its container is stopped; simhost.csv holds simhost's memory each second; run.toml holds the
setup's time and each container's boot as the `testbed up` line gives them (ADR-223).
No mesh interface leaves its channel or stops beaconing while its node is on the air (#388): a node's own interface
taken out of its mesh by another node's released netlink socket (ADR-160) was deaf to its peers, which kept it as a
peer, and the test passed. A mesh5 interface is judged from its join, not through its CAC (#752). The same check runs
in the dump of a wait that times out, so such a failure names the radio.
Pings run from simhost in a node's namespace, not in its container: node_up of 1's wait for node 4's reach may last
until about 360 s, past node 4's reboot at 310 s, which halts node 4's container (#546).

params: scenario (the run, held until the test stops it), node_state (node_state.py, the dump of a wait that times
out), guest_files (guest_files.py, which reads a file or a long output whole), power (the scenario's power events: at,
kind, node).
"""

import itertools
import math
import re
import runpy
import shlex
import tomllib
from collections import Counter, defaultdict
from collections.abc import Callable
from datetime import datetime, timedelta

node_state = runpy.run_path(params["node_state"])
guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-power"
NODES = (1, 4, 7)
# The scenario's power events: when each is due, its kind and its node.
POWER = sorted((float(event["at"]), event["kind"], int(event["node"])) for event in params["power"])
# The current run of a node's mesh5 supplicant.
MESH5_RUN = "journalctl _SYSTEMD_INVOCATION_ID=$(systemctl show -p InvocationID --value skein-static-wpa-mesh5) -o cat"
# Each join of a node's mesh5 supplicant on every boot of its container, with its Unix time: the supplicant logs
# MESH-GROUP-STARTED once the kernel's join returned, its radio on its channel (wpa_supplicant/mesh.c). Read on simhost
# from the container's root (the template's /var/lib/nixos-containers), so a node that is off has its own too.
MESH5_JOINS = (
    "journalctl --root=/var/lib/nixos-containers/skein-{node} -u skein-static-wpa-mesh5 -o short-unix --no-pager -q"
    " | grep -F MESH-GROUP-STARTED || true"
)
# How long a node on again takes to join on mesh5: its boot, then a CAC of its own, 60 s (ADR-109).
MESH5_BACK = timedelta(seconds=90)
# How long a node on again takes to be reached once its mesh5 is back, as with a real node that reboots within the 400-s
# originator purge (2 × BATADV_PURGE_TIMEOUT):
# - its batman numbers its broadcasts from 2 again, and its peers drop each new number they took from its old instance
#   among the last 64 (BATADV_TQ_LOCAL_WINDOW_SIZE) until its count passes them: its ARP requests among them. The 30-s
#   reset protection plays no part in a single restart, and its bridge loop avoidance, which holds its broadcasts for
#   about 30 s after its bat0 starts, is over by the time its mesh5 is back (sim-bcast-restart, #420);
# - a peer whose best route to it went over its mesh5 keeps that dead route until its mesh5 is back. Stock batman V
#   leaves a router only for an OGM 5 sequence numbers newer (04 §2.1), and the node's restarted ones start at random
#   (bat_v_ogm.c); fast repair (S5, 04 §6) ends that.
BACK = 60


def address(node: int) -> str:
    """Node N's br0 address (04 §9)."""
    return f"10.73.{node}.1"


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def in_namespace(node: int, command: str) -> str:
    """node_state.py's. A ping needs nothing else of the node: its br0, its routes and its firewall are all in the
    namespace."""
    return node_state["in_namespace"](node, command)


def maybe_inside(node: int, command: str) -> str:
    """The output of a command in a node's container, or nothing if it fails."""
    status, out = machine.execute(in_container(node, command))
    return out if status == 0 else ""


def reaches(source: int, target: int) -> bool:
    """Whether node `source` gets a reply from node `target`'s br0."""
    status, _ = machine.execute(in_namespace(source, f"ping -c 1 -W 1 {address(target)}"))
    return status == 0


def unreachable(source: int, target: int) -> bool:
    """Whether node `source` gets no reply from node `target` in three tries."""
    status, _ = machine.execute(in_namespace(source, f"ping -c 3 -W 1 {address(target)}"))
    return status != 0


def wiphys(node: int) -> dict[str, str]:
    """The wiphys in a node's namespace: name -> index."""
    found: dict[str, str] = {}
    listing = machine.succeed(f"ip netns exec skein-{node} ls /sys/class/ieee80211").split()
    for name in listing:
        found[name] = machine.succeed(f"ip netns exec skein-{node} cat /sys/class/ieee80211/{name}/index").strip()
    return found


def links(node: int) -> dict[str, str]:
    """The interfaces in a node's namespace: name -> `ip -o link` line."""
    lines = machine.succeed(f"ip -n skein-{node} -o link show").splitlines()
    return {line.split(": ")[1].split("@")[0]: line for line in lines}


def unit_journal(node: int) -> str:
    # Read whole (guest_files.py): a piece the console dropped could hide a line a check wants absent.
    return guest_files["output"](machine, f"journalctl -u container@skein-{node}.service -o cat").decode()


def is_active(node: int) -> str:
    _, out = machine.execute(f"systemctl is-active container@skein-{node}.service")
    return out.strip()


def invocation(node: int) -> str:
    return machine.succeed(f"systemctl show -p InvocationID --value container@skein-{node}.service").strip()


def logged(pattern: str) -> str:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`; returns the line."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=180)
    )
    return machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E {shlex.quote(pattern)}").strip()


def state() -> str:
    """What every node looks like, for a wait that times out: its container, its namespace, its addresses, and its
    supplicants, stations and batman tables (node_state.py)."""
    parts = []
    for node in NODES:
        parts.append(f"--- node {node}: {is_active(node)}, links {list(links(node))}, wiphys {wiphys(node)}")
        _, pinged = machine.execute(
            in_namespace(node, f"ping -c 1 -W 1 {address(4 if node != 4 else 1)}; ip neigh; ip -br addr")
        )
        parts.append(pinged)
        parts.append(maybe_inside(node, "journalctl --list-boots"))
        parts.append(node_state["dump"](machine, node))
    parts.append("--- skein-sim\n" + machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E 'event|kind=' || true"))
    parts.append(silent_so_far())
    return "\n".join(parts)


def wait_for(condition: Callable[[], bool], timeout: timedelta) -> None:
    """Waits until `condition()` holds; on a timeout, logs every node before failing."""
    try:
        retry(lambda _: condition(), timeout=timeout)
    except Exception:
        machine.log(state())
        raise


def mesh5_back(node: int) -> None:
    """Waits until the current run of a node's mesh5 supplicant joined, which it does after a CAC of its own."""
    wait_for(lambda: "MESH-GROUP-STARTED" in maybe_inside(node, MESH5_RUN), timeout=MESH5_BACK)
    run = maybe_inside(node, MESH5_RUN)
    marks = [run.find(mark) for mark in ("DFS-CAC-START", "DFS-CAC-COMPLETED success=1", "MESH-GROUP-STARTED")]
    assert -1 not in marks and marks == sorted(marks), run


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def run_dir() -> str:
    (run,) = machine.succeed(f"ls {RUNS}").split()
    return f"{RUNS}/{run}"


def on_air(node: int, played: list[dict[str, str]]) -> list[tuple[float, float]]:
    """The stretches a node was on the air in: from the run's start, or from when a power event put it back on the air
    (events.csv's on_s), until its next power event is due. A power event not yet in events.csv starts no stretch."""
    stretches = []
    start: float | None = 0.0
    for at, kind, of in POWER:
        if of != node:
            continue
        if start is not None:
            stretches.append((start, at))
        row = next(
            (r for r in played if (r["kind"], r["node"]) == (kind, str(node)) and float(r["t_s"]) >= at),
            None,
        )
        start = float(row["on_s"]) if row and row["on_s"] else None
    if start is not None:
        stretches.append((start, math.inf))
    return stretches


def silent(
    interfaces: list[dict[str, str]],
    airtime: list[dict[str, str]],
    channel: list[dict[str, str]],
    played: list[dict[str, str]],
    joins: dict[int, list[float]],
) -> list[str]:
    """Each mesh interface that left its channel, or whose radio sent no beacon in a whole second, while its node was on
    the air (#388). Once on a channel in a stretch on the air, an interface stays on one until the stretch ends; and
    once its radio beacons there, it beacons every 200 TU (04 §4.1), so in every whole second until its last dump on a
    channel. A mesh5 interface is judged from the first dump after its supplicant's first join in the stretch (`joins`,
    #752): at its CAC's end its radio is on no channel until the supplicant joins, for a few ms (net/mac80211/mlme.c
    releases the channel before it reports CAC_FINISHED), so a radio leaving its channel during its CAC is not judged
    here (owner decision of 2026-12-31 on #752). Only the seconds both files hold are judged, without the band's
    records wmediumd lost (`missed`), any of which could be a beacon: the run writes each second into airtime.csv,
    then channel.csv, once a second while the test reads one file, then the other, so a second written between the
    two reads is in channel.csv alone, without its beacons (#802; owner decision of 2026-12-31). airtime.csv's last
    second is the last it holds: it has a row for each band, node and category with a frame in a second, and every
    second of the run has beacons."""
    beacons: Counter[tuple[int, str, int]] = Counter()
    for r in airtime:
        if r["category"] == "beacon" and r["node"]:
            beacons[(int(r["node"]), r["band"], int(float(r["t_s"])))] += int(r["frames"])
    written = max((int(float(r["t_s"])) for r in airtime), default=-1)
    judged = {
        (r["band"], second) for r in channel if r["missed"] == "0" and (second := int(float(r["t_s"]))) <= written
    }
    found = []
    for node in NODES:
        for start, end in on_air(node, played):
            for band in node_state["BANDS"]:
                # A mesh5 interface that did not join in the stretch is not judged in it.
                joined = -math.inf if band != "mesh5" else next((t for t in joins[node] if start <= t < end), None)
                if joined is None:
                    continue
                dumps = sorted(
                    (float(r["t_s"]), r["frequency_mhz"] != "")
                    for r in interfaces
                    if (r["node"], r["band"]) == (str(node), band)
                    and start <= float(r["t_s"]) < end
                    and float(r["t_s"]) > joined
                )
                on = [t for t, tuned in dumps if tuned]
                if not on:
                    continue
                off = [t for t, tuned in dumps if not tuned and t > on[0]]
                if off:
                    found.append(f"node {node} {band}: on a channel from {on[0]:.1f} s, on none at {off[0]:.1f} s")
                last = int(off[0] if off else on[-1])
                first = next((t for t in range(int(on[0]), last) if beacons[(node, band, t)]), None)
                if first is None:
                    continue
                quiet = [t for t in range(first + 1, last) if (band, t) in judged and not beacons[(node, band, t)]]
                if quiet:
                    found.append(f"node {node} {band}: beaconing from {first} s, no beacon in the seconds {quiet}")
    return found


def mesh5_joins(run: str) -> dict[int, list[float]]:
    """When each node's mesh5 supplicant joined, in seconds of the run, in order: each join's Unix time in the journal,
    less the run's t = 0 in its run.toml (RFC 3339, in UTC)."""
    start = re.search(r'^start = "(.+)"$', guest_files["text"](machine, f"{run}/run.toml"), re.MULTILINE)
    assert start, f"{run}/run.toml has no start"
    t0 = datetime.fromisoformat(start.group(1)).timestamp()
    joins: dict[int, list[float]] = {}
    for node in NODES:
        journal = guest_files["output"](machine, MESH5_JOINS.format(node=node)).decode()
        joins[node] = sorted(float(line.split()[0]) - t0 for line in journal.splitlines())
    return joins


def silent_in_run() -> list[str]:
    """`silent` of the run's files so far."""
    run = run_dir()
    return silent(
        rows(f"{run}/metrics/interfaces.csv"),
        rows(f"{run}/metrics/airtime.csv"),
        rows(f"{run}/metrics/channel.csv"),
        rows(f"{run}/events.csv"),
        mesh5_joins(run),
    )


def silent_so_far() -> str:
    """For a wait that times out: each mesh interface that left its channel or stopped beaconing so far (#388)."""
    try:
        found = silent_in_run()
    # A command that failed (the driver's RequestedAssertionFailed) or a copy not the guest's, no run or a row not as
    # written, the shared directory: the dump says so, and the wait's own failure stands.
    except (AssertionError, KeyError, ValueError, OSError) as error:
        return f"--- silent mesh interfaces: unknown, the run's files unreadable ({error!r})"
    return "--- silent mesh interfaces (#388): " + ("; ".join(found) or "none")


def run_seconds(line: str, field: str) -> float:
    """A field of skein-sim's log line in seconds of the run."""
    match = re.search(rf"\b{field}=([0-9.]+)", line)
    assert match, line
    return float(match.group(1))


machine.wait_for_unit("multi-user.target")

with subtest("a run with power events starts, and each node reaches its neighbours"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    wait_for(lambda: reaches(1, 4) and reaches(4, 7), timeout=timedelta(seconds=55))
    radios_of_7 = wiphys(7)
    assert sorted(radios_of_7) == ["skein-7-mesh24", "skein-7-mesh5"], radios_of_7
    instance_of_4 = invocation(4)

with subtest("crash of 7 at 60 s: off the air at once, its container killed and left down, its namespace emptied"):
    line = logged(r": event .*kind=crash event=crash on node 7")
    # Off the air at its time, then the kill.
    assert 60.0 <= run_seconds(line, "off_s") < 60.5, line
    assert "on_s=" not in line, line
    assert "terminated by signal KILL" in unit_journal(7), unit_journal(7)
    assert is_active(7) == "inactive", is_active(7)
    assert wiphys(7) == {}, wiphys(7)
    assert list(links(7)) == ["lo"], links(7)
    wait_for(lambda: unreachable(4, 7), timeout=timedelta(seconds=10))
    # The template's restart was cancelled: still down.
    machine.sleep(5)
    assert is_active(7) == "inactive", is_active(7)

with subtest("node_up of 7 at 90 s: new radios, a boot, and back on the air; mesh5 joins after a CAC of its own"):
    line = logged(r": event .*kind=node_up event=node_up on node 7")
    # On the air once booted.
    assert run_seconds(line, "on_s") > 90.0, line
    renewed = wiphys(7)
    assert sorted(renewed) == sorted(radios_of_7), renewed
    assert all(renewed[name] != radios_of_7[name] for name in renewed), (radios_of_7, renewed)
    assert is_active(7) == "active", is_active(7)
    mesh5_back(7)
    wait_for(lambda: reaches(4, 7), timeout=timedelta(seconds=BACK))

with subtest("node_down of 1 at 180 s: a clean stop, then off the air; its EUD loses its carrier"):
    line = logged(r": event .*kind=node_down event=node_down on node 1")
    # Off the air once stopped.
    assert run_seconds(line, "off_s") > 180.0, line
    journal = unit_journal(1)
    assert "terminated by signal" not in journal and "Deactivated successfully" in journal, journal
    assert is_active(1) == "inactive", is_active(1)
    assert wiphys(1) == {}, wiphys(1)
    node_links = links(1)
    assert sorted(node_links) == ["lo", "usb0"], node_links
    assert "state DOWN" in node_links["usb0"], node_links
    assert "NO-CARRIER" in machine.succeed("ip -n skein-1-eud -o link show eth0")
    wait_for(lambda: unreachable(4, 1), timeout=timedelta(seconds=10))

with subtest("node_up of 1 at 210 s: its EUD gets its carrier back, and node 4 reaches it again"):
    logged(r": event .*kind=node_up event=node_up on node 1")
    wait_for(
        lambda: "NO-CARRIER" not in machine.succeed("ip -n skein-1-eud -o link show eth0"),
        timeout=timedelta(seconds=10),
    )
    mesh5_back(1)
    wait_for(lambda: reaches(4, 1), timeout=timedelta(seconds=BACK))

with subtest("reboot of 4 at 310 s: a new instance of its container, and its neighbours reach it again"):
    line = logged(r": event .*kind=reboot event=reboot on node 4")
    assert 310.0 < run_seconds(line, "off_s") < run_seconds(line, "on_s"), line
    assert invocation(4) not in ("", instance_of_4), invocation(4)
    mesh5_back(4)
    wait_for(lambda: reaches(1, 4) and reaches(7, 4), timeout=timedelta(seconds=BACK))
    machine.log(machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E ': event '"))

with subtest("events.csv: each power event's row has its journal line's times; node 7 gave no metrics while off"):
    run = run_dir()
    played = {(r["kind"], r["node"]): r for r in rows(f"{run}/events.csv")}
    for kind, node in (("crash", 7), ("node_up", 7), ("node_down", 1), ("node_up", 1), ("reboot", 4)):
        line = logged(rf": event .*kind={kind} event={kind} on node {node}")
        row = played[(kind, str(node))]
        took = re.search(r"\btook_ms=(\d+)", line)
        assert took and int(row["took_ms"]) == int(took.group(1)), (row, line)
        for field in ("off_s", "on_s"):
            logged_at = re.search(rf"\b{field}=([0-9.]+)", line)
            if logged_at:
                assert abs(float(row[field]) - float(logged_at.group(1))) < 1e-6, (field, row, line)
            else:
                assert row[field] == "", (field, row, line)
    # Node 7's radios are gone about 0.15 s after it leaves the air (#540; 2.7 s before it), well within the 5 s left for
    # the metrics, sampled each second (ADR-111); its interfaces come back once it is on.
    off, on = float(played[("crash", "7")]["off_s"]), float(played[("node_up", "7")]["on_s"])
    sampled = [float(r["t_s"]) for r in rows(f"{run}/metrics/interfaces.csv") if r["node"] == "7"]
    assert not [t for t in sampled if off + 5 <= t < 90], sampled
    assert [t for t in sampled if t >= on], sampled

with subtest("memory.csv: each node's container from t = 0, node 7's not while stopped; simhost.csv each second"):
    run = run_dir()
    played = {(r["kind"], r["node"]): r for r in rows(f"{run}/events.csv")}
    sampled: dict[int, list[float]] = defaultdict(list)
    charged: dict[int, int] = defaultdict(int)
    for row in rows(f"{run}/metrics/memory.csv"):
        sampled[int(row["node"])].append(float(row["t_s"]))
        charged[int(row["node"])] = max(charged[int(row["node"])], int(row["anon_bytes"]))
        # What the kernel says of each file (cgroup-v2.rst): shmem is part of file, and the peak, read after current,
        # is at least what current was. A container that just started may have nothing charged yet.
        assert int(row["shmem_bytes"]) <= int(row["file_bytes"]), row
        assert int(row["current_bytes"]) <= int(row["peak_bytes"]), row
    assert sorted(sampled) == list(NODES), sorted(sampled)
    assert all(charged.values()), charged
    assert all(times[0] < 1.0 for times in sampled.values()), {node: times[:2] for node, times in sampled.items()}
    # The crash is done once node 7's container is killed and stopped, which removes its cgroup; the node_up at 90 s
    # makes its radios before it boots it again.
    crash = played[("crash", "7")]
    stopped = float(crash["t_s"]) + int(crash["took_ms"]) / 1000
    assert not [t for t in sampled[7] if stopped + 1 <= t < 90], sampled[7]
    assert [t for t in sampled[7] if t >= float(played[("node_up", "7")]["on_s"])], sampled[7]
    host = rows(f"{run}/metrics/simhost.csv")
    total_kib = machine.succeed("awk '$1 == \"MemTotal:\" { print $2 }' /proc/meminfo")
    assert {int(r["mem_total_bytes"]) for r in host} == {int(total_kib) * 1024}, (host[0], total_kib)
    assert all(0 < int(r["mem_available_bytes"]) < int(r["mem_total_bytes"]) for r in host), host[0]
    times = [float(r["t_s"]) for r in host]
    # A read each second from t = 0: none missed, none twice (a late one puts the next off, never brings it on).
    assert times[0] < 1.0 and all(0.9 < b - a < 2.0 for a, b in itertools.pairwise(times)), times

with subtest("run.toml: the setup's time and each container's boot, as the 'testbed up' line gives them"):
    setup = tomllib.loads(guest_files["text"](machine, f"{run_dir()}/run.toml"))["setup"]
    boots = {int(node): ms for node, ms in setup["boot_ms"].items()}
    assert sorted(boots) == list(NODES), setup
    line = logged(r"testbed up ")
    took, slowest = (re.search(rf"\b{field}=(\d+)", line) for field in ("took_ms", "slowest_boot_ms"))
    assert took and int(took.group(1)) == setup["took_ms"], (line, setup)
    assert slowest and int(slowest.group(1)) == max(boots.values()), (line, setup)
    assert 0 < max(boots.values()) <= setup["took_ms"], setup

with subtest("no mesh interface left its channel or stopped beaconing while its node was on the air (#388)"):
    # A mesh5 interface is judged from its join (#752), so each join must have been read: every node's mesh5 joined in
    # its last stretch on the air (mesh5_back), and in each earlier one that lasted a boot and a CAC.
    run = run_dir()
    joins = mesh5_joins(run)
    played_rows = rows(f"{run}/events.csv")
    for node in NODES:
        stretches = on_air(node, played_rows)
        for start, end in stretches:
            if (start, end) == stretches[-1] or end - start >= MESH5_BACK.total_seconds():
                assert any(start <= t < end for t in joins[node]), (node, start, end, joins[node])
    found = silent_in_run()
    if found:
        machine.log(state())
    assert not found, found

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "stopped; testbed removed" in journal, journal
    assert machine.succeed("ls /run/netns 2>/dev/null || true").split() == []
