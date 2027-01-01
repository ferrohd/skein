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
- EUD 4 sends IGMP for the SA and chat groups; EUD 7 sends none;
- after the flows (S2.25, ADR-171), node 1's datagrams to talkgroup 2, whose destinations are nodes 4 and 7, as both
  want all IPv4 multicast without a querier; as captured on nodes 1's and 4's bands, short ones go in the multicast
  packet type, one frame from node 1 per next hop, the two destinations split between its frames, and one frame on to
  node 7 from node 4; 1212-B ones go in it too and 1213-B ones as unicast copies, 2 from node 1 and 1 on from node 4;
  with node 7's mesh24 at 1279 B, below IPV6_MIN_MTU, node 7 drops the packet type's capability, node 1 sees it, and
  short ones go as copies until mesh24 is back at 1560 B; bat0's mcast_* counters grow with the packet type, and the
  airtime's `multicast` and `multicast-copy` hold at least the frames captured; the bands each relay takes, and the
  probe's from EUD 1 to EUD 7, are logged (#435).

params: scenario (the run, held until the test stops it), guest_files (guest_files.py, which reads a file or a long
output whole), journal (journal.py, skein-sim's journal: a line waited for in the guest, the journal read whole).
"""

import itertools
import json
import math
import re
import runpy
import shlex
import statistics
import struct
import tomllib
from collections import Counter, defaultdict
from collections.abc import Iterator
from datetime import datetime, timedelta
from typing import NamedTuple

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
# skein-sim's journal: each line the script needs waited for in the guest, the journal read whole (#999).
skein_sim = runpy.run_path(params["journal"])["Journal"](machine, UNIT, guest_files["output"])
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
# After the flows (S2.25): node 1's datagrams to talkgroup 2's group and RTP port (04 §9), which nodes 4 and 7 join, and
# the probe from EUD 1 to EUD 7 meanwhile (sim-multicast.nix); the EUDs' addresses.
GROUP, GROUP_PORT = "239.73.16.2", 40004
PROBE_START, PROBE_END = 90.0, 180.0
NODES = (1, 4, 7)
EUDS = {node: f"10.73.{node}.100" for node in NODES}
# batman-adv's ethertype, the packet types node 1's datagrams can go in, and the multicast tracker TVLV
# (include/uapi/linux/batadv_packet.h, 2026.4): BATADV_BCAST, BATADV_MCAST, BATADV_UNICAST, BATADV_TVLV_MCAST_TRACKER.
BATMAN = b"\x43\x05"
BCAST, MCAST, UNICAST = 0x01, 0x05, 0x40
PACKET_TYPES = {BCAST: "BATADV_BCAST", MCAST: "BATADV_MCAST", UNICAST: "BATADV_UNICAST"}
MCAST_TRACKER = 0x07
# The headers before the frame each carries: struct batadv_bcast_packet's 14 B, struct batadv_unicast_packet's 10 B.
BCAST_HEADER, UNICAST_HEADER = 14, 10
# The limit of the multicast packet type (04 §8, ADR-171): the inner Ethernet frame (its header 14, IPv4 20, UDP 8 and
# the payload) and its header within IPV6_MIN_MTU; for nodes 4 and 7, a UDP payload of 1212 B at most.
IPV6_MIN_MTU = 1280
INNER_HEADERS = 14 + 20 + 8
# The datagrams of each window, 0.2 s apart as in sim-airtime: 10 in the first, 5 in each other; a short one's payload.
TREE_COUNT, COUNT = 10, 5
SHORT = 64


def multicast_header(destinations: int) -> int:
    """The multicast packet type's header for this many destinations (04 §8; batman-adv 2026.4,
    batadv_mcast_forw_packet_hdrlen): 12 B, 6 B a destination, 2 B more for an even count."""
    return 12 + 6 * destinations + (2 if destinations % 2 == 0 else 0)


LONGEST = IPV6_MIN_MTU - multicast_header(2) - INNER_HEADERS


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


def ethernet_frames(pcap: str) -> Iterator[tuple[float, bytes]]:
    """The frames of an Ethernet pcap file on the machine, each with when it was captured, in seconds."""
    data = guest_files["file"](machine, pcap)
    magic, *_, link = struct.unpack("<IHHiIII", data[:24])
    assert magic == 0xA1B2C3D4 and link == 1, (hex(magic), link)
    at = 24
    while at + 16 <= len(data):
        seconds, micros, length, _ = struct.unpack("<IIII", data[at : at + 16])
        yield seconds + micros / 1e6, data[at + 16 : at + 16 + length]
        at += 16 + length


def ipv4_packets(pcap: str) -> list[Packet]:
    """The IPv4 packets of an Ethernet pcap file on the machine."""
    found = []
    for at, frame in ethernet_frames(pcap):
        if frame[12:14] != b"\x08\x00":
            continue
        ip = frame[14:]
        header = (ip[0] & 0x0F) * 4
        found.append(Packet(ip[1], ip[9], dotted(ip[12:16]), dotted(ip[16:20]), ip[header:], at))
    return found


def dotted(address: bytes) -> str:
    return ".".join(map(str, address))


def mac(node: int, band: str) -> str:
    """A node's MAC on a band (04 §9): mesh24's is its batman-adv originator address."""
    return f"02:73:00:{node:02x}:00:{'24' if band == 'mesh24' else '05'}"


def node_of(address: str) -> int:
    return int(address.split(":")[3], 16)


class Carried(NamedTuple):
    """A batman-adv frame a node sent on a band, as captured there: when, its receiver, its packet type, its
    destinations (the multicast packet type's list, a unicast packet's originator), the length of its header and the
    Ethernet frame it carries."""

    at: float
    band: str
    receiver: str
    kind: int
    destinations: tuple[str, ...]
    header: int
    inner: bytes

    def __repr__(self) -> str:
        listed = [node_of(destination) for destination in self.destinations]
        return (
            f"<{PACKET_TYPES[self.kind]} on {self.band} at {self.at:.6f} to {self.receiver}, destinations {listed}, "
            f"header {self.header} B, {len(self.inner)} B carried>"
        )


def sent_on(pcap: str, node: int, band: str) -> list[Carried]:
    """The broadcast, multicast and unicast batman-adv frames `node` sent in a capture of its `band`."""
    found: list[Carried] = []
    for at, frame in ethernet_frames(pcap):
        if frame[12:14] != BATMAN or frame[6:12].hex(":") != mac(node, band):
            continue
        packet = frame[14:]
        if packet[0] == MCAST:
            (tvlv,) = struct.unpack(">H", packet[4:6])
            # The tracker is the only TVLV batman-adv 2026.4 puts in (batadv_mcast_forw_push).
            assert packet[6] == MCAST_TRACKER, packet[:16].hex()
            (count,) = struct.unpack(">H", packet[10:12])
            destinations = tuple(packet[12 + 6 * i : 18 + 6 * i].hex(":") for i in range(count))
            header = 6 + tvlv
        elif packet[0] == UNICAST:
            destinations, header = (packet[4:10].hex(":"),), UNICAST_HEADER
        elif packet[0] == BCAST:
            destinations, header = (), BCAST_HEADER
        else:
            continue
        found.append(Carried(at, band, frame[0:6].hex(":"), packet[0], destinations, header, packet[header:]))
    return found


def udp_in(inner: bytes) -> tuple[str, str, bytes] | None:
    """The source, destination and payload of the UDP over IPv4 an Ethernet frame carries, if it does."""
    ip = inner[14:]
    if inner[12:14] != b"\x08\x00" or ip[9] != UDP:
        return None
    header = (ip[0] & 0x0F) * 4
    (port,) = struct.unpack(">H", ip[header + 2 : header + 4])
    return dotted(ip[12:16]), f"{dotted(ip[16:20])}:{port}", ip[header + 8 :]


def netns(node: int, command: str) -> str:
    """A command run in the node's namespace with the machine's tools."""
    return f"{IP} netns exec skein-{node} {command}"


def counters(node: int) -> dict[str, int]:
    """bat0's ethtool counters at the node, as sim-tls reads them: a fixed table."""
    stats = machine.succeed(netns(node, "ethtool -S bat0"))
    return {key: int(value) for key, value in re.findall(r"^\s*(\w+): (\d+)$", stats, re.MULTILINE)}


