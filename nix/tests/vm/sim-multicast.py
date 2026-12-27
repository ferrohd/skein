# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-multicast (S2.10b, S2.27; 08 §2.4, ADR-121, ADR-140): skein-sim runs a scenario's multicast and
broadcast flows between nodes 1, 4 and 7 in a line, where 1 and 7 are no peers, and writes what each measured into the
run's directory:
- cot-1, SA from EUDs 1 and 7 every 2 s from 40 s to 80 s, each at a phase of its own: every other EUD gets nearly
  all, EUD 4 joining ATAK's SA group, EUD 7 without, as it never sends IGMP; the sent rows name no receiver;
- geochat-2, chat from EUD 4 every 5 s: EUDs 1 and 7 get nearly all;
- ptt-3, talkers 1 and 7 taking turns on talkgroup 1, a 2-s burst every 5 s from their nodes: every node gets nearly
  all frames but its own;
- broadcast-4, a 64-B datagram from EUDs 1, 4 and 7 to 10.73.255.255 each second from 70 s to 85 s: each reaches
  every other EUD exactly once, EUDs 1 and 7 across node 4, whatever their IGMP; on the air each is a flood, 3 frames
  on each band from its sender, as many from node 4 for 1's and 7's, and 3 on one band from the end node that 1's or
  7's reaches through node 4; its `delivered` assert holds when the test stops the run;
- on the wire, at node 4: PTT's RTP and RTCP from the talkers' management addresses to 239.73.16.1:40002 and 40003,
  marked CS6; RTP version 2 and payload type 111, one SSRC per talker, sequence numbers and 48-kHz timestamps that
  advance together, the marker only on a talkspurt's first packet; RTCP sender reports and source descriptions naming
  the talker with that SSRC;
- EUD 4 sends IGMP for the SA and chat groups; EUD 7 sends none.

