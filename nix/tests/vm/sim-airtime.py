# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-airtime (S2.12a, S2.12b, S2.13d, S2.26; 08 §2.6, §4, ADR-112, ADR-113, ADR-134, ADR-172): skein-sim
accounts each frame's airtime from wmediumd's frame records into the run's metrics/airtime.csv and channel.csv, each
data frame by what it carries, decrypted with its transmitter's keys.

Nodes 1 and 4 stand 100 m apart, each with an EUD. mesh5 joins after its CAC, at about 55 s. Seconds of the run:
- 70 to 88, idle: each node on each band beacons once each 200-TU interval (04 §4.1), each TBTT once although mesh
  synchronisation keeps setting the TSF back (#287, ADR-174); sends batman-adv's ELP to all and an OGM each interval
  the node runs (`batctl`: the static mesh runs batman's defaults until radiod sets the profile's, S3), and two
  262-byte ELP probes to its neighbour each ELP interval. Group frames go at the multicast rate, 24 Mb/s (04 §4.1):
  each beacon's, ELP's and flood's airtime is its TXTIME with its FCS, worked out here.
- from 88: node 1 pings the mesh's broadcast address 5 times: 3 floods of each on each band (batman-adv's 3 sends on
  a wireless interface), and none from node 4, whose one neighbour is the originator.
- from 98: node 4 joins the gossip's group and a PTT talkgroup (04 §9); node 1 sends 10 datagrams to the gossip's
  group and port, 10 to the talkgroup, and 5 of 1300 bytes to each, too long for batman-adv's multicast packet: 10
  gossip frames in the multicast packet type, which batman-adv takes whenever the packet fits (ADR-171), and 5 or
  more unicast copies of the long gossip; 10 or more talkgroup frames in the multicast packet type, and 5 or more
  unicast copies of the long ones. Then node 1 floods its own multicast (`multicast_forceflood`) for 5 more gossip
  datagrams: 3 gossip floods of each on each band, and none from node 4 (ADR-172).
- 115 to 125: a probe flow from node 1's EUD to node 4's, 50 packets a second: data frames.
Each band's control and flood shares each second are their categories' airtime, exact to the µs; no data frame stays
undecrypted, nothing is missed, and no record problem or TXTIME other than wmediumd's is logged. From 88 s, with both
bands up on both nodes, hwsim refuses no copy wmediumd sends it: none crosses bands, as wmediumd's configuration cuts
those pairs (ADR-125). In the whole run no frame is `non-batman`: the nodes send no IPv6 on their mesh interfaces
(ADR-180, S2.24), and skein-sim's assert of it holds when the test stops the run. The EUDs' IPv6 still crosses inside
batman-adv's packets until the bridge filter (S3.09).