def own_flags(node: int) -> dict[str, bool | int]:
    """The multicast flags the node announces (batctl's mesh_json)."""
    return json.loads(guest_files["output"](machine, netns(node, "batctl meshif bat0 mesh_json")))["mcast_flags"]


def announced(node: int) -> dict[str, dict[str, bool | int]]:
    """The multicast flags each originator announces as the node holds them (batctl's mcast_flags_json); an
    originator whose OGMs carry none has none."""
    table = json.loads(guest_files["output"](machine, netns(node, "batctl meshif bat0 mcast_flags_json")))
    return {entry["orig_address"]: entry["mcast_flags"] for entry in table if "mcast_flags" in entry}


def link_mtu(node: int, device: str) -> int:
    return int(json.loads(machine.succeed(netns(node, f"{IP} -j link show dev {device}")))[0]["mtu"])


def now() -> float:
    """The machine's time, in seconds since the epoch, as the captures' timestamps."""
    return float(machine.succeed("date +%s.%N"))


class Window(NamedTuple):
    """A window of node 1's datagrams to talkgroup 2: how many, their UDP payload's size, and the envelope node 1
    sends each in (ADR-171)."""

    name: str
    count: int
    size: int
    envelope: int


TREE = Window("tree", TREE_COUNT, SHORT, MCAST)
LARGEST = Window("largest", COUNT, LONGEST, MCAST)
ONE_MORE = Window("one more", COUNT, LONGEST + 1, UNICAST)
SWITCHED_OFF = Window("switched off", COUNT, SHORT, UNICAST)
SWITCHED_ON = Window("switched on", COUNT, SHORT, MCAST)
WINDOWS = (TREE, LARGEST, ONE_MORE, SWITCHED_OFF, SWITCHED_ON)
ENVELOPES = {BCAST: "flood", MCAST: "multicast", UNICAST: "multicast-copy"}
# Each datagram's window by its number, each window's span in run time, and how bat0's mcast_* counters grew in it.
datagrams: dict[int, Window] = {}
spans: dict[Window, tuple[float, float]] = {}
grown: dict[Window, dict[int, dict[str, int]]] = {}