params: scenario (the run, held until the test stops it), guest_files (guest_files.py, which reads a file or a long
output whole).
"""

import itertools
import math
import runpy
import shlex
import statistics
import struct
from collections import Counter, defaultdict
from datetime import timedelta
from typing import NamedTuple

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-multicast"
IP = "/run/current-system/sw/bin/ip"
TCPDUMP = "/run/current-system/sw/bin/tcpdump"
# The flows' windows and periods (sim-multicast.nix).
START, END = 40.0, 80.0
COT_EVERY, CHAT_EVERY, TURN_EVERY, BURST = 2.0, 5.0, 5.0, 2.0
TALKERS = (1, 7)
BCAST_START, BCAST_END, BCAST_EVERY, BCAST_SIZE = 70.0, 85.0, 1.0, 64
BANDS = ("mesh24", "mesh5")
# batman-adv's neighbours on each band (sim-multicast.nix): 1 and 7 hear only node 4.
LINKS = {
    (node, neighbour, band) for node, neighbour in (("1", "4"), ("4", "1"), ("4", "7"), ("7", "4")) for band in BANDS
}
# A batman-adv broadcast's sends on a wireless interface: BATADV_NUM_BCASTS_WIRELESS (batman-adv 2026.4, main.h:87-88).
FLOOD_SENDS = 3
# A flooded datagram's frame less its UDP payload, as the static mesh sends it (skein-static-mesh's render.rs: CCMP,
# no mesh forwarding, so no address extension): the QoS data header 26, mesh control 6, LLC/SNAP 8, CCMP header 8
# and MIC 8; batman-adv's broadcast header 14; the EUD's Ethernet header 14, IPv4 20 and UDP 8.
FLOOD_OVERHEAD = 26 + 6 + 8 + 8 + 8 + 14 + 14 + 20 + 8
# The multicast rate, 24 Mb/s (04 §4.1): 96 data bits an OFDM symbol (Table 17-4).
MULTICAST_BITS_PER_SYMBOL = 96
# Talkgroup 1's RTP and RTCP (04 §9).
TALKGROUP = "239.73.16.1"
RTP_PORT, RTCP_PORT = 40002, 40003
# CS6 in the TOS byte (07 §7.1), and the IPv4 protocol numbers of IGMP and UDP.
CS6_TOS = 0xC0
IGMP, UDP = 2, 17
# A delivered share below this fails: the links are clean, and the share is near 1.
NEARLY_ALL = 0.9


def logged(pattern: str) -> None:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=180)
    )


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def capture(name: str, netns: str, interface: str, expression: str) -> str:
    """Starts capturing what matches `expression` on an interface of a namespace; the file it writes."""
    pcap = f"/tmp/{name}.pcap"
    machine.succeed(
        f"systemd-run --unit=capture-{name} {IP} netns exec {netns} {TCPDUMP} -i {interface} -n -U -w {pcap} "
        + shlex.quote(expression)
    )
    machine.wait_until_succeeds(f"test -e {pcap}", timeout=timedelta(seconds=30))
    return pcap


class Packet(NamedTuple):
    """An IPv4 packet as captured: its TOS byte, protocol, source and destination, what follows its header, and
    when it was captured, in seconds."""

    tos: int
    protocol: int
    source: str
    destination: str
    payload: bytes
    at: float


def ipv4_packets(pcap: str) -> list[Packet]:
    """The IPv4 packets of an Ethernet pcap file on the machine."""
    data = guest_files["file"](machine, pcap)
    magic, *_, link = struct.unpack("<IHHiIII", data[:24])
    assert magic == 0xA1B2C3D4 and link == 1, (hex(magic), link)
    found, at = [], 24
    while at + 16 <= len(data):
        seconds, micros, length, _ = struct.unpack("<IIII", data[at : at + 16])
        frame = data[at + 16 : at + 16 + length]
        at += 16 + length
        if frame[12:14] != b"\x08\x00":
            continue
        ip = frame[14:]
        header = (ip[0] & 0x0F) * 4
        found.append(Packet(ip[1], ip[9], dotted(ip[12:16]), dotted(ip[16:20]), ip[header:], seconds + micros / 1e6))
    return found


def dotted(address: bytes) -> str:
    return ".".join(map(str, address))


def delivered(table: list[dict[str, str]], senders: tuple[int, ...], receivers: tuple[int, ...]) -> dict:
    """Checks a datagram flow's rows: no sent row names a receiver, nothing reaches its own sender, and every other
    receiver gets nearly all of each sender's datagrams, soon. The sent times of each sender."""
    sent = defaultdict(list)
    for row in table:
        if row["event"] == "sent":
            assert row["receiver"] == "" and row["sent_s"] == "", row
            sent[int(row["sender"])].append(float(row["t_s"]))
    assert sorted(sent) == sorted(senders), sorted(sent)
    got = Counter((int(r["sender"]), int(r["receiver"])) for r in table if r["event"] == "received")
    for sender in senders:
        assert (sender, sender) not in got, got
        for receiver in receivers:
            if receiver != sender:
                share = got[(sender, receiver)] / len(sent[sender])
                assert share >= NEARLY_ALL, (sender, receiver, share, got)
    delays = [float(r["t_s"]) - float(r["sent_s"]) for r in table if r["event"] == "received"]
    assert 0 <= statistics.median(delays) < 0.1, statistics.median(delays)
    return sent


def written_by(second: int) -> None:
    """Waits until the run's airtime.csv holds the second `second`, written 2 s after it ends, and so every row of
    the seconds before it."""
    machine.wait_until_succeeds(
        f"awk -F, 'NR > 1 && $1 >= {second}' {run}/metrics/airtime.csv | grep -q .", timeout=timedelta(seconds=300)
    )


def totals(table: list[dict[str, str]]) -> dict[tuple[str, str, str], dict[str, int]]:
    """sim-airtime's: the rows' frames, tries, bytes and airtime per node, band and category."""
    summed: dict[tuple[str, str, str], dict[str, int]] = defaultdict(lambda: defaultdict(int))
    for row in table:
        for column in ("frames", "tries", "bytes", "airtime_us"):
            summed[(row["node"], row["band"], row["category"])][column] += int(row[column])
    return summed


def ofdm_txtime(length: int, bits_per_symbol: int, band: str) -> int:
    """sim-airtime's: TXTIME of an OFDM PPDU of length bytes (17.4.3): 20 us, the 4-us symbols of SERVICE, data and
    tail, and on 2.4 GHz the 6-us signal extension (18.3.2.4)."""
    return 20 + 4 * math.ceil((16 + 8 * length + 6) / bits_per_symbol) + (6 if band == "mesh24" else 0)


def exact_group_airtime(table: list[dict[str, str]], categories: set[str]) -> None:
    """sim-airtime's: each row of a group category whose frames all have one length: its airtime is theirs at
    24 Mb/s, no ACK."""
    for row in table:
        if row["category"] not in categories:
            continue
        frames, length = int(row["frames"]), int(row["bytes"]) // int(row["frames"])
        assert int(row["bytes"]) == frames * length and int(row["tries"]) == frames, row
        each = ofdm_txtime(length + 4, MULTICAST_BITS_PER_SYMBOL, row["band"])
        assert int(row["airtime_us"]) == frames * each, (row, each)


