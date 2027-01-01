# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-bcast-restart (#420, S2.28): which of a rebooted node's batman-adv broadcasts its neighbours drop, and
why: batman's broadcast window of 64 numbers and its 30-s reset protection, and bridge loop avoidance's (BLA's) hold
after bat0 starts.

Each run is a skein-sim run of nodes 1, 4 and 7 in line, mesh24 alone: node 7 reboots at the scenario's times and sends
probes in the run's phases, `ping -b` to the mesh subnet's broadcast address or a ping to 224.0.0.1. Node 4's mesh24 is
captured (node 7's batman broadcasts, and node 4's re-floods of them), and so are the bat0 of nodes 4 and 1 (what batman
handed up). Node 4 re-floods a broadcast only once its window took it (batadv_recv_bcast_packet, routing.c), and it has
two neighbours, so a number of node 7's that node 4 heard and never re-flooded was dropped. A watcher in node 7's
namespace notes when each new bat0 appears and when node 7 first has a batman neighbour; in a run with BLA off it turns
BLA off on every node at the start and on node 7's new bat0 at once (a frame BLA holds back takes no number).

Kept in $out/sim-bcast-restart/:
- <run>/: the run's directory, the captures, the watchers' times;
- seqnos.csv: each number of node 7's node 4 heard: when, what it carried, whether node 4 re-flooded it, whether node 4
  and node 1 handed it up (probes and the EUD's datagrams), and what batman's window does with it, replayed from the
  numbers heard (`window`), and whether that is what node 4 did (`match`);
- cycles.csv: each reboot: when node 7 went off and on, its new bat0, its first neighbour, the first number heard (and
  how long after the new bat0) and the first accepted, node 4's last number of the old instance (`l_old`), the first new one heard (`s1`), how many new
  numbers node 4 dropped, the probes handed up, node 7's bat0 tx_dropped, and the case the window predicts against the
  one observed;
- summary.txt: each run's cycles, node 7's numbers by what they carried, and the EUD's datagrams across the reboot.
Nothing is asserted but that each run ends: a record for #421 (S3.06b), #164, #73 and S2.14's node-churn.

params: runs (name, bla, reboots, phases (kind, start, count, interval), eud, duration, scenario); guest_files
(guest_files.py, which reads a file or a long output whole).
"""

import csv
import io
import math
import runpy
import shlex
import struct
import tempfile
import time
from collections import Counter
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

OUT = "/tmp/sim-bcast-restart"
# Commands of the units systemd-run starts, whose PATH lacks the system's (as sim-multicast).
BIN = "/run/current-system/sw/bin"
# batman-adv 2026.4 (net/batman-adv/main.h): the broadcast window's size (BATADV_TQ_LOCAL_WINDOW_SIZE), how far back a
# number counts as old (BATADV_BCAST_MAX_AGE), the range a newer number may jump (BATADV_EXPECTED_SEQNO_RANGE), and the
# protection after a reset (BATADV_RESET_PROTECTION_MS), in s.
WINDOW = 64
MAX_AGE = 64
SEQNO_RANGE = 65536
PROTECTION = 30.0
# BATADV_BCAST (packet.h) and batman-adv's ethertype (ETH_P_BATMAN, 0x4305).
BATADV_BCAST = 1
ETH_P_BATMAN = b"\x43\x05"
# What a capture keeps of each frame: a batman broadcast's headers and the inner frame's.
SNAPLEN = 200
# The mesh subnet's broadcast address (04 §9) and all hosts (224.0.0.1), the probes' destinations.
BROADCAST = bytes([10, 73, 255, 255])
ALL_HOSTS = bytes([224, 0, 0, 1])


def mesh24(node: int) -> bytes:
    """A node's mesh24 MAC, its originator address (04 §9)."""
    return bytes.fromhex(f"027300{node:02x}0024")


# Notes when node 7's new bat0 appears, turns BLA off on it if $1 is `off`, and notes when node 7 first has node 4 as
# its batman neighbour. An index that changed is a new bat0: an interface's index is never given again in a namespace.
WATCH = r"""
PATH=/run/current-system/sw/bin:$PATH
old=$(cat /sys/class/net/bat0/ifindex 2>/dev/null || echo none)
until new=$(cat /sys/class/net/bat0/ifindex 2>/dev/null) && [ -n "$new" ] && [ "$new" != "$old" ]; do sleep 0.05; done
echo "bat0 $(date +%s.%N)"
if [ "$1" = off ]; then batctl meshif bat0 bl 0 && echo "bla-off $(date +%s.%N)"; fi
until batctl meshif bat0 neighbors 2>/dev/null | grep -q 02:73:00:04:00:24; do sleep 0.2; done
echo "neighbour $(date +%s.%N)"
"""


def wall_clock() -> float:
    return float(machine.succeed("date +%s.%N"))


def sleep_until(start: float, at: float) -> None:
    """Sleeps until `at` seconds of the run that started at `start` (the VM's Unix time)."""
    wait = start + at - wall_clock()
    if wait > 0:
        time.sleep(wait)


def save(text: str, path: str) -> None:
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as file:
        file.write(text)
        file.flush()
        machine.copy_from_host(file.name, path)


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def pcap(path: str) -> list[tuple[float, bytes]]:
    """A capture's frames with their times (a pcap of Ethernet frames, read whole)."""
    data = guest_files["file"](machine, path)
    magic, _, _, _, _, _, link = struct.unpack("<IHHiIII", data[:24])
    assert magic == 0xA1B2C3D4 and link == 1, (path, hex(magic), link)
    frames, at = [], 24
    while at + 16 <= len(data):
        seconds, micros, length, _ = struct.unpack("<IIII", data[at : at + 16])
        frames.append((seconds + micros / 1e6, data[at + 16 : at + 16 + length]))
        at += 16 + length
    return frames


def kind_of(frame: bytes) -> str:
    """What an Ethernet frame carries, as far as the experiment tells them apart."""
    if len(frame) < 14:
        return "short"
    ethertype = frame[12:14]
    if ethertype == b"\x08\x06":
        return "arp"
    if ethertype == b"\x08\x00" and len(frame) >= 34:
        header = (frame[14] & 0x0F) * 4
        protocol, destination = frame[23], frame[30:34]
        if protocol == 1 and len(frame) > 14 + header and frame[14 + header] == 8:
            return {BROADCAST: "probe", ALL_HOSTS: "mcast-probe"}.get(destination, "icmp")
        if protocol == 2:
            return "igmp"
        if protocol == 17:
            return "udp-broadcast" if destination == BROADCAST else "udp"
        return "ipv4"
    if ethertype == b"\x86\xdd" and len(frame) >= 55:
        following, at = frame[20], 54
        # MLD reports carry a hop-by-hop header (the router alert) before the ICMPv6 message.
        if following == 0 and len(frame) >= at + 2:
            following, at = frame[at], at + (frame[at + 1] + 1) * 8
        if following == 58 and len(frame) > at:
            icmp = frame[at]
            return {143: "mld", 131: "mld", 132: "mld", 133: "rs", 134: "ra", 135: "ns", 136: "na"}.get(icmp, "icmpv6")
        return "ipv6"
    return "other"


def key_of(frame: bytes) -> tuple | None:
    """A probe's or an EUD datagram's identity, the same on mesh24 (inner frame) and on bat0: its IPv4 source and
    identification, and the ICMP identifier and sequence or the UDP source port."""
    kind = kind_of(frame)
    if kind not in ("probe", "mcast-probe", "udp-broadcast"):
        return None
    header = (frame[14] & 0x0F) * 4
    payload = frame[14 + header : 14 + header + 8]
    return (frame[26:30], frame[18:20], payload[4:8] if kind != "udp-broadcast" else payload[0:2])


def signed(value: int) -> int:
    """A difference of two 32-bit numbers as batman's s32."""
    value &= 0xFFFFFFFF
    return value - (1 << 32) if value >= 1 << 31 else value


class Window:
    """batman-adv 2026.4's broadcast window of one originator, as batadv_recv_bcast_packet (routing.c),
    batadv_test_bit (bitarray.h), batadv_window_protected (routing.c) and batadv_bit_get_packet (bitarray.c) keep it.
    A fresh originator entry: last number 0, no bit set, the protection expired (originator.c)."""

    def __init__(self) -> None:
        self.last = 0
        # The numbers taken, as their distance back from `last` (bit 0 is `last`).
        self.bits: set[int] = set()
        self.reset = -math.inf

    def protected(self, at: float) -> bool:
        return at - self.reset < PROTECTION

    def take(self, at: float, seqno: int) -> str:
        """What the window does with a number heard at `at`: `duplicate` and `protected` are dropped; `accepted`
        (within the window or just ahead of it), `jump` (far ahead) and `reset` (far behind, the protection over) are
        taken."""
        back = signed(self.last - seqno)
        if 0 <= back < WINDOW and back in self.bits:
            return "duplicate"
        diff = signed(seqno - self.last)
        restart = diff <= -MAX_AGE or diff >= SEQNO_RANGE
        if restart:
            if self.protected(at):
                return "protected"
            self.reset = at
        if -WINDOW < diff <= 0:
            self.bits.add(-diff)
            return "accepted"
        if 0 < diff < WINDOW:
            self.bits = {bit + diff for bit in self.bits if bit + diff < WINDOW} | {0}
            self.last = seqno
            return "accepted"
        self.bits = {0}
        self.last = seqno
        return "reset" if restart else "jump"


def watched(path: str, start: float) -> dict[str, float]:
    """A watcher's notes, in seconds of the run."""
    notes = {}
    for line in guest_files["text"](machine, path).splitlines():
        label, unix = line.split()
        notes[label] = float(unix) - start
    return notes


def analyse(run: dict, out: str, start: float) -> tuple[list[dict], list[dict], list[str]]:
    """The run's numbers, its cycles and its summary lines, from its captures, events and watchers."""
    name = run["name"]
    reboots = [r for r in rows(f"{out}/run/events.csv") if r["kind"] == "reboot" and r["node"] == "7"]
    offs = [float(r["off_s"]) for r in reboots]
    ons = [float(r["on_s"]) for r in reboots]

    def instance(at: float) -> int:
        return sum(1 for off in offs if off <= at)

    heard: dict[tuple[int, int], tuple[float, bytes]] = {}
    reflooded: set[tuple[int, int]] = set()
    for unix, frame in pcap(f"{out}/mesh24-4.pcap"):
        if len(frame) < 28 or frame[12:14] != ETH_P_BATMAN or frame[14] != BATADV_BCAST:
            continue
        transmitter, seqno, orig, inner = frame[6:12], int.from_bytes(frame[18:22], "big"), frame[22:28], frame[28:]
        if orig != mesh24(7):
            continue
        at = unix - start
        number = (instance(at), seqno)
        if transmitter == mesh24(7) and number not in heard:
            heard[number] = (at, inner)
        elif transmitter == mesh24(4):
            reflooded.add(number)
    handed_up = {
        node: {k for _, frame in pcap(f"{out}/bat0-{node}.pcap") if (k := key_of(frame)) is not None} for node in (4, 1)
    }

    window = Window()
    seqnos, states = [], {}
    for number, (at, inner) in sorted(heard.items(), key=lambda item: item[1][0]):
        part, seqno = number
        if part not in states:
            states[part] = (window.last, window.protected(at))
        outcome = window.take(at, seqno)
        key = key_of(inner)
        taken = outcome in ("accepted", "jump", "reset")
        seqnos.append(
            {
                "run": name,
                "instance": part,
                "seqno": seqno,
                "t_s": f"{at:.3f}",
                "kind": kind_of(inner),
                "reflooded": int(number in reflooded),
                "handed_up_4": "" if key is None else int(key in handed_up[4]),
                "handed_up_1": "" if key is None else int(key in handed_up[1]),
                "window": outcome,
                "match": int(taken == (number in reflooded)),
            }
        )

    cycles = []
    for i, (off, on) in enumerate(zip(offs, ons, strict=True)):
        part = i + 1
        notes = watched(f"{out}/watch-{i}.txt", start)
        new = [s for s in seqnos if s["instance"] == part]
        first = new[0] if new else None
        accepted = next((s for s in new if s["reflooded"]), None)
        dropped = [s for s in new if not s["reflooded"]]
        l_old, protected = states.get(part, (window.last, False))
        s1 = first["seqno"] if first else None
        if s1 is None:
            predicted = "none heard"
        elif 0 <= l_old - s1 < WINDOW:
            predicted = "A"
        elif signed(s1 - l_old) <= -MAX_AGE:
            predicted = "B" if protected else "reset"
        else:
            predicted = "ahead"
        if not dropped:
            observed = "no drop"
        elif all(s["window"] == "duplicate" for s in dropped):
            observed = "A"
        elif all(s["window"] == "protected" for s in dropped):
            observed = "B"
        else:
            observed = "mixed: " + ",".join(sorted({s["window"] for s in dropped}))
        probes = [s for s in new if s["handed_up_4"] != ""]
        tx = {}
        for label in ("before", "after"):
            status, value = machine.execute(f"cat {out}/tx-dropped-{i}-{label}.txt")
            tx[label] = value.strip() if status == 0 else ""
        cycles.append(
            {
                "run": name,
                "cycle": i,
                "bla": run["bla"],
                "off_s": f"{off:.3f}",
                "on_s": f"{on:.3f}",
                "bat0_s": f"{notes['bat0']:.3f}" if "bat0" in notes else "",
                "bla_off_s": f"{notes['bla-off']:.3f}" if "bla-off" in notes else "",
                "neighbour_s": f"{notes['neighbour']:.3f}" if "neighbour" in notes else "",
                "first_heard_s": first["t_s"] if first else "",
                # With BLA as the node sets it, how long its hold kept node 7's broadcasts in.
                "heard_after_bat0_s": f"{float(first['t_s']) - notes['bat0']:.3f}" if first and "bat0" in notes else "",
                "first_accepted_s": accepted["t_s"] if accepted else "",
                "first_accepted_seqno": accepted["seqno"] if accepted else "",
                "l_old": l_old,
                "s1": "" if s1 is None else s1,
                "heard": len(new),
                "dropped": len(dropped),
                "probes_heard": len(probes),
                "probes_handed_up_4": sum(int(s["handed_up_4"]) for s in probes),
                "probes_handed_up_1": sum(int(s["handed_up_1"]) for s in probes),
                "tx_dropped_before": tx["before"],
                "tx_dropped_after": tx["after"],
                "predicted": predicted,
                "observed": observed,
                "match": int(all(s["match"] for s in new)),
            }
        )

    lines = [f"run {name} (bla {run['bla']}; reboots at {run['reboots']} s)"]
    for c in cycles:
        lines.append(
            f"  cycle {c['cycle']}: off {c['off_s']}, on {c['on_s']}, bat0 {c['bat0_s']}, neighbour {c['neighbour_s']},"
            f" first heard {c['first_heard_s']} ({c['heard_after_bat0_s']} s after bat0), first accepted {c['first_accepted_s']} (#{c['first_accepted_seqno']});"
            f" l_old {c['l_old']}, s1 {c['s1']}; {c['dropped']} of {c['heard']} dropped; probes handed up"
            f" {c['probes_handed_up_4']} and {c['probes_handed_up_1']} of {c['probes_heard']} at nodes 4 and 1;"
            f" tx_dropped {c['tx_dropped_before']} -> {c['tx_dropped_after']}; predicted {c['predicted']},"
            f" observed {c['observed']}, window replay matches: {bool(c['match'])}"
        )
    for part in sorted({s["instance"] for s in seqnos}):
        kinds = Counter(s["kind"] for s in seqnos if s["instance"] == part)
        lines.append(f"  instance {part}: numbers heard by kind {dict(sorted(kinds.items()))}")
    mismatched = [s for s in seqnos if not s["match"]]
    lines.append(f"  numbers whose replay is not what node 4 did: {len(mismatched)}")
    lines.extend(f"    {s}" for s in mismatched[:20])
    if run["eud"]:
        lines += eud_summary(f"{out}/run/flows/bcast-quiet.csv", ons)
    return seqnos, cycles, lines


def eud_summary(path: str, ons: list[float]) -> list[str]:
    """Node 7's EUD's datagrams before and after its node's reboot, and which reached node 1's EUD."""
    table = rows(path)
    sent = {r["seq"]: float(r["t_s"]) for r in table if r["event"] == "sent"}
    received = {r["seq"]: float(r["t_s"]) for r in table if r["event"] == "received"}
    on = ons[0] if ons else math.inf
    lines = []
    for label, keep in (("before the reboot", lambda t: t < on), ("from on_s", lambda t: t >= on)):
        part = sorted((t, seq) for seq, t in sent.items() if keep(t))
        missed = [round(t, 1) for t, seq in part if seq not in received]
        first = next((round(t, 1) for t, seq in part if seq in received), None)
        lines.append(
            f"  EUD 7's broadcasts {label}: {len(part)} sent, {len(part) - len(missed)} reached EUD 1; missed those sent"
            f" at {missed}; the first that reached it sent at {first}"
        )
    return lines


def table(records: list[dict]) -> str:
    text = io.StringIO()
    if records:
        writer = csv.DictWriter(text, fieldnames=list(records[0]))
        writer.writeheader()
        writer.writerows(records)
    return text.getvalue()


machine.wait_for_unit("multi-user.target")
machine.succeed(f"mkdir -p {OUT} && cat > /tmp/watch.sh <<'EOF'\n{WATCH}EOF")
all_seqnos, all_cycles, summary = [], [], []

for run in params["runs"]:
    name, bla = run["name"], run["bla"]
    out = f"{OUT}/{name}"
    unit = f"sim-bcast-restart-{name}"
    with subtest(f"run {name}: node 7 reboots at {run['reboots']} s, BLA {bla}"):
        machine.succeed(f"mkdir -p {out}")
        machine.succeed(f"systemd-run --unit={unit} skein-sim run {run['scenario']} --out {out}/run")
        machine.wait_until_succeeds(f"grep -q '^start = ' {out}/run/run.toml", timeout=timedelta(seconds=240))
        (line,) = [line for line in machine.succeed(f"cat {out}/run/run.toml").splitlines() if line.startswith("start")]
        start_utc = line.split('"')[1]
        start = float(machine.succeed(f"date -d {shlex.quote(start_utc)} +%s.%N"))
        captures = {
            "mesh24-4": ("skein-4", "mesh24", "ether proto 0x4305 and ether[14] = 1"),
            "bat0-4": ("skein-4", "bat0", "ether multicast"),
            "bat0-1": ("skein-1", "bat0", "ether multicast"),
        }
        for capture, (namespace, interface, expression) in captures.items():
            machine.wait_until_succeeds(f"ip -n {namespace} link show {interface}", timeout=timedelta(seconds=60))
            machine.succeed(
                f"systemd-run --unit=capture-{name}-{capture} {BIN}/ip netns exec {namespace} {BIN}/tcpdump -i {interface} -n -U"
                f" -s {SNAPLEN} -w {out}/{capture}.pcap {shlex.quote(expression)}"
            )
            machine.wait_until_succeeds(f"test -e {out}/{capture}.pcap", timeout=timedelta(seconds=30))
        if bla == "off":
            for node in (1, 4, 7):
                machine.succeed(f"ip netns exec skein-{node} batctl meshif bat0 bl 0")
        # The run's steps in time order: each phase's probes, each reboot's watcher (from 3 s before it), and node 7's
        # bat0 tx_dropped 1 s before each reboot and 50 s after it.
        steps = []
        for k, phase in enumerate(run["phases"]):
            if phase["kind"] == "bcast":
                ping = f"{BIN}/ping -b -n -q -i {phase['interval']} -c {phase['count']} 10.73.255.255"
            else:
                ping = f"{BIN}/ping -n -q -I br0 -i {phase['interval']} -c {phase['count']} 224.0.0.1"
            # Once node 7's br0 has its address (04 §9): a phase just after a reboot starts while node 7 boots, and ping
            # gives up at once without a source address.
            wait = f"until {BIN}/ip -4 -o addr show dev br0 2>/dev/null | {BIN}/grep -q 'inet 10.73.7.1/'; do sleep 0.1; done"
            probe = shlex.quote(f"{wait}; exec {ping}")
            steps.append(
                (
                    float(phase["start"]),
                    f"systemd-run --collect --unit=probe-{name}-{k} {BIN}/ip netns exec skein-7 {BIN}/sh -c {probe}",
                )
            )
        for i, at in enumerate(run["reboots"]):
            watch = (
                f"systemd-run --collect --unit=watch-{name}-{i} --property=StandardOutput=file:{out}/watch-{i}.txt"
                f" {BIN}/ip netns exec skein-7 {BIN}/sh /tmp/watch.sh {bla}"
            )
            steps.append((float(at) - 3, watch))
            tx = "ip netns exec skein-7 cat /sys/class/net/bat0/statistics/tx_dropped"
            steps.append((float(at) - 1, f"{tx} > {out}/tx-dropped-{i}-before.txt || true"))
            if at + 50 < run["duration"] - 2:
                steps.append((float(at) + 50, f"{tx} > {out}/tx-dropped-{i}-after.txt || true"))
        for at, command in sorted(steps):
            sleep_until(start, at)
            machine.succeed(command)
        machine.wait_until_succeeds(
            f"journalctl -u {unit} -o cat | grep -q 'testbed removed'", timeout=timedelta(seconds=run["duration"] + 120)
        )
        machine.succeed(f"systemctl stop {' '.join(f'capture-{name}-{c}' for c in captures)}")
        machine.succeed(f"journalctl -u {unit} -o short-unix --no-pager > {out}/skein-sim.log")
        seqnos, cycles, lines = analyse(run, out, start)
        all_seqnos += seqnos
        all_cycles += cycles
        summary += lines
        machine.log("\n".join(lines))

with subtest("the record"):
    save(table(all_seqnos), f"{OUT}/seqnos.csv")
    save(table(all_cycles), f"{OUT}/cycles.csv")
    save("\n".join(summary) + "\n", f"{OUT}/summary.txt")
    # copy_from_machine copies through the driver's shared directory (/tmp/shared in the VM), which outlives a run of
    # the driver: a copy left there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")