def send(window: Window) -> None:
    """Node 1 sends the window's datagrams, each its number among all windows', zero-padded to the window's size."""
    before = {node: counters(node) for node in NODES}
    first, began = len(datagrams) + 1, now()
    script = (
        f"for n in $(seq {first} {first + window.count - 1}); do"
        f" printf %0{window.size}d $n > /dev/udp/{GROUP}/{GROUP_PORT}; sleep 0.2; done"
    )
    machine.succeed(netns(1, "bash -c " + shlex.quote(script)))
    # The last datagram at node 7, milliseconds after it went.
    machine.sleep(1)
    ended = now()
    after = {node: counters(node) for node in NODES}
    datagrams.update(dict.fromkeys(range(first, first + window.count), window))
    spans[window] = (began - start, ended - start)
    grown[window] = {
        node: {key: value - before[node][key] for key, value in after[node].items() if key.startswith("mcast_")}
        for node in NODES
    }
    machine.log(f"{window.name}: {window.count} × {window.size} B; bat0's mcast_* grew by {grown[window]}")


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
    # journald drops none of skein-sim's lines (its rate limit, by default 10,000 messages a unit in 30 s, is off):
    # the stop's absence check relies on every line being in.
    machine.succeed(f"systemd-run --unit={UNIT} -p LogRateLimitIntervalSec=0 skein-sim run {params['scenario']}")
    skein_sim.wait(r"testbed up")
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"
    flows = sorted(machine.succeed(f"ls {run}/flows").split())
    assert flows == ["broadcast-4.csv", "cot-1.csv", "geochat-2.csv", "probe-5.csv", "ptt-3.csv"], flows

with subtest("captures start before the flows: IGMP at EUDs 4 and 7, PTT at node 4"):
    igmp_at = {eud: capture(f"igmp-{eud}", f"skein-{eud}-eud", "eth0", "igmp") for eud in (4, 7)}
    ptt_at_4 = capture("ptt-4", "skein-4", "br0", f"udp and dst host {TALKGROUP}")

with subtest("the flows' windows close, and their last rows are written out"):
    skein_sim.wait(r"window closed flow=ptt-3")
    for sender in (1, 7):
        skein_sim.wait(rf"window closed flow=cot-1 sender={sender}")
    skein_sim.wait(r"window closed flow=geochat-2 sender=4")
    for sender in (1, 4, 7):
        skein_sim.wait(rf"window closed flow=broadcast-4 sender={sender}")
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

