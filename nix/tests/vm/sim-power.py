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
interfaces of node 7 while it is off.

params: scenario (the run, held until the test stops it), node_state (node_state.py, the dump of a wait that times
out).
"""

import csv
import re
import runpy
import shlex
from collections.abc import Callable
from datetime import UTC, datetime, timedelta

node_state = runpy.run_path(params["node_state"])

UNIT = "skein-sim-run"
# MEASURE (#489, throwaway): an fsync load on the VM's disk through the run, and the play loop's numbers.
FSYNC_LOAD = False
LOAD = (
    "PATH=/run/current-system/sw/bin; "
    "while true; do dd if=/dev/zero of=/var/tmp/load bs=1M count=64 conv=fsync status=none; done"
)
# PROBE (#539, throwaway): skein-sim under strace (its close(2)s, timed), and its main thread's kernel stack sampled
# every 10 ms whenever it is not idle in epoll_wait.
PROBE_STRACE = True
# The sampler read nothing during a close (an empty stack: the thread is on a CPU); skein-sim watches its closes itself.
PROBE_SAMPLER = False
STRACE = "strace -f --seccomp-bpf -T -tt -e trace=close -o /var/tmp/strace.txt "
# No fork per sample: bash's mapfile reads the stack, and a read that times out on an empty pipe sleeps.
SAMPLER = (
    "PATH=/run/current-system/sw/bin; exec 9<> <(:); p=; "
    "while true; do "
    '[ -z "$p" ] && p=$(pidof skein-sim); '
    'if [ -n "$p" ] && mapfile -t lines < /proc/$p/stack 2>/dev/null; then s="${lines[*]}"; '
    'case "$s" in *ep_poll*|"") ;; *) echo "$EPOCHREALTIME $s" ;; esac; fi; '
    "read -t 0.01 -u 9; done > /var/tmp/stacks"
)
RUNS = "/var/lib/skein-sim/runs/sim-power"
NODES = (1, 4, 7)
# The current run of a node's mesh5 supplicant.
MESH5_RUN = "journalctl _SYSTEMD_INVOCATION_ID=$(systemctl show -p InvocationID --value skein-static-wpa-mesh5) -o cat"
# How long a node on again takes to join on mesh5: its boot, then a CAC of its own, 60 s (ADR-109).
MESH5_BACK = timedelta(seconds=90)
# How long a node on again takes to be reached once its mesh5 is back, as with a real node that reboots within the 200-s
# originator timeout:
# - its batman restarts its broadcast sequence numbers, and its peers drop its broadcasts (ARP requests among them) until
#   their reset protection ends, 30 s (BATADV_RESET_PROTECTION_MS);
# - a peer whose best route to it went over its mesh5 keeps that dead route until its mesh5 is back. Stock batman V
#   leaves a router only for an OGM 5 sequence numbers newer (04 §2.1), and the node's restarted ones are older; fast
#   repair (S5, 04 §6) ends that.
BACK = 60


def address(node: int) -> str:
    """Node N's br0 address (04 §9)."""
    return f"10.73.{node}.1"


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def maybe_inside(node: int, command: str) -> str:
    """The output of a command in a node's container, or nothing if it fails."""
    status, out = machine.execute(in_container(node, command))
    return out if status == 0 else ""


def reaches(source: int, target: int) -> bool:
    """Whether node `source` gets a reply from node `target`'s br0."""
    status, _ = machine.execute(in_container(source, f"ping -c 1 -W 1 {address(target)}"))
    return status == 0