params: scenario (the run, held until the test stops it), guest_files (guest_files.py, which reads a file or a long
output whole), beacons (beacons.py, each radio's beacons in a window and the counts its interval allows), journal
(journal.py, skein-sim's journal: a line waited for in the guest, the journal read whole).
"""

import math
import runpy
import shlex
from collections import defaultdict
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])
beacons = runpy.run_path(params["beacons"])

UNIT = "skein-sim-run"
# skein-sim's journal: each line the script needs waited for in the guest, the journal read whole (#999).
skein_sim = runpy.run_path(params["journal"])["Journal"](machine, UNIT, guest_files["output"])
RUNS = "/var/lib/skein-sim/runs/sim-airtime"
NODES = (1, 4)
BANDS = ("mesh24", "mesh5")
# The windows of the run checked, [start, end) in seconds.
IDLE = (70, 88)
FLOODS = (88, 98)
GROUPS = (98, 114)
FLOW = (115, 127)
END = 130
# The multicast rate, 24 Mb/s (04 §4.1): 96 data bits an OFDM symbol (Table 17-4).
MULTICAST_BITS_PER_SYMBOL = 96
# An ELP probe's frame: the 200-byte probe (BATADV_ELP_MIN_PROBE_SIZE, after its Ethernet header) in the 4-address
# header, QoS control, mesh control, LLC/SNAP, CCMP header and MIC: 200 + 30 + 2 + 6 + 8 + 8 + 8.
PROBE_BYTES = 262
# batman V sends two probes to each neighbour each ELP interval (BATADV_ELP_PROBES_PER_NODE).
PROBES = 2
# A flooded broadcast's sends on a wireless interface (BATADV_NUM_BCASTS_WIRELESS).
FLOOD_SENDS = 3
PINGS = 5
DATAGRAMS = 10
LONG_DATAGRAMS = 5
FLOODED_GOSSIP = 5
# The probe flow's rate (08 §2.4, `probe`), less a tenth for its first and last second.
FLOW_PACKETS = 50 * 10 * 9 // 10
# REQ-NET-06's control traffic, and the floods beside it (ADR-113).
CONTROL = {"beacon", "peering", "elp", "elp-probe", "ogm", "gossip", "gossip-copy", "gossip-flood"}
FLOOD = {"flood"}
# What wmediumd logs when hwsim refuses a copy of a frame (HWSIM_CMD_FRAME, 2): EINVAL from
# hwsim_cloned_frame_received_nl, for a radio on another channel or with no interface on one.
REFUSED_COPY = "nl: cmd 2, .*: Invalid argument"


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def ofdm_txtime(length: int, bits_per_symbol: int, band: str) -> int:
    """TXTIME of an OFDM PPDU of length bytes (17.4.3): 20 us, the 4-us symbols of SERVICE, data and tail, and on
    2.4 GHz the 6-us signal extension (18.3.2.4)."""
    return 20 + 4 * math.ceil((16 + 8 * length + 6) / bits_per_symbol) + (6 if band == "mesh24" else 0)


def within(table: list[dict[str, str]], window: tuple[int, int]) -> list[dict[str, str]]:
    return [row for row in table if window[0] <= float(row["t_s"]) < window[1]]


def totals(table: list[dict[str, str]]) -> dict[tuple[str, str, str], dict[str, int]]:
    """The window's frames, tries, bytes and airtime per node, band and category."""
    summed: dict[tuple[str, str, str], dict[str, int]] = defaultdict(lambda: defaultdict(int))
    for row in table:
        for column in ("frames", "tries", "bytes", "airtime_us"):
            summed[(row["node"], row["band"], row["category"])][column] += int(row[column])
    return summed


def written_by(second: int) -> None:
    """Waits until the run's second `second` is written, 2 s after it ends."""
    machine.wait_until_succeeds(
        f"awk -F, 'NR > 1 && $1 >= {second}' {metrics}/channel.csv | grep -q .", timeout=timedelta(seconds=300)
    )


def exact_group_airtime(table: list[dict[str, str]], categories: set[str]) -> None:
    """Each row of a group category whose frames all have one length: its airtime is theirs at 24 Mb/s, no ACK."""
    for row in table:
        if row["category"] not in categories:
            continue
        frames, length = int(row["frames"]), int(row["bytes"]) // int(row["frames"])
        assert int(row["bytes"]) == frames * length and int(row["tries"]) == frames, row
        each = ofdm_txtime(length + 4, MULTICAST_BITS_PER_SYMBOL, row["band"])
        assert int(row["airtime_us"]) == frames * each, (row, each)


machine.wait_for_unit("multi-user.target")

with subtest("a run of two nodes starts, and its airtime files fill each second"):
    # journald drops none of skein-sim's lines (its rate limit, by default 10,000 messages a unit in 30 s, is off):
    # the stop's absence check relies on every line being in.
    machine.succeed(f"systemd-run --unit={UNIT} -p LogRateLimitIntervalSec=0 skein-sim run {params['scenario']}")
    skein_sim.wait(r"testbed up")
    (run,) = machine.succeed(f"ls {RUNS}").split()
    metrics = f"{RUNS}/{run}/metrics"
    written_by(FLOODS[0] - 2)
    # Both bands run on both nodes from here: mesh5 joined at about 55 s.
    both_bands = machine.succeed("date +%s").strip()

with subtest("traffic: broadcast pings, gossip and multicast to node 4's groups"):
    machine.succeed(in_container(1, f"ping -b -c {PINGS} -i 0.5 10.73.255.255 || true"))
    written_by(GROUPS[0] - 2)
    machine.succeed(
        in_container(4, "ip addr add 239.73.0.1/32 dev br0 autojoin; ip addr add 239.73.16.1/32 dev br0 autojoin")
    )
    # No route covers a group until one is added.
    machine.succeed(in_container(1, "ip route add 224.0.0.0/4 dev br0"))
    machine.succeed(
        in_container(
            1,
            "bash -c 'for i in $(seq "
            f"{DATAGRAMS}); do echo -n gossip$i > /dev/udp/239.73.0.1/7373; sleep 0.2; done;"
            f" for i in $(seq {DATAGRAMS}); do echo -n ptt$i > /dev/udp/239.73.16.1/5004; sleep 0.2; done;"
            f" for i in $(seq {LONG_DATAGRAMS}); do head -c 1300 /dev/zero > /dev/udp/239.73.16.1/5004; sleep 0.2;"
            f" done; for i in $(seq {LONG_DATAGRAMS}); do head -c 1300 /dev/zero > /dev/udp/239.73.0.1/7373;"
            " sleep 0.2; done'",
        )
    )
    # Node 1 floods its own multicast meanwhile: multicast_forceflood replaces the node's own choice of envelope alone
    # (batadv_mcast_forw_mode_check, net/batman-adv/multicast.c:1111, 2026.4), whatever batctl's man page says.
    machine.succeed(in_container(1, "batctl meshif bat0 multicast_forceflood 1"))
    machine.succeed(
        in_container(
            1,
            f"bash -c 'for i in $(seq {FLOODED_GOSSIP}); do echo -n gflood$i > /dev/udp/239.73.0.1/7373;"
            " sleep 0.2; done'",
        )
    )
    machine.succeed(in_container(1, "batctl meshif bat0 multicast_forceflood 0"))
    written_by(END)
    airtime = rows(f"{metrics}/airtime.csv")
    channels = rows(f"{metrics}/channel.csv")
    for name, window in (("idle", IDLE), ("floods", FLOODS), ("groups", GROUPS), ("flow", FLOW)):
        for key, total in sorted(totals(within(airtime, window)).items()):
            machine.log(f"{name} {window}: {key}: {dict(total)}")

with subtest("idle: beacons, ELP and its probes, OGMs as the node's intervals give them"):
    idle = within(airtime, IDLE)
    seconds = IDLE[1] - IDLE[0]
    summed = totals(idle)
    sent, allowed = beacons["counts"](airtime, IDLE), beacons["allowed"](IDLE)
    orig_ms = {node: int(machine.succeed(in_container(node, "batctl meshif bat0 orig_interval"))) for node in NODES}
    for node in NODES:
        for band in BANDS:
            assert sent[(str(node), band)] in allowed, (node, band, sent[(str(node), band)], allowed)
            elp_ms = int(machine.succeed(in_container(node, f"batctl hardif {band} elp_interval")))
            elp = summed[(str(node), band, "elp")]
            assert abs(elp["frames"] - seconds * 1000 // elp_ms) <= 2, (node, band, dict(elp))
            probes = summed[(str(node), band, "elp-probe")]
            assert abs(probes["frames"] - PROBES * seconds * 1000 // elp_ms) <= 4, (node, band, dict(probes))
            assert probes["bytes"] == probes["frames"] * PROBE_BYTES, (node, band, dict(probes))
            ogm = summed[(str(node), band, "ogm")]
            assert abs(ogm["frames"] - seconds * 1000 // orig_ms[node]) <= 2, (node, band, dict(ogm))
    exact_group_airtime(idle, {"beacon", "elp"})

with subtest("floods: each broadcast ping sent 3 times on each band by node 1, none by node 4"):
    floods = [row for row in within(airtime, FLOODS) if row["category"] == "flood"]
    summed = totals(floods)
    for band in BANDS:
        assert summed[("1", band, "flood")]["frames"] == FLOOD_SENDS * PINGS, (band, floods)
        assert summed[("4", band, "flood")]["frames"] == 0, (band, floods)
    exact_group_airtime(floods, FLOOD)

with subtest("groups: the gossip and the talkgroup's datagrams by their envelope, the packet type, copies or floods"):
    groups = within(airtime, GROUPS)
    summed = totals(groups)
    # The short gossip in the multicast packet type, its long datagrams' copies and its floods each in their own
    # category (ADR-172).
    gossip = sum(summed[("1", band, "gossip")]["frames"] for band in BANDS)
    assert gossip == DATAGRAMS, dict(summed)
    gossip_copies = sum(summed[("1", band, "gossip-copy")]["frames"] for band in BANDS)
    gossip_copied = sum(summed[("1", band, "gossip-copy")]["bytes"] for band in BANDS)
    assert gossip_copies >= LONG_DATAGRAMS and gossip_copied >= LONG_DATAGRAMS * 1300, dict(summed)
    for band in BANDS:
        assert summed[("1", band, "gossip-flood")]["frames"] == FLOOD_SENDS * FLOODED_GOSSIP, (band, dict(summed))
        assert summed[("4", band, "gossip-flood")]["frames"] == 0, (band, dict(summed))
    exact_group_airtime(groups, {"gossip-flood"})
    # The short datagrams fit the multicast packet type, which batman-adv takes first (ADR-171).
    multicast = sum(summed[("1", band, "multicast")]["frames"] for band in BANDS)
    assert multicast >= DATAGRAMS, dict(summed)
    # The long datagrams' unicast copies: 1300 bytes of UDP, and the headers around them.
    copies = sum(summed[("1", band, "multicast-copy")]["frames"] for band in BANDS)
    copied = sum(summed[("1", band, "multicast-copy")]["bytes"] for band in BANDS)
    assert copies >= LONG_DATAGRAMS and copied >= LONG_DATAGRAMS * 1300, dict(summed)
    machine.log(
        f"node 1's group datagrams: {multicast} in the multicast packet type, {copies} unicast copies; its gossip:"
        f" {gossip} in the packet type, {gossip_copies} copies, {FLOODED_GOSSIP} flooded"
    )

with subtest("flow: the probe flow's packets as data"):
    summed = totals(within(airtime, FLOW))
    data = sum(summed[("1", band, "data")]["frames"] for band in BANDS)
    assert data >= FLOW_PACKETS, dict(summed)

with subtest("once both bands run, hwsim refuses no copy wmediumd sends: none crosses bands (ADR-125)"):
    refused = f"journalctl -u wmediumd -o cat {{}} | grep -cE {shlex.quote(REFUSED_COPY)} || true"
    machine.log(f"copies refused in the whole run: {machine.succeed(refused.format('')).strip()}")
    since = machine.succeed(refused.format(f"--since=@{both_bands}")).strip()
    assert since == "0", f"{since} copies refused since both bands run"

with subtest("channel.csv: each band's busy, control and flood time is its rows' airtime, exact; nothing missed"):
    busy: dict[tuple[str, str], dict[str, int]] = defaultdict(lambda: defaultdict(int))
    for row in airtime:
        us = int(row["airtime_us"])
        shares = busy[(row["t_s"], row["band"])]
        shares["busy"] += us
        shares["control"] += us if row["category"] in CONTROL else 0
        shares["flood"] += us if row["category"] in FLOOD else 0
    checked = within(channels, (0, END))
    assert len(checked) == END * len(BANDS), len(checked)
    for row in checked:
        for share in ("busy", "control", "flood"):
            us = busy[(row["t_s"], row["band"])][share]
            assert int(row[f"{share}_us"]) == us, (row, share, us)
            assert row[f"{share}_pct"] == f"{us // 10000}.{us % 10000:04}", (row, share, us)
    assert all(row["missed"] == "0" for row in channels), [row for row in channels if row["missed"] != "0"]
    assert not [row for row in airtime if row["category"] == "undecrypted"], "undecrypted frames"

with subtest("stopping the run writes the rest; no record had a problem, no TXTIME was other than wmediumd's"):
    machine.succeed(f"systemctl stop {UNIT}")
    # journald reads the unit's output on its own schedule, so its last lines can reach the journal after the stop
    # returns (#999). skein-sim's last line says where its report is, after every warning of the run: once it is in,
    # the journal is whole, and a line missing from it was never written.
    skein_sim.wait_for_end()
    journal = skein_sim.read()
    assert "stopped; testbed removed" in journal, journal
    assert "airtime records with problems" not in journal, journal
    assert not machine.succeed("ls /run/wmediumd/frames.sock 2>/dev/null || true").strip()

with subtest("no non-batman frame in the whole run, and skein-sim's assert of it holds (ADR-180, T35)"):
    # Every second, node and band: the nodes' mesh interfaces send no IPv6 of their own (S2.24).
    airtime = rows(f"{metrics}/airtime.csv")
    others = [row for row in airtime if row["category"] == "non-batman"]
    report = {(r["assert"], r["threshold"]): r["verdict"] for r in rows(f"{RUNS}/{run}/report/asserts.csv")}
    machine.log(f"non-batman: {sum(int(row['frames']) for row in others)} frames in {len(others)} rows; {report}")
    assert not others, others[:10]
    assert "1 of 1 asserts held" in journal, journal
    assert report == {("ipv4-only", "max == 0"): "pass"}, report