with subtest("talkgroup 2 from node 1: nodes 4 and 7 join it and want all IPv4 multicast, its two destinations"):
    toml = tomllib.loads(guest_files["text"](machine, f"{run}/run.toml"))
    start = datetime.fromisoformat(toml["start"]).timestamp()
    # The probe runs from here on, beside node 1's datagrams.
    machine.wait_until_succeeds(
        f"test $(date +%s) -ge {math.ceil(start + PROBE_START)}", timeout=timedelta(seconds=120)
    )
    pcaps = {
        (node, band): capture(f"{band}-{node}", f"skein-{node}", band, "ether proto 0x4305")
        for node in (1, 4)
        for band in BANDS
    }
    for node in (4, 7):
        machine.succeed(netns(node, f"{IP} addr add {GROUP}/32 dev br0 autojoin"))
    # No route covers a group until one is added.
    machine.succeed(netns(1, f"{IP} route add 224.0.0.0/4 dev br0"))
    # Without a querier every node wants all IPv4 multicast (ADR-113), so a routable group's destinations are all other
    # nodes, joined or not (batman-adv 2026.4, multicast.c:319-327, 1253-1268); node 1 lists itself in none.
    flags = announced(1)
    assert sorted(flags) == [mac(4, "mesh24"), mac(7, "mesh24")], flags
    assert all(each["want_all_ipv4"] and each["have_mc_ptype_capa"] for each in flags.values()), flags

with subtest("node 1 sends short datagrams to talkgroup 2, then 1212-B ones and 1213-B ones"):
    assert LONGEST == 1212, LONGEST
    for window in (TREE, LARGEST, ONE_MORE):
        send(window)
    # The tables of node 4's unicast relays (#435), for what it receives on each band: batman-adv lists only the
    # neighbours on that band, at their throughput in that table (bat_v.c:317-319), so a best next hop on the other
    # band shows as no entry marked best.
    for band in BANDS:
        table = guest_files["output"](machine, netns(4, f"batctl meshif bat0 originators -i {band}")).decode()
        machine.log(f"node 4's originators for what it receives on {band}:\n{table}")

with subtest("node 7's mesh24 below IPV6_MIN_MTU turns the packet type off at node 1, its MTU back on"):
    mesh_mtu, bat0_mtu = link_mtu(7, "mesh24"), link_mtu(7, "bat0")
    machine.succeed(netns(7, f"{IP} link set mesh24 mtu {IPV6_MIN_MTU - 1}"))
    lowered = now()
    assert link_mtu(7, "mesh24") == IPV6_MIN_MTU - 1, link_mtu(7, "mesh24")
    # Each node checks its active hard interfaces every 500 ms, and node 7's next OGM tells node 1 across node 4
    # (batman-adv 2026.4, multicast.c:246-264; main.h:38).
    retry(lambda _: not own_flags(7)["have_mc_ptype_capa"], timeout=timedelta(seconds=30))
    retry(lambda _: not announced(1)[mac(7, "mesh24")]["have_mc_ptype_capa"], timeout=timedelta(seconds=30))
    machine.log(
        f"node 1 saw node 7 without the capability {now() - lowered:.1f} s after its mesh24 went to {IPV6_MIN_MTU - 1} B"
    )
    # With fragmentation on, bat0 keeps its MTU (hard-interface.c:653-714).
    assert link_mtu(7, "bat0") == bat0_mtu, (link_mtu(7, "bat0"), bat0_mtu)
    send(SWITCHED_OFF)
    machine.succeed(netns(7, f"{IP} link set mesh24 mtu {mesh_mtu}"))
    raised = now()
    retry(lambda _: own_flags(7)["have_mc_ptype_capa"], timeout=timedelta(seconds=30))
    retry(lambda _: announced(1)[mac(7, "mesh24")]["have_mc_ptype_capa"], timeout=timedelta(seconds=30))
    machine.log(f"node 1 saw node 7 with the capability {now() - raised:.1f} s after its mesh24 went to {mesh_mtu} B")
    send(SWITCHED_ON)
    for node, band in pcaps:
        machine.succeed(f"systemctl stop capture-{band}-{node}")

