# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-tls (S2.10c; 08 §2.4, §4, T25, ADR-126): skein-sim runs TLS sessions between the EUDs of nodes 1
and 7, which are no peers, across node 4, both ways, and writes a row per session into the run's directory:
- tcp-tls-1 from EUD 1 to EUD 7 and tcp-tls-2 back, a session every 5 s from 45 s to 85 s, each answered with
  64 KiB: every session completes in its period, at a segment size of 1448 B (an MTU of 1500 with TCP timestamps);
- on the air at node 4, which forwards them (captured on its mesh24 and mesh5, inside batman-adv's unicast packets,
  as segmented: an EUD's own interface merges what it receives, GRO): every server's handshake flight and its
  response cross in full-size 1500-B packets, and each ClientHello, with its X25519MLKEM768 share, in one of over
  1400 B; no packet is larger, none is a batman-adv fragment, and no ICMP says one needed fragmenting;
- batman-adv fragments nothing on any node, and node 4 forwards the sessions.

params: scenario (the run, held until the test stops it).
"""

import base64
import csv
import re
import shlex
import struct
from collections import defaultdict
from datetime import timedelta
from typing import NamedTuple

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-tls"
IP = "/run/current-system/sw/bin/ip"
TCPDUMP = "/run/current-system/sw/bin/tcpdump"
# The flows' windows, period and size (sim-tls.nix), and what each flow's ends are.
START, END, EVERY, SIZE = 45.0, 85.0, 5.0, 65536
FLOWS = {"tcp-tls-1": (1, 7), "tcp-tls-2": (7, 1)}
# An MTU of 1500 less 20 B of IPv4 and 32 B of TCP with timestamps.
SEGMENT = 1448
MTU = 1500
# An IPv4 header without options, as the EUDs send; IPv4's protocol numbers of ICMP and TCP; ICMP's "fragmentation
# needed" (RFC 792).
IPV4_HEADER = 20
ICMP, TCP = 1, 6
UNREACHABLE, FRAGMENTATION_NEEDED = 3, 4
# batman-adv's EtherType, and its unicast packet types and header (batadv_packet.h): data in a unicast packet's
# 10 bytes, then the EUD's Ethernet frame.
BATMAN = b"\x43\x05"
UNICAST, UNICAST_FRAG = 0x40, 0x41
UNICAST_HEADER = 10


def logged(pattern: str) -> None:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=180)
    )


def rows(path: str) -> list[dict[str, str]]:
    return list(csv.DictReader(machine.succeed(f"cat {path}").splitlines()))


def capture(name: str, netns: str, interface: str, expression: str) -> str:
    """Starts capturing the headers of what matches `expression` on a namespace's interface; the file it writes."""
    pcap = f"/tmp/{name}.pcap"
    machine.succeed(
        f"systemd-run --unit=capture-{name} {IP} netns exec {netns} {TCPDUMP} -i {interface} -n -U -s 160 "
        f"-w {pcap} " + shlex.quote(expression)
    )
    machine.wait_until_succeeds(f"test -e {pcap}", timeout=timedelta(seconds=30))
    return pcap


class Packet(NamedTuple):
    """An IPv4 packet as captured: its total length, protocol, source, destination, what follows its header as far
    as it was captured, and when."""

    length: int
    protocol: int
    source: str
    destination: str
    payload: bytes
    at: float


def dotted(address: bytes) -> str:
    return ".".join(map(str, address))


def batman_frames(pcap: str) -> tuple[list[Packet], int]:
    """The IPv4 packets inside the batman-adv unicast packets of a mesh interface's pcap file on the machine, and
    how many batman-adv fragments it held."""
    data = base64.b64decode(machine.succeed(f"base64 -w0 {pcap}"))
    magic, *_, link = struct.unpack("<IHHiIII", data[:24])
    assert magic == 0xA1B2C3D4 and link == 1, (hex(magic), link)
    found, fragments, at = [], 0, 24
    while at + 16 <= len(data):
        seconds, micros, captured, _ = struct.unpack("<IIII", data[at : at + 16])
        frame = data[at + 16 : at + 16 + captured]
        at += 16 + captured
        if frame[12:14] != BATMAN:
            continue
        fragments += frame[14] == UNICAST_FRAG
        inner = frame[14 + UNICAST_HEADER :]
        if frame[14] != UNICAST or inner[12:14] != b"\x08\x00":
            continue
        ip = inner[14:]
        (length,) = struct.unpack(">H", ip[2:4])
        header = (ip[0] & 0x0F) * 4
        found.append(Packet(length, ip[9], dotted(ip[12:16]), dotted(ip[16:20]), ip[header:], seconds + micros / 1e6))
    return found, fragments


# A TCP segment's flags SYN and ACK (RFC 9293).
SYN, ACK = 0x02, 0x10

Direction = tuple[str, int, str, int]


def segments(packets: list[Packet]) -> tuple[set[Direction], dict[Direction, list[tuple[int, int]]]]:
    """The TCP connections, each as its SYN gives it: client, port, server, port; and each direction's segments with
    data, in order: the packet's total length and the data's."""
    opened, found = set(), defaultdict(list)
    for packet in packets:
        if packet.protocol != TCP:
            continue
        source_port, destination_port = struct.unpack(">HH", packet.payload[:4])
        direction = (packet.source, source_port, packet.destination, destination_port)
        if packet.payload[13] & (SYN | ACK) == SYN:
            opened.add(direction)
        header = (packet.payload[12] >> 4) * 4
        data = packet.length - IPV4_HEADER - header
        if data > 0:
            found[direction].append((packet.length, data))
    return opened, found


machine.wait_for_unit("multi-user.target")

with subtest("a run with TLS sessions starts, and each flow has a file"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"
    flows = sorted(machine.succeed(f"ls {run}/flows").split())
    assert flows == [f"{name}.csv" for name in sorted(FLOWS)], flows

with subtest("captures start on node 4's radios before the sessions"):
    pcaps = [capture(f"node-4-{band}", "skein-4", band, "ether proto 0x4305") for band in ("mesh24", "mesh5")]

with subtest("the sessions' windows close, and their last rows are written out"):
    for name in FLOWS:
        logged(rf"window closed flow={name} ")
    machine.sleep(2)
    for band in ("mesh24", "mesh5"):
        machine.succeed(f"systemctl stop capture-node-4-{band}")

with subtest("every session completes in its period, at a segment size of 1448 B"):
    for name, (client, server) in FLOWS.items():
        table = rows(f"{run}/flows/{name}.csv")
        assert len(table) == (END - START) / EVERY, (name, len(table))
        for k, row in enumerate(table):
            assert (row["sender"], row["receiver"], row["session"]) == (str(client), str(server), str(k)), row
            assert (row["outcome"], row["bytes"], row["mss"]) == ("completed", str(SIZE), str(SEGMENT)), row
            started = float(row["started_s"])
            assert abs(started - (START + k * EVERY)) < 0.05, row
            times = [float(row[key]) for key in ("connect_s", "handshake_s", "ttfb_s", "ttlb_s")]
            assert times == sorted(times) and 0 < times[-1] < EVERY, row
            assert float(row["t_s"]) >= started + times[-1], row
        ttlbs = sorted(float(row["ttlb_s"]) for row in table)
        machine.log(f"{name}: TTLB from {ttlbs[0]:.3f} s to {ttlbs[-1]:.3f} s")

with subtest("on the air at node 4, full-size packets cross both ways, unfragmented"):
    packets, fragments = [], 0
    for pcap in pcaps:
        found, fragmented = batman_frames(pcap)
        packets += found
        fragments += fragmented
    packets.sort(key=lambda packet: packet.at)
    assert fragments == 0, fragments
    assert max(packet.length for packet in packets) == MTU, max(packet.length for packet in packets)
    too_big = [
        p
        for p in packets
        if p.protocol == ICMP and p.payload[0] == UNREACHABLE and p.payload[1] == FRAGMENTATION_NEEDED
    ]
    assert too_big == [], too_big
    opened, data_of = segments(packets)
    for name, (client, server) in FLOWS.items():
        client_address, server_address = f"10.73.{client}.100", f"10.73.{server}.100"
        connections = {c for c in opened if c[0] == client_address and c[2] == server_address}
        assert len(connections) == (END - START) / EVERY, (name, sorted(connections))
        hellos = {c: data_of[c] for c in connections}
        answers = {c: data_of[(c[2], c[3], c[0], c[1])] for c in connections}
        for key, data in answers.items():
            # The server's first flight, with its reply to the hybrid key share and its certificate, fills a
            # segment; so does its response, in each of its two hops' frames.
            assert data[0] == (MTU, SEGMENT), (key, data[:3])
            full = sum(1 for length, _ in data if length == MTU)
            assert full >= SIZE // SEGMENT, (key, full)
        for key, data in hellos.items():
            assert data[0][0] > 1400, (key, data[0])
        machine.log(f"{name}: {len(answers)} connections across node 4, each answered in 1500-B packets")

with subtest("batman-adv fragments nothing, and node 4 forwards the sessions"):
    for node in (1, 4, 7):
        stats = machine.succeed(f"{IP} netns exec skein-{node} ethtool -S bat0")
        counters = {key: int(value) for key, value in re.findall(r"^\s*(\w+): (\d+)$", stats, re.MULTILINE)}
        fragments = {key: counters[key] for key in ("frag_tx", "frag_rx", "frag_fwd")}
        assert fragments == {"frag_tx": 0, "frag_rx": 0, "frag_fwd": 0}, (node, fragments)
        if node == 4:
            assert counters["forward"] > 2 * (END - START) / EVERY * SIZE // MTU, counters["forward"]
            machine.log(f"node 4 forwarded {counters['forward']} packets, {counters['forward_bytes']} B")

with subtest("stopping the run removes the testbed, and its asserts hold: sessions complete, no fragment on the air"):
    machine.succeed(f"systemctl stop {UNIT}")
    record = machine.succeed(f"cat {run}/run.toml")
    assert 'ending = "stopped"' in record, record
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "3 of 3 asserts held" in journal, journal
    report = {(r["assert"], r["threshold"]): r for r in rows(f"{run}/report/asserts.csv")}
    assert {key: r["verdict"] for key, r in report.items()} == {
        ("sessions-there", "rate == 1"): "pass",
        ("sessions-there", "count == 8"): "pass",
        ("sessions-back", "rate == 1"): "pass",
        ("sessions-back", "count == 8"): "pass",
        ("unfragmented", "max == 0"): "pass",
    }, report
    # Every band's second until the stop, as channel.csv has them, and no fragment in airtime.csv.
    (stopped,) = re.findall(r"^stopped_s = ([\d.]+)$", record, re.MULTILINE)
    seconds = [r for r in rows(f"{run}/metrics/channel.csv") if float(r["t_s"]) < float(stopped)]
    fragments = [r for r in rows(f"{run}/metrics/airtime.csv") if r["category"] == "fragment"]
    assert report[("unfragmented", "max == 0")]["samples"] == str(len(seconds)) and not fragments, (report, fragments)