machine.wait_for_unit("multi-user.target")

with subtest("a run with multicast and broadcast flows starts, and every flow has a file"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"
    flows = sorted(machine.succeed(f"ls {run}/flows").split())
    assert flows == ["broadcast-4.csv", "cot-1.csv", "geochat-2.csv", "ptt-3.csv"], flows

with subtest("captures start before the flows: IGMP at EUDs 4 and 7, PTT at node 4"):
    igmp_at = {eud: capture(f"igmp-{eud}", f"skein-{eud}-eud", "eth0", "igmp") for eud in (4, 7)}
    ptt_at_4 = capture("ptt-4", "skein-4", "br0", f"udp and dst host {TALKGROUP}")

with subtest("the flows' windows close, and their last rows are written out"):
    logged(r"window closed flow=ptt-3")
    for sender in (1, 7):
        logged(rf"window closed flow=cot-1 sender={sender}")
    logged(r"window closed flow=geochat-2 sender=4")
    for sender in (1, 4, 7):
        logged(rf"window closed flow=broadcast-4 sender={sender}")
    # Datagrams still in flight, then the rows of each second written out.
    machine.sleep(3)
    for name in ("igmp-4", "igmp-7", "ptt-4"):
        machine.succeed(f"systemctl stop capture-{name}")


with subtest("cot-1: SA from EUDs 1 and 7 every 2 s, each at its phase, to every other EUD"):
    table = rows(f"{run}/flows/cot-1.csv")
    sent = delivered(table, (1, 7), (1, 4, 7))
    for sender, times in sent.items():
        assert len(times) == (END - START) / COT_EVERY, (sender, len(times))
        assert START <= times[0] < START + COT_EVERY and times[-1] < END, (sender, times)
        steps = [b - a for a, b in itertools.pairwise(times)]
        assert all(abs(step - COT_EVERY) < 0.05 for step in steps), (sender, steps)
    assert {r["bytes"] for r in table} == {"578"}
    phases = {sender: times[0] - START for sender, times in sent.items()}
    assert abs(phases[1] - phases[7]) > 0.01, phases
    machine.log(f"cot-1: phases {phases}, {len(table)} rows")

with subtest("geochat-2: chat from EUD 4 every 5 s to EUDs 1 and 7"):
    table = rows(f"{run}/flows/geochat-2.csv")
    sent = delivered(table, (4,), (1, 4, 7))
    assert len(sent[4]) == (END - START) / CHAT_EVERY, sent
    assert {r["bytes"] for r in table} == {"141"}

with subtest("ptt-3: talkers 1 and 7 take turns from their nodes, and every other node gets their frames"):
    table = rows(f"{run}/flows/ptt-3.csv")
    sent = delivered(table, TALKERS, (1, 4, 7))
    turns = int((END - START) / TURN_EVERY)
    for sender, times in sent.items():
        assert len(times) == turns / 2 * BURST * 50, (sender, len(times))
        for t in times:
            turn = int((t - START) / TURN_EVERY)
            assert TALKERS[turn % 2] == sender and t - START - turn * TURN_EVERY < BURST + 0.05, (sender, t)
    assert {r["bytes"] for r in table} == {"72"}

with subtest("broadcast-4: every EUD's broadcasts reach every other EUD exactly once, EUDs 1 and 7 across node 4"):
    table = rows(f"{run}/flows/broadcast-4.csv")
    sent = delivered(table, (1, 4, 7), (1, 4, 7))
    for sender, times in sent.items():
        assert len(times) == (BCAST_END - BCAST_START) / BCAST_EVERY, (sender, len(times))
        # A row has when the datagram went, a little after it was due in the window: sender 1's phase lies within
        # 1 ms of the period's end, and its first and last went 0.6 ms after their seconds (a run of 2026-12-27).
        first, last = BCAST_START + BCAST_EVERY + 0.05, BCAST_END + 0.05
        assert BCAST_START <= times[0] < first and times[-1] < last, (sender, times)
        steps = [b - a for a, b in itertools.pairwise(times)]
        assert all(abs(step - BCAST_EVERY) < 0.05 for step in steps), (sender, steps)
    assert {r["bytes"] for r in table} == {str(BCAST_SIZE)}
    # batman-adv delivers each once, though its sender and node 4 send it 3 times on each band.
    got = Counter((int(r["sender"]), int(r["seq"]), int(r["receiver"])) for r in table if r["event"] == "received")
    assert max(got.values()) == 1, sorted(key for key, n in got.items() if n > 1)
    # The assert's `rate == 1` (ADR-140 item 6), beyond NEARLY_ALL: every other EUD gets every datagram.
    expected = {
        (int(r["sender"]), int(r["seq"]), receiver)
        for r in table
        if r["event"] == "sent"
        for receiver in (1, 4, 7)
        if receiver != int(r["sender"])
    }
    assert set(got) == expected, sorted(expected ^ set(got))
    bcasts = {sender: len(times) for sender, times in sent.items()}
    got_from = Counter((sender, receiver) for sender, _, receiver in got)
    machine.log(f"broadcast-4: {bcasts} sent, {dict(got_from)} received")

with subtest("on the air: each broadcast a flood, relayed by node 4, each node's sends 3 frames on each band"):
    # A datagram sent just before 80 s may be counted in second 80, its floods a little after: second 81 whole.
    written_by(int(BCAST_END) + 2)
    floods = [
        r
        for r in rows(f"{run}/metrics/airtime.csv")
        if r["category"] == "flood" and BCAST_START <= float(r["t_s"]) <= BCAST_END + 1
    ]
    summed = totals(floods)
    frames = {(node, band): summed[(node, band, "flood")]["frames"] for node in ("1", "4", "7") for band in BANDS}
    for (node, band), count in frames.items():
        each = summed[(node, band, "flood")]["bytes"] / count if count else 0
        machine.log(f"broadcast-4's floods from node {node} on {band}: {count} frames, {each:g} B each")
    # An end node's only neighbour on each band is node 4: it sends no relay of 4's own (DUPORIG), and one of each
    # relayed from the far end on the band it did not first take it on, as DUPFWD looks the forwarder up by its
    # address on the outgoing band (batman-adv 2026.4, send.c:853-863, hard-interface.c:444-479). Which band that is
    # depends on which copy of node 4's arrives first (mostly mesh5: 45–54 frames on mesh24 and 81–90 on mesh5 in four
    # runs of 2026-12-27), so the two bands are counted together.
    relays = {}
    for end, far in ((1, 7), (7, 1)):
        total = sum(frames[(str(end), band)] for band in BANDS)
        relays[end] = FLOOD_SENDS * (len(BANDS) * bcasts[end] + got_from[(far, end)])
        machine.log(
            f"node {end}: {total} flood frames on both bands; {FLOOD_SENDS} × "
            f"({len(BANDS)} × {bcasts[end]} own + {got_from[(far, end)]} from {far}) = {relays[end]}"
        )
    # A late mesh5 would show as odd flood counts; the numbers above are logged either way.
    first_seen: dict[tuple[str, str, str], float] = {}
    neighbours = []
    for r in rows(f"{run}/metrics/neighbours.csv"):
        link, t = (r["node"], r["neighbour_node"], r["band"]), float(r["t_s"])
        neighbours.append((t, link))
        first_seen[link] = min(t, first_seen.get(link, t))
    before = {link for t, link in neighbours if BCAST_START - 2 <= t < BCAST_START}
    during = {link for t, link in neighbours if BCAST_START - 2 <= t < BCAST_END}
    assert before == LINKS and during == LINKS, (
        f"not 1–4 and 4–7 on both bands: {sorted(before)} in the 2 s before {BCAST_START} s, "
        f"{sorted(during)} through the broadcasts; each first seen at {first_seen}"
    )
    for row in floods:
        assert int(row["bytes"]) == int(row["frames"]) * (BCAST_SIZE + FLOOD_OVERHEAD), row
    exact_group_airtime(floods, {"flood"})
    # Node 4 has two neighbours on each band: it sends its own and relays each of 1's and 7's it got on each.
    relayed = got_from[(1, 4)] + got_from[(7, 4)]
    for band in BANDS:
        assert frames[("4", band)] == FLOOD_SENDS * (bcasts[4] + relayed), (band, frames, relayed)
        for end in (1, 7):
            assert frames[(str(end), band)] >= FLOOD_SENDS * bcasts[end], (end, band, frames)
    for end, expected_frames in relays.items():
        assert sum(frames[(str(end), band)] for band in BANDS) == expected_frames, (end, frames, relays)

with subtest("on the wire at node 4: PTT's RTP and RTCP from the talkers' nodes, marked CS6"):
    rtp, rtcp = defaultdict(list), defaultdict(list)
    for packet in ipv4_packets(ptt_at_4):
        assert packet.protocol == UDP and packet.tos == CS6_TOS, packet
        (port,) = struct.unpack(">H", packet.payload[2:4])
        (rtp if port == RTP_PORT else rtcp)[packet.source].append((packet.payload[8:], packet.at))
    talkers = sorted(f"10.73.{n}.1" for n in TALKERS)
    assert sorted(rtp) == talkers and sorted(rtcp) == talkers, (sorted(rtp), sorted(rtcp))
    ssrcs = {}
    for source, frames in rtp.items():
        assert all(len(payload) == 72 and payload[12:16] == b"SKT1" for payload, _ in frames), source
        # Version, payload type and marker; sequence number, timestamp, SSRC; and when it was captured.
        headers = [(*struct.unpack(">BBHII", payload[:12]), at) for payload, at in frames]
        assert all(first == 0x80 and second & 0x7F == 111 for first, second, *_ in headers), headers[:3]
        (ssrcs[source],) = {ssrc for *_, ssrc, _ in headers}
        marked_starts, steps = 0, 0
        for previous, (_, second, seq, ts, _, at) in zip([None, *headers], headers):
            marked = bool(second & 0x80)
            # The captures start before the flows: each talker's first packet starts a talkspurt.
            if previous is None or at - previous[5] > BURST / 2:
                marked_starts += marked
                continue
            _, _, previous_seq, previous_ts, _, _ = previous
            gap = (seq - previous_seq) % 2**16
            assert not marked and gap >= 1, (source, seq, at)
            assert (ts - previous_ts) % 2**32 == 960 * gap, (source, seq, previous_ts, ts)
            steps += gap == 1
        # A talkspurt whose first packet was lost starts unmarked.
        assert turns / 2 - 1 <= marked_starts <= turns / 2, (source, marked_starts)
        assert steps >= NEARLY_ALL * len(frames), (source, steps, len(frames))
    assert len(set(ssrcs.values())) == len(TALKERS), ssrcs
    for source, reports in rtcp.items():
        # One report at each talkspurt's start: a burst of 2 s holds no report 5 s on.
        assert turns / 2 - 1 <= len(reports) <= turns / 2, (source, len(reports))
        name = b"skein-" + source.split(".")[2].encode()
        for payload, _ in reports:
            assert payload[:4] == bytes([0x80, 200, 0, 6]) and payload[4:8] == struct.pack(">I", ssrcs[source]), (
                payload.hex()
            )
            sdes = payload[28:]
            assert sdes[:2] == bytes([0x81, 202]) and sdes[4:8] == payload[4:8], payload.hex()
            items = bytes([1, len(name)]) + name + bytes([2, len(name)]) + name
            assert sdes[8:].startswith(items), sdes
    machine.log(f"ptt-3 at node 4: {sum(len(f) for f in rtp.values())} RTP packets, SSRCs {ssrcs}")

with subtest("EUD 4 sends IGMP for the SA and chat groups, EUD 7 none"):
    own = {
        eud: [p for p in ipv4_packets(igmp_at[eud]) if p.protocol == IGMP and p.source == f"10.73.{eud}.100"]
        for eud in (4, 7)
    }
    reports = b"".join(packet.payload for packet in own[4])
    assert bytes([239, 2, 3, 1]) in reports and bytes([224, 10, 10, 1]) in reports, reports.hex()
    assert own[7] == [], own[7]

with subtest("stopping the run removes the testbed, and judges its assert: every broadcast reached every other EUD"):
    machine.succeed(f"systemctl stop {UNIT}")
    assert 'ending = "stopped"' in machine.succeed(f"cat {run}/run.toml")
    journal = guest_files["output"](machine, f"journalctl -u {UNIT} -o cat").decode()
    assert "1 of 1 asserts held" in journal, journal
    report = {(r["assert"], r["threshold"]): r for r in rows(f"{run}/report/asserts.csv")}
    assert {key: r["verdict"] for key, r in report.items()} == {("broadcast-delivered", "rate == 1"): "pass"}, report
    # A sample for each datagram and each other EUD.
    judged = report[("broadcast-delivered", "rate == 1")]
    assert judged["samples"] == str(len(expected)) and float(judged["value"]) == 1, (judged, len(expected))