with subtest("on the wire: each datagram in the packet type, one frame per next hop, or as 2 unicast copies"):
    carried: dict[tuple[int, int], list[Carried]] = defaultdict(list)
    probes: list[tuple[int, Carried]] = []
    for (node, band), pcap in pcaps.items():
        for frame in sent_on(pcap, node, band):
            udp = udp_in(frame.inner)
            if udp is None:
                continue
            source, destination, payload = udp
            if (source, destination.split(":")[0]) == (EUDS[1], EUDS[7]):
                probes.append((node, frame))
            elif destination == f"{GROUP}:{GROUP_PORT}":
                # A datagram split by the shell would show here as two of other sizes.
                assert payload.isdigit() and int(payload) in datagrams, (node, frame)
                number = int(payload)
                assert payload == f"{number:0{datagrams[number].size}d}".encode(), (node, number, len(payload))
                carried[(node, number)].append(frame)
    hops: dict[tuple[int, str], list[tuple[float, str]]] = defaultdict(list)
    for row in rows(f"{run}/metrics/originators.csv"):
        hops[(int(row["node"]), row["originator"])].append((float(row["t_s"]), row["next_hop"]))

    def next_hops(node: int, originator: str, window: Window) -> set[str]:
        """The next hops the node's dumps gave to the originator while the window sent, and a dump either side (they
        come every second, metrics::PERIOD). The relay takes the one in force when it sends, which no dump may see:
        where two routes nearly tie, the best can change bands and back between two dumps (#1015)."""
        began, ended = spans[window]
        return {next_hop for t, next_hop in hops[(node, originator)] if began - 1.5 <= t <= ended + 1.5}

    destinations = sorted(mac(node, "mesh24") for node in (4, 7))
    # A frame checked against its window's one next hop, or either of two, or none: no dump; by the node that sent it.
    checked: Counter[tuple[int, str]] = Counter()
    seen: dict[tuple[str, int, str], set[str]] = {}
    # Frames whose next hop is not the one the node's last dump before them gave, by window and node: how often the
    # relay runs ahead of the dumps, which the windows' sets let pass.
    ahead: Counter[tuple[str, int]] = Counter()
    split: Counter[tuple[str, int]] = Counter()
    for number, window in datagrams.items():
        ones, fours = carried[(1, number)], carried[(4, number)]
        assert {frame.kind for frame in ones + fours} == {window.envelope}, (window.name, number, ones, fours)
        assert all(len(frame.inner) == INNER_HEADERS + window.size for frame in ones + fours), (window.name, number)
        # Node 1's one neighbour is node 4, on each band; node 4 sends each on once, to node 7.
        assert all(frame.receiver == mac(4, frame.band) for frame in ones), (window.name, number, ones)
        assert len(fours) == 1, (window.name, number, fours)
        (onward,) = fours
        assert onward.receiver == mac(7, onward.band) and onward.destinations == (mac(7, "mesh24"),), onward
        if window.envelope == MCAST:
            # One frame per next hop, the destinations behind it in its list (multicast_forw.c:964-1009).
            assert sorted(d for frame in ones for d in frame.destinations) == destinations, (window.name, ones)
            assert len({frame.receiver for frame in ones}) == len(ones), (window.name, ones)
            assert all(frame.header == multicast_header(len(frame.destinations)) for frame in ones + fours), ones
            # A multicast relay takes its next hop from the default table, as the sender does (multicast_forw.c:980).
            looked_up = [(1, frame) for frame in ones] + [(4, onward)]
        else:
            assert sorted(frame.destinations for frame in ones) == [(d,) for d in destinations], (window.name, ones)
            assert all(frame.header == UNICAST_HEADER for frame in ones + fours), (window.name, ones)
            # A unicast relay takes it from the table of the band it received on, which originators.csv does not
            # hold: logged below.
            looked_up = [(1, frame) for frame in ones]
        for node, frame in looked_up:
            for destination in frame.destinations:
                routes = seen.setdefault((window.name, node, destination), next_hops(node, destination, window))
                assert not routes or frame.receiver in routes, (window.name, number, node, destination, routes, frame)
                checked[(node, ("none", "one", "either")[min(len(routes), 2)])] += 1
                last = [next_hop for t, next_hop in hops[(node, destination)] if t <= frame.at - start]
                if last and last[-1] != frame.receiver:
                    ahead[(window.name, node)] += 1
        split[(window.name, len(ones))] += 1
    # The sender's and the relay's next hops each checked against the default table, where every dump of a window
    # agrees: the relay's, node 4's, can be either band in no more than some windows.
    assert checked[(1, "one")] > 0 and checked[(4, "one")] > 0, checked
    machine.log(f"next hops checked against originators.csv: {dict(checked)}; frames from node 1: {dict(split)}")
    machine.log(f"each window's next hops in the dumps: {seen}; frames ahead of the last dump: {dict(ahead)}")