def unreachable(source: int, target: int) -> bool:
    """Whether node `source` gets no reply from node `target` in three tries."""
    status, _ = machine.execute(in_container(source, f"ping -c 3 -W 1 {address(target)}"))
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
    return machine.succeed(f"journalctl -u container@skein-{node}.service -o cat")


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
            in_container(node, f"ping -c 1 -W 1 {address(4 if node != 4 else 1)}; ip neigh; ip -br addr")
        )
        parts.append(pinged)
        parts.append(maybe_inside(node, "journalctl --list-boots"))
        parts.append(node_state["dump"](machine, node))
    parts.append("--- skein-sim\n" + machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E 'event|kind=' || true"))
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
    return list(csv.DictReader(machine.succeed(f"cat {path}").splitlines()))


def utc(at: float) -> str:
    """PROBE (#539): a Unix time as the journal's UTC time of day."""
    return datetime.fromtimestamp(at, tz=UTC).strftime("%H:%M:%S.%f")


def run_seconds(line: str, field: str) -> float:
    """A field of skein-sim's log line in seconds of the run."""
    match = re.search(rf"\b{field}=([0-9.]+)", line)
    assert match, line
    return float(match.group(1))


machine.wait_for_unit("multi-user.target")
if FSYNC_LOAD:
    machine.succeed(f"systemd-run --unit=fsync-load /run/current-system/sw/bin/sh -c {shlex.quote(LOAD)}")

with subtest("a run with power events starts, and each node reaches its neighbours"):
    # The kernel names a device whose unregistration waits more than 1 s for its last reference (default 10 s).
    machine.succeed("sysctl -w net.core.netdev_unregister_timeout_secs=1")
    if PROBE_SAMPLER:
        machine.succeed(
            "systemd-run --unit=stack-sampler --expand-environment=no "
            f"/run/current-system/sw/bin/bash -c {shlex.quote(SAMPLER)}"
        )
    traced = STRACE + "$(command -v skein-sim)" if PROBE_STRACE else "skein-sim"
    machine.succeed(f"systemd-run --unit={UNIT} {traced} run {params['scenario']}")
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
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"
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
    # Node 7's radios are gone about 2.5 s after it leaves the air (ADR-108); its interfaces come back once it is on.
    off, on = float(played[("crash", "7")]["off_s"]), float(played[("node_up", "7")]["on_s"])
    sampled = [float(r["t_s"]) for r in rows(f"{run}/metrics/interfaces.csv") if r["node"] == "7"]
    assert not [t for t in sampled if off + 5 <= t < 90], sampled
    assert [t for t in sampled if t >= on], sampled

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    if FSYNC_LOAD:
        machine.succeed("systemctl stop fsync-load")
    machine.log("MEASURE fsync load: " + str(FSYNC_LOAD))
    machine.log("MEASURE " + machine.succeed(f"journalctl -u {UNIT} -o cat | grep 'measure: tick lateness'"))
    machine.log("MEASURE events.csv\n" + machine.succeed(f"cat {run}/events.csv"))
    # PROBE (#539, throwaway): the power steps' timings, the late ticks and the long polls, with the journal's times.
    probe = machine.succeed(
        f"journalctl -u {UNIT} -o short-precise | grep -E 'probe:|: event |jammer|testbed up|measure:' || true"
    )
    machine.log("PROBE\n" + probe)
    machine.log(
        "PROBE dmesg\n" + machine.succeed("dmesg | grep -iE 'unregister|waiting|hwsim|hung|batman|br0' || true")
    )
    if PROBE_STRACE:
        slow = "awk '{ d = $NF; gsub(/[<>]/, \"\", d); if (d + 0 >= 0.005) print }' /var/tmp/strace.txt"
        machine.log("PROBE strace: close(2)s of 5 ms or more\n" + machine.succeed(slow))
        machine.log("PROBE strace lines: " + machine.succeed("wc -l < /var/tmp/strace.txt"))
    if PROBE_SAMPLER:
        machine.succeed("systemctl stop stack-sampler")
        # Consecutive samples with the same stack, as one range: from, to, samples, the stack (innermost first).
        ranges: list[tuple[float, float, int, str]] = []
        for sample in machine.succeed("cat /var/tmp/stacks").splitlines():
            at, _, stack = sample.partition(" ")
            frames = re.sub(r"\+0x[0-9a-f]+/0x[0-9a-f]+", "", stack).replace("[<0>] ", "").split()
            text = " < ".join(frames)
            when = float(at)
            if ranges and ranges[-1][3] == text and when - ranges[-1][1] < 0.1:
                first, _, count, _ = ranges[-1]
                ranges[-1] = (first, when, count + 1, text)
            else:
                ranges.append((when, when, 1, text))
        machine.log(
            "PROBE stacks of skein-sim's main thread, not in epoll_wait\n"
            + "\n".join(f"{utc(first)}..{utc(last)} n={count} {text}" for first, last, count, text in ranges)
        )
    machine.log("PROBE sysrq\n" + machine.succeed("dmesg | sed -n '/sysrq:/,$p'"))
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "stopped; testbed removed" in journal, journal
    assert machine.succeed("ls /run/netns 2>/dev/null || true").split() == []