with subtest("bat0's counters: batman-adv counts the packet type at node 1, across node 4 and at node 7"):
    for window in (TREE, LARGEST, SWITCHED_ON):
        counts = grown[window]
        from_1 = sum(len(carried[(1, number)]) for number, each in datagrams.items() if each == window)
        # Lower bounds: other packets go in the packet type too, as the EUDs' IPv6 to link-local groups (until S3.09).
        assert counts[1]["mcast_tx_local"] >= window.count and counts[1]["mcast_tx"] >= from_1, (window.name, counts)
        assert counts[4]["mcast_rx_local"] >= window.count and counts[4]["mcast_fwd"] >= window.count, counts
        assert counts[4]["mcast_tx"] >= window.count and counts[7]["mcast_rx_local"] >= window.count, counts

with subtest("on the air: the airtime's multicast and multicast-copy frames at least those captured"):
    last = max(frame.at for found in carried.values() for frame in found) - start
    written_by(math.floor(last) + 2)
    airtime = rows(f"{run}/metrics/airtime.csv")
    for window in WINDOWS:
        found = [
            (node, frame) for (node, number), each in carried.items() if datagrams[number] == window for frame in each
        ]
        captured = Counter((str(node), frame.band, ENVELOPES[frame.kind]) for node, frame in found)
        times = [frame.at - start for _, frame in found]
        seconds = range(math.floor(min(times)), math.floor(max(times)) + 2)
        summed = totals([row for row in airtime if math.floor(float(row["t_s"])) in seconds])
        for key, count in sorted(captured.items()):
            assert summed[key]["frames"] >= count, (window.name, key, count, dict(summed[key]))
            machine.log(f"{window.name}: {key}: {count} captured, airtime {dict(summed[key])}")

with subtest("the relays' bands, logged (#435): the packet type's by the default table, unicast's by the band's"):
    for window in WINDOWS:
        began, ended = spans[window]
        found = [
            (node, frame) for (node, number), each in carried.items() if datagrams[number] == window for frame in each
        ]
        bands = Counter(
            (node, ENVELOPES[frame.kind], tuple(node_of(d) for d in frame.destinations), frame.band)
            for node, frame in found
        )
        probed = Counter((node, frame.band) for node, frame in probes if began <= frame.at - start < ended)
        machine.log(f"{window.name} ({began:.1f}–{ended:.1f} s): frames {dict(bands)}; the probe's {dict(probed)}")
    began, ended = spans[TREE][0], spans[SWITCHED_ON][1]
    # The probe's packets beside every window's.
    assert PROBE_START <= began and ended < PROBE_END, (began, ended)
    routes = Counter(
        (int(row["node"]), int(row["originator_node"]), int(row["next_hop_node"]), row["band"])
        for row in rows(f"{run}/metrics/originators.csv")
        if row["node"] in ("1", "4") and began <= float(row["t_s"]) < ended
    )
    machine.log(f"default tables' next hops, {began:.0f}–{ended:.0f} s: {dict(routes)}")
    throughputs: dict[tuple[str, str, str], list[float]] = defaultdict(list)
    for row in rows(f"{run}/metrics/neighbours.csv"):
        if began <= float(row["t_s"]) < ended:
            throughputs[(row["node"], row["neighbour_node"], row["band"])].append(float(row["throughput_mbps"]))
    means = {link: round(statistics.mean(each), 1) for link, each in sorted(throughputs.items())}
    machine.log(f"neighbours' throughput (Mb/s), {began:.0f}–{ended:.0f} s: {means}")

with subtest(
    "stopping the run removes the testbed, and judges its assert: every broadcast reached every other EUD; no receiver "
    "left out a datagram it should not have got"
):
    machine.succeed(f"systemctl stop {UNIT}")
    assert 'ending = "stopped"' in machine.succeed(f"cat {run}/run.toml")
    # journald reads the unit's output on its own schedule, so its last lines can reach the journal after the stop
    # returns (#999). skein-sim's last line says where its report is, after every warning of the run: once it is in,
    # the journal is whole, and a line missing from it was never written.
    skein_sim.wait_for_end()
    journal = skein_sim.read()
    assert "1 of 1 asserts held" in journal, journal
    assert "flow datagrams left out" not in journal, journal
    report = {(r["assert"], r["threshold"]): r for r in rows(f"{run}/report/asserts.csv")}
    assert {key: r["verdict"] for key, r in report.items()} == {("broadcast-delivered", "rate == 1"): "pass"}, report
    # A sample for each datagram and each other EUD.
    judged = report[("broadcast-delivered", "rate == 1")]
    assert judged["samples"] == str(len(expected)) and float(judged["value"]) == 1, (judged, len(expected))
