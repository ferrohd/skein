# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test wmediumd (S1.11, S2.18-S2.20, S2.02b, S2.14c; ADR-063, ADR-087-ADR-089, ADR-096, ADR-204): the simulator's
medium.

The pinned Mininet-WiFi fork of wmediumd, with Skein's patches, mediates the frames of the simulator's patched
mac80211_hwsim radios (channels=1, 08 §2.1). Its wserver socket changes a link at runtime in each of its three modes:
SNR_UPDATE and ONE_WAY_SNR_UPDATE, ERRPROB_UPDATE and POSITION_UPDATE (08 §2.3); ONE_WAY_GRAY_UPDATE makes one
direction of a link gray in any mode, losing its unicast data frames while its broadcasts and unicast management frames
pass (Skein's patch 0011, ADR-204). Rate control follows the SNR at HT and VHT rates in the 04 §4.1 configuration, keeps
learning under Block Ack sessions, and unicast management frames follow the link. With one medium per band a busy mesh5 link no longer delays mesh24's frames (#211). wmediumd reports each
frame it queues to the socket of its -f, with every rate it tried (Skein's patch 0006, ADR-112). A radio that is busy
when wmediumd stops still sends on hwsim's own medium (ADR-139).

Nodes A and B form an open HT 802.11s mesh on channel 11 from two network namespaces, so their frames cross the medium;
node C is on channel 6. Nodes D and E (namespace e) run Skein's wpa_supplicant with the 04 §4.1 configuration: mesh24
on 1+5 and mesh5 on the DFS pair 100+104.

params: version (the pinned wmediumd), stations (a, b, c, d24, e24, d5, e5: their interface MACs), configs (snr,
snr-bands, errprob, path_loss: wmediumd configuration files), meshes (mesh24, mesh5: wpa_supplicant configuration files), wserver
(the client script, wserver.py), frames (the frame records' receiver, frames.py), kernel_release (of the kernel the machine
boots), guest_files (guest_files.py, which reads a file or a long output whole).
"""

import json
import math
import re
import runpy
from datetime import timedelta
from typing import NamedTuple

guest_files = runpy.run_path(params["guest_files"])

STATIONS = params["stations"]
A, B, C = STATIONS["a"], STATIONS["b"], STATIONS["c"]
D24, E24, D5, E5 = STATIONS["d24"], STATIONS["e24"], STATIONS["d5"], STATIONS["e5"]
# A MAC no station has.
UNKNOWN = "02:73:00:fe:00:24"
SOCKET = "/var/run/wmediumd.sock"
# Where wmediumd sends its frame records (-f, ADR-112); frames.py binds it while it listens.
FRAMES = "/run/wmediumd-frames.sock"
# What mac80211_hwsim logs when wmediumd's registration ends and every radio hears every other.
FALLBACK = "switching to perfect channel medium"
# A's station entry for B in mac80211's debugfs. A glob, as best_rate's path: their files are read with `cat`, which
# the shell expands, not with guest_files.py's `text`, which quotes the path.
STATION_B = f"/sys/kernel/debug/ieee80211/phy*/netdev:wlan0/stations/{B}"
# Status reports rate control must take during a 10-s iperf3 run. A frozen rate control takes none
# once the Block Ack session is up (a few dozen in all); a working one, one per frame (thousands).
LEARNING = 1000


class Rate(NamedTuple):
    """A rate as minstrel_ht's rc_stats_csv names it."""

    phy: str  # HT, VHT, OFDM or CCK
    width: int  # MHz
    mcs: int  # -1 for OFDM and CCK
    nss: int


# The model's best two rates for 1500-byte frames at each SNR of the rate checks, by tools/wifi-rates-reference, with
# their Mb/s at short GI. hwsim's radios have two HT and eight VHT streams; minstrel_ht uses up to four. At 14 and
# 35 dB a model without the width or the stream penalty (ADR-087) makes faster rates best: HT MCS 10 (90 Mb/s), VHT
# MCS 8 or 9 on four streams (720, 800). At 14 dB the 04 §4.1 multicast rate (24 Mb/s), which ARP needs, still loses
# no frames; at 10 dB it loses 87 %.
BEST_RATES = {
    ("mesh24", 40): {Rate("HT", 40, 15, 2), Rate("HT", 40, 14, 2)},  # 300, 270
    ("mesh24", 14): {Rate("HT", 40, 9, 2), Rate("HT", 40, 2, 1)},  # 60, 45
    ("mesh5", 40): {Rate("VHT", 40, 9, 4), Rate("VHT", 40, 8, 4)},  # 800, 720
    ("mesh5", 35): {Rate("VHT", 40, 7, 4), Rate("VHT", 40, 6, 4)},  # 600, 540
}


# E's addresses on D -> E's two links; mesh5's iperf3 server listens on a port of its own.
MESH24_E, MESH5_E, MESH5_PORT = "198.51.100.2", "203.0.113.2", 5202
# How much a busy mesh5 may lengthen mesh24's round trip. Measured 2026-12-26, three runs each: with a backoff after
# each frame (ADR-163), a frame waits for the mesh5 frame on the air: 0.60-0.70 -> 4.19-4.53 ms in one medium
# (6.3-7.5x), 0.63-0.73 -> 0.51-0.57 ms in one medium per band. The bounds leave room on both sides. Before, a frame
# waited behind the mesh5 frames queued before it: up to hwsim's tx_depth of 4 (ADR-139), 0.56-0.79 -> 16.9-17.0 ms;
# with every frame wmediumd held (patch 0008 alone), 60-122 ms; for every frame queued on its medium (before patch
# 0008), 0.70 -> 45 ms (2026-12-20).
SLOWED, UNCHANGED = 3, 2


def ns_prefix(ns: str | None) -> str:
    return f"ip netns exec {ns} " if ns else ""


def wserver(*args: object) -> str:
    return machine.succeed(f"python3 {params['wserver']} {' '.join(map(str, args))}").strip()


def update(mode: str, request: tuple[object, ...], logged: str) -> None:
    """Sends a wserver update that must succeed and finds wmediumd's log line for it. The line shows the values wmediumd
    read, so a wrong byte order or encoding is caught even where the link would still go down and up."""
    assert wserver(*request) == "success", request
    machine.wait_until_succeeds(
        f"journalctl -o cat -u wmediumd-{mode} | grep -qF '{logged}'", timeout=timedelta(seconds=30)
    )


def set_snr(sender: str, receiver: str, snr: int) -> None:
    update("snr", ("snr", sender, receiver, snr), f"Performing SNR update: from={sender}, to={receiver}, snr={snr}")


def set_gray(mode: str, gray: int) -> None:
    """Makes both directions of A and B's link gray (1) or not (0)."""
    for sender, receiver in ((A, B), (B, A)):
        update(
            mode,
            ("gray", sender, receiver, gray),
            f"Performing one-way gray update: from={sender}, to={receiver}, gray={gray}",
        )


def tx_failed() -> int:
    """The frames A gave up sending to B: mac80211's count of frames never acknowledged."""
    found = re.search(r"tx failed:\s+(\d+)", machine.succeed(f"iw dev wlan0 station get {B}"))
    assert found, "no tx failed in A's station entry for B"
    return int(found[1])


def frame_control(record: dict) -> tuple[int, str]:
    """A frame record's frame type (0 management, 1 control, 2 data) and its receiver address (addr1)."""
    frame = bytes.fromhex(record["prefix"])
    return (frame[0] >> 2) & 0b11, frame[4:10].hex(":")


def start_wmediumd(mode: str) -> None:
    """Starts wmediumd as the unit wmediumd-<mode>, with the configuration of that mode."""
    # A marker in the kernel log, so each mode's checks read only the messages logged since it started.
    machine.succeed(f"echo skein-wmediumd-{mode} > /dev/kmsg")
    machine.succeed(f"systemd-run --unit=wmediumd-{mode} wmediumd -s -l 5 -f {FRAMES} -c {params['configs'][mode]}")
    machine.wait_until_succeeds(f"test -S {SOCKET}", timeout=timedelta(seconds=30))


def legacy_txtime(index: int, length: int, freq: int) -> int:
    """TXTIME of a frame of length bytes at hwsim's legacy rate index on freq, long preamble, as wmediumd computes it:
    without the FCS hwsim's frames lack. 2.4 GHz has the DSSS rates first (1, 2, 5.5, 11 Mb/s: 192 us and the bits at
    the rate, 15.3.6, 16.2.4), then OFDM; 5 GHz OFDM alone. OFDM: 20 us, the 4-us symbols of SERVICE, data and tail
    (17.4.3), and on 2.4 GHz the 6-us signal extension (18.3.2.4)."""
    if freq < 3000 and index < 4:
        return 192 + math.ceil(8 * length / (1, 2, 5.5, 11)[index])
    ofdm = index - 4 if freq < 3000 else index
    bits_per_symbol = (24, 36, 48, 72, 96, 144, 192, 216)[ofdm]
    return 20 + 4 * math.ceil((16 + 8 * length + 6) / bits_per_symbol) + (6 if freq < 3000 else 0)


def kernel_log_since(mode: str) -> str:
    return machine.succeed(f"dmesg | sed -n '/skein-wmediumd-{mode}/,$p'")


def stop_wmediumd(mode: str) -> None:
    # SIGINT is the fork's clean shutdown: it removes the socket (SIGTERM leaves it behind).
    assert FALLBACK not in kernel_log_since(mode), f"the medium fell back while wmediumd ran ({mode})"
    machine.succeed(f"systemctl kill --signal=INT wmediumd-{mode}")
    machine.wait_until_fails(f"systemctl is-active --quiet wmediumd-{mode}", timeout=timedelta(seconds=30))
    machine.succeed(f"test ! -e {SOCKET}")


def link_up(address: str = "192.0.2.2") -> None:
    machine.wait_until_succeeds(f"ping -c 1 -W 1 {address}", timeout=timedelta(seconds=30))


def link_down() -> None:
    machine.wait_until_fails("ping -c 2 -W 1 192.0.2.2", timeout=timedelta(seconds=30))


def data_received(ns: str | None, iface: str) -> int:
    """The data frames iface has passed up: its only peer is the other mesh point."""
    return int(machine.succeed(f"{ns_prefix(ns)}cat /sys/class/net/{iface}/statistics/rx_packets"))


def rate_control_reports() -> int:
    """The tx status reports minstrel_ht has taken for A's link to B: its total packet count."""
    stats = guest_files["output"](machine, f"cat {STATION_B}/rc_stats").decode()
    found = re.search(r"Total packet count::\s+ideal (\d+)\s+lookaround (\d+)", stats)
    assert found, stats
    return int(found[1]) + int(found[2])


def block_ack_tx_tid0() -> bool:
    """Whether A has a Block Ack session to B for TID 0 (best effort)."""
    for line in machine.succeed(f"cat {STATION_B}/agg_status").splitlines():
        fields = line.split()
        if fields and fields[0] == "00":
            return fields[4] == "1"
    raise AssertionError("no TID 0 in agg_status")


def rate_control_learns(seconds: int) -> None:
    """Best-effort traffic from A to B: a Block Ack session is up and rate control takes the frames' status."""
    before = rate_control_reports()
    machine.succeed(f"iperf3 -c 192.0.2.2 -t {seconds}")
    taken = rate_control_reports() - before
    print(f"rate control took {taken} status reports in {seconds} s")
    assert block_ack_tx_tid0(), "no Block Ack session"
    assert taken >= LEARNING, f"rate control took {taken} status reports in {seconds} s"


def best_rate(iface: str, peer: str) -> Rate:
    """minstrel_ht's best-throughput rate from iface to peer (max_tp_rate[0], flag A in rc_stats_csv)."""
    stats = guest_files["output"](
        machine, f"cat /sys/kernel/debug/ieee80211/phy*/netdev:{iface}/stations/{peer}/rc_stats_csv"
    ).decode()
    for line in stats.splitlines():
        group, _guard, streams, flags, name = line.split(",")[:5]
        if "A" not in flags:
            continue
        if group.startswith(("HT", "VHT")):
            # HT40 MCS15, VHT40 MCS9/4
            return Rate(group[:-2], int(group[-2:]), int(name.removeprefix("MCS").split("/")[0]), int(streams))
        return Rate(group, 20, -1, 1)
    raise AssertionError(f"no best rate in\n{stats}")


def lower_snr(sender: str, receiver: str, snr: int, address: str) -> None:
    set_snr(sender, receiver, snr)
    # minstrel_ht still trusts the rates that worked before the drop and gives each up only after enough frames fail at
    # it, while TCP backs off as nothing gets through. A flood that doesn't wait for replies sends those frames, as
    # steady traffic would.
    machine.execute(f"ping -i 0.01 -c 400 -W 1 {address}")
    link_up(address)


def settles_at_best_rate(mesh: str, snr: int, iface: str, peer: str, address: str) -> None:
    """10 s of best-effort traffic to the peer; then rate control's best rate is one of the model's best two."""
    machine.succeed(f"iperf3 -c {address} -t 10")
    rate = best_rate(iface, peer)
    print(f"{mesh} at {snr} dB: {rate}")
    assert rate in BEST_RATES[mesh, snr], f"{mesh} at {snr} dB: {rate}, not one of {BEST_RATES[mesh, snr]}"


def rtt(address: str) -> float:
    """The median round trip of 40 pings from D to E's `address`, 0.1 s apart, in ms."""
    out = machine.succeed(f"ping -c 40 -i 0.1 -W 2 {address}")
    times = sorted(float(t) for t in re.findall(r"time=([0-9.]+) ms", out))
    assert len(times) >= 30, out
    return times[len(times) // 2]


def mesh5_rates(rates: str) -> None:
    """Sets D's and E's mesh5 rate mask; none resets it."""
    machine.succeed(f"iw dev wlan5 set bitrates {rates}", f"ip netns exec e iw dev wlan6 set bitrates {rates}")


def mesh24_beside_busy_mesh5() -> tuple[float, float]:
    """mesh24's round trip alone, then while mesh5 fills its airtime (#211), in ms. mesh5 sends at 6 Mb/s OFDM alone:
    few frames, ~2 ms each, which fill the airtime and leave wmediumd's CPU alone. In the VM that CPU, not airtime,
    limits a fast link's throughput (11 Mb/s at HT MCS 15, measured 2026-12-20), so the throughput of a bulk flow
    shows wmediumd's load, not the medium; a frame's wait behind another band's airtime shows in its round trip."""
    alone = rtt(MESH24_E)
    mesh5_rates("legacy-5 6 ht-mcs-5 vht-mcs-5")
    machine.succeed(f"systemd-run --unit=mesh5-load --collect iperf3 -c {MESH5_E} -p {MESH5_PORT} -t 10")
    machine.sleep(2)
    beside = rtt(MESH24_E)
    machine.wait_until_fails("systemctl is-active --quiet mesh5-load", timeout=timedelta(seconds=30))
    mesh5_rates("")
    print(f"mesh24 round trip: {alone:.2f} ms alone, {beside:.2f} ms beside a busy mesh5")
    return alone, beside


def capture(name: str, ns: str | None, iface: str, pcap: str, expression: str) -> None:
    """Captures for 10 s the frames on iface that match expression, as the unit capture-<name>."""
    machine.succeed(
        f'systemd-run --unit=capture-{name} --setenv=PATH="$PATH" {ns_prefix(ns)}timeout 10'
        f" tcpdump -i {iface} -n -w {pcap} '{expression}'"
    )


def mesh_point(ns: str | None, iface: str, address: str, freq: int, ip: str) -> None:
    prefix = ns_prefix(ns)
    machine.succeed(
        f"{prefix}ip link set {iface} down",
        f"{prefix}iw dev {iface} set type mp",
        f"{prefix}ip link set {iface} address {address}",
        f"{prefix}ip link set {iface} up",
        # HT, so the peers set up Block Ack sessions as on hardware.
        f"{prefix}iw dev {iface} mesh join skein-open freq {freq} HT20",
        f"{prefix}ip addr add {ip}/24 dev {iface}",
    )


def skein_mesh(ns: str | None, iface: str, address: str, config: str) -> None:
    """Skein's wpa_supplicant with a 04 §4.1 configuration, on the station's 04 §9 MAC."""
    prefix = ns_prefix(ns)
    machine.succeed(f"{prefix}ip link set {iface} down", f"{prefix}ip link set {iface} address {address}")
    machine.succeed(f"{prefix}wpa_supplicant -B -D nl80211 -i {iface} -c {config} -f /tmp/{iface}.log")


def peered(iface: str) -> None:
    machine.wait_until_succeeds(f"grep -q MESH-PEER-CONNECTED /tmp/{iface}.log", timeout=timedelta(seconds=30))


machine.wait_for_unit("multi-user.target")

with subtest("wmediumd is the pinned Mininet-WiFi fork (S1.11 acceptance: wmediumd -h)"):
    version = machine.succeed("wmediumd -V").strip()
    assert version == f"wmediumd v{params['version']} - a wireless medium simulator for mac80211_hwsim", version
    # -h exits 0; -s (the wserver) exists only in the fork.
    assert "start the server on a socket" in machine.succeed("wmediumd -h")

with subtest("the simulator's patched mac80211_hwsim is the one loaded, from updates/ (S2.20)"):
    machine.succeed("modprobe mac80211_hwsim radios=7 channels=1", "iw reg set IT")
    machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=timedelta(seconds=30))
    path = machine.succeed("modinfo -n mac80211_hwsim").strip()
    assert f"/lib/modules/{params['kernel_release']}/updates/" in path, path
    # The kernel taints a module built out of tree with O; the in-tree hwsim never carries it.
    taint = machine.succeed("cat /sys/module/mac80211_hwsim/taint").strip()
    assert "O" in taint, f"loaded hwsim is not the out-of-tree module (taint {taint!r})"
    # The in-tree module stays on disk, shadowed.
    tree = (
        f"/run/booted-system/kernel-modules/lib/modules/{params['kernel_release']}/kernel/drivers/net/wireless/virtual"
    )
    assert machine.succeed(f"find {tree} -name 'mac80211_hwsim.ko*'").strip(), "in-tree module present"
    # B's radio in namespace b, E's two in namespace e.
    machine.succeed("ip netns add b", "ip netns add e")
    for iface, ns in (("wlan1", "b"), ("wlan4", "e"), ("wlan6", "e")):
        phy = machine.succeed(f"cat /sys/class/net/{iface}/phy80211/name").strip()
        machine.succeed(f"iw phy {phy} set netns name {ns}")

with subtest("SNR mode: the wserver socket is created, root only (S1.11 acceptance)"):
    start_wmediumd("snr")
    owner, mode = machine.succeed(f"stat -L -c '%U %a' {SOCKET}").split()
    assert owner == "root" and int(mode, 8) & 0o022 == 0, (owner, mode)

with subtest("D and E start mesh5 (04 §4.1) on the DFS pair 100+104; its 60-s CAC runs meanwhile"):
    skein_mesh(None, "wlan5", D5, params["meshes"]["mesh5"])
    skein_mesh("e", "wlan6", E5, params["meshes"]["mesh5"])
    for iface in ("wlan5", "wlan6"):
        machine.wait_until_succeeds(
            f"grep -q 'DFS-CAC-START freq=5500' /tmp/{iface}.log", timeout=timedelta(seconds=30)
        )

with subtest("A and B peer on channel 11 through wmediumd, from two network namespaces"):
    # Test addresses from TEST-NET-1 (RFC 5737).
    mesh_point(None, "wlan0", A, 2462, "192.0.2.1")
    mesh_point("b", "wlan1", B, 2462, "192.0.2.2")
    mesh_point(None, "wlan2", C, 2437, "192.0.2.3")
    link_up()

with subtest("wmediumd reports each frame it queues to the socket of -f, with each rate it tried (ADR-112)"):
    out = guest_files["output"](machine, f"python3 {params['frames']} {FRAMES} 300 10").decode()
    records = [json.loads(line) for line in out.splitlines()]
    # Records for the unit tests, which replay what wmediumd sends (crates/skein-sim/src/testbed/airtime).
    for record in records[:60]:
        machine.log(f"frame record {record['transmitter']} {record['freq']} MHz: {record['raw']}")
    assert len(records) == 300, len(records)
    for record in records:
        assert (record["magic"], record["version"]) == ("SKFR", 2), record
        assert record["header"] == 48 + 8 * len(record["attempts"]) and record["attempts"], record
        assert all(attempt["tries"] >= 1 for attempt in record["attempts"]), record
        # The transmitter is the frame's second address, and the bytes are the frame's first.
        frame = bytes.fromhex(record["prefix"])
        assert frame[10:16].hex(":") == record["transmitter"], record
        assert len(frame) == min(record["length"], 512), record
    # A and B's mesh; D's and E's mesh5 too when the records last past the end of its CAC.
    by_transmitter = {record["transmitter"] for record in records}
    assert {A, B} <= by_transmitter, by_transmitter
    # Beacons go once at a legacy rate: wmediumd's TXTIME is the standard's, without the FCS hwsim's frame lacks.
    beacons = [record for record in records if record["prefix"].startswith("80")]
    assert beacons, records
    for beacon in beacons:
        [attempt] = beacon["attempts"]
        assert attempt["tries"] == 1 and attempt["flags"] & 0b1_0000_1000 == 0, beacon
        assert attempt["txtime_us"] == legacy_txtime(attempt["index"], beacon["length"], beacon["freq"]), beacon

with subtest("through wmediumd, rate control keeps learning under a Block Ack session (S2.20)"):
    machine.succeed("ip netns exec b iperf3 -s -D")
    rate_control_learns(10)

with subtest("SNR_UPDATE cuts and restores the link; one update sets both directions"):
    set_snr(A, B, -10)
    link_down()
    # Only B -> A is raised, yet the link works again: the fork writes both directions (08 §2.3).
    set_snr(B, A, 30)
    link_up()

with subtest("ONE_WAY_SNR_UPDATE cuts one direction only (S2.18)"):
    update("snr", ("snr-one-way", A, B, -10), f"Performing one-way SNR update: from={A}, to={B}, snr=-10")
    heard_by_b = data_received("b", "wlan1")
    heard_by_a = data_received(None, "wlan0")
    # Echo requests both ways; neither gets a reply, but B's requests reach A.
    machine.execute("ping -c 3 -W 1 192.0.2.2")
    machine.execute("ip netns exec b ping -c 3 -W 1 192.0.2.1")
    assert data_received("b", "wlan1") == heard_by_b, "B still hears A"
    assert data_received(None, "wlan0") > heard_by_a, "A no longer hears B"
    update("snr", ("snr-one-way", A, B, 30), f"Performing one-way SNR update: from={A}, to={B}, snr=30")
    link_up()

with subtest("no frame crosses a cut link, management frames included (S2.19, #205)"):
    # A -> B cut, B -> A up, as in the measurement of #205: B's path requests (broadcast) reach A, and A answers each
    # with a path reply, a unicast action frame, which B received before S2.19.
    update("snr", ("snr-one-way", A, B, -10), f"Performing one-way SNR update: from={A}, to={B}, snr=-10")
    phy = machine.succeed("ip netns exec b cat /sys/class/net/wlan1/phy80211/name").strip()
    machine.succeed(f"ip netns exec b iw phy {phy} interface add monb type monitor", "ip -n b link set monb up")
    # hwsim0 shows every frame a radio sends, before the medium decides who receives it.
    machine.succeed("ip link set hwsim0 up")
    # Past the frames in flight at the cut.
    machine.sleep(duration=timedelta(seconds=1))
    capture("sent", None, "hwsim0", "/tmp/sent.pcap", f"wlan addr2 {A} and wlan addr1 {B} and type mgt")
    capture("heard", "b", "monb", "/tmp/heard.pcap", f"wlan addr2 {A}")
    machine.execute("ip netns exec b ping -c 8 -W 1 192.0.2.1")
    for unit in ("sent", "heard"):
        machine.wait_until_fails(f"systemctl is-active --quiet capture-{unit}", timeout=timedelta(seconds=30))
    sent = machine.succeed("tcpdump -r /tmp/sent.pcap -n -e 2>/dev/null")
    print(f"A sent B:\n{sent}")
    assert sent.strip(), "A sent B no management frame, so the capture on B shows nothing"
    heard = machine.succeed("tcpdump -r /tmp/heard.pcap -n -e 2>/dev/null")
    assert heard.strip() == "", f"B heard A across the cut link:\n{heard}"
    machine.succeed("ip netns exec b iw dev monb del", "ip link set hwsim0 down")
    update("snr", ("snr-one-way", A, B, 30), f"Performing one-way SNR update: from={A}, to={B}, snr=30")
    link_up()

with subtest("ONE_WAY_GRAY_UPDATE: every try of a unicast data frame lost, broadcasts and management pass (S2.14c)"):
    # ADR-204, both directions: echo requests each way, 40 in 8 s, and A's broadcast echo requests, group-addressed data.
    # Each knows the other's MAC for good: an ARP reply, unicast, would be lost, and with it every echo request. B's
    # mesh path to A is deleted, so B's next echo request sends a path request (broadcast) and A answers it with a path
    # reply, a unicast action frame (#205); A's failed frames bring Block Ack requests, unicast control frames.
    machine.succeed(
        f"ip neigh replace 192.0.2.2 lladdr {B} dev wlan0 nud permanent",
        f"ip -n b neigh replace 192.0.2.1 lladdr {A} dev wlan1 nud permanent",
    )
    set_gray("snr", 1)
    failed = tx_failed()
    phy = machine.succeed("ip netns exec b cat /sys/class/net/wlan1/phy80211/name").strip()
    machine.succeed(f"ip netns exec b iw phy {phy} interface add monb type monitor", "ip -n b link set monb up")
    # Past the frames in flight at the update.
    machine.sleep(duration=timedelta(seconds=1))
    capture("gray", "b", "monb", "/tmp/gray.pcap", f"wlan addr2 {A}")
    for unit, command in (
        ("a-to-b", "ping -i 0.2 -c 40 -W 1 192.0.2.2"),
        ("b-to-a", "ip netns exec b ping -i 0.2 -c 40 -W 1 192.0.2.1"),
        ("broadcast", "ping -b -I wlan0 -c 8 -W 1 192.0.2.255"),
    ):
        # The unit's PATH is the shell's, so `ip netns exec` finds ping.
        machine.succeed(f'systemd-run --unit=gray-{unit} --collect --setenv=PATH="$PATH" {command}')
    # Fails if B has no path to A just then: it is resolving one anyway.
    machine.execute(f"ip netns exec b iw dev wlan1 mpath del {A}")
    # 300 records outlast the echo requests: about 10 s (measured 2026-12-31).
    out = guest_files["output"](machine, f"python3 {params['frames']} {FRAMES} 300 10").decode()
    machine.wait_until_fails("systemctl is-active --quiet capture-gray", timeout=timedelta(seconds=30))
    records = [json.loads(line) for line in out.splitlines()]
    unicast = [r for r in records if r["transmitter"] == A and frame_control(r) == (2, B)]
    tries = [sum(a["tries"] for a in r["attempts"]) for r in unicast]
    print(f"A's unicast data frames to B: {len(unicast)}; tries: {tries}")
    assert unicast, "A sent B no unicast data frame"
    # HWSIM_TX_STAT_ACK: none acknowledged, each tried more than once.
    assert all(r["flags"] & 0b100 == 0 for r in unicast), [r for r in unicast if r["flags"] & 0b100]
    assert all(n > 1 for n in tries), tries
    assert tx_failed() > failed, "A gave up on no frame to B"

    def heard(expression: str) -> int:
        """The frames from A that B heard and expression matches."""
        return len(machine.succeed(f"tcpdump -r /tmp/gray.pcap -n '{expression}' 2>/dev/null").splitlines())

    kinds = {
        "unicast data": f"type data and wlan addr1 {B}",
        "unicast management": f"type mgt and wlan addr1 {B}",
        "unicast control": f"type ctl and wlan addr1 {B}",
        "broadcast data": "type data and wlan addr1 ff:ff:ff:ff:ff:ff",
    }
    counts = {kind: heard(expression) for kind, expression in kinds.items()}
    print(f"B heard from A across the gray link: {counts}")
    assert counts["unicast data"] == 0, counts
    assert all(counts[kind] > 0 for kind in ("unicast management", "unicast control", "broadcast data")), counts
    machine.succeed(
        "ip netns exec b iw dev monb del", "ip neigh del 192.0.2.2 dev wlan0", "ip -n b neigh del 192.0.2.1 dev wlan1"
    )
    set_gray("snr", 0)
    link_up()

with subtest("wserver replies: unknown station, update of another mode"):
    assert wserver("snr", A, UNKNOWN, 30) == "interface-not-found"
    assert wserver("snr-one-way", UNKNOWN, B, 30) == "interface-not-found"
    assert wserver("gray", A, UNKNOWN, 1) == "interface-not-found"
    assert wserver("errprob", A, B, 0.5) == "wrong-mode"

with subtest("frames reach only radios on the same channel"):
    assert B in machine.succeed("iw dev wlan0 station dump")
    assert machine.succeed("iw dev wlan2 station dump").strip() == ""

with subtest("mesh24 (04 §4.1, HT40 on 1+5): at 40 dB rate control reaches HT MCS 14-15 (S2.19)"):
    skein_mesh(None, "wlan3", D24, params["meshes"]["mesh24"])
    skein_mesh("e", "wlan4", E24, params["meshes"]["mesh24"])
    peered("wlan3")
    peered("wlan4")
    # Test addresses from TEST-NET-2 (RFC 5737).
    machine.succeed("ip addr add 198.51.100.1/24 dev wlan3", "ip -n e addr add 198.51.100.2/24 dev wlan4")
    machine.succeed("ip -n e link set lo up", "ip netns exec e iperf3 -s -D")
    link_up("198.51.100.2")
    settles_at_best_rate("mesh24", 40, "wlan3", E24, "198.51.100.2")

with subtest("mesh24: at 14 dB rate control settles at HT MCS 9 or 2 (S2.19)"):
    lower_snr(D24, E24, 14, "198.51.100.2")
    settles_at_best_rate("mesh24", 14, "wlan3", E24, "198.51.100.2")

with subtest("mesh5 (04 §4.1, VHT40 on 100+104): at 40 dB rate control reaches VHT MCS 8-9 on 4 streams (S2.19)"):
    for iface in ("wlan5", "wlan6"):
        machine.wait_until_succeeds(
            f"grep -q 'DFS-CAC-COMPLETED success=1' /tmp/{iface}.log", timeout=timedelta(seconds=120)
        )
        peered(iface)
    # Test addresses from TEST-NET-3 (RFC 5737).
    machine.succeed("ip addr add 203.0.113.1/24 dev wlan5", "ip -n e addr add 203.0.113.2/24 dev wlan6")
    link_up("203.0.113.2")
    settles_at_best_rate("mesh5", 40, "wlan5", E5, "203.0.113.2")

with subtest("mesh5: at 35 dB rate control settles at VHT MCS 6-7 on 4 streams (S2.19)"):
    lower_snr(D5, E5, 35, "203.0.113.2")
    settles_at_best_rate("mesh5", 35, "wlan5", E5, "203.0.113.2")

with subtest("one medium for every station (no medium_array): a busy mesh5 link slows mesh24 (#211)"):
    set_snr(D24, E24, 40)
    set_snr(D5, E5, 40)
    machine.succeed(f"ip netns exec e iperf3 -s -D -p {MESH5_PORT}")
    shared = mesh24_beside_busy_mesh5()
    assert shared[1] > SLOWED * shared[0], shared

with subtest("stopping wmediumd removes the socket and hands the radios to the perfect medium, a busy one too"):
    # mesh5 is busy when wmediumd stops: hwsim frees the frames that wait for its tx status, which would hold their
    # room for good, so mesh5 carries a ping on hwsim's own medium (ADR-139).
    mesh5_rates("legacy-5 6 ht-mcs-5 vht-mcs-5")
    machine.succeed(f"systemd-run --unit=mesh5-stop-load --collect iperf3 -c {MESH5_E} -p {MESH5_PORT} -t 10")
    machine.sleep(2)
    # stop_wmediumd also checks that the medium never fell back while clients came and went.
    stop_wmediumd("snr")
    assert FALLBACK in kernel_log_since("snr")
    machine.succeed(f"ping -c 5 -i 0.2 -W 1 {MESH5_E}")
    machine.wait_until_fails("systemctl is-active --quiet mesh5-stop-load", timeout=timedelta(seconds=30))
    mesh5_rates("")

with subtest("one medium per band (ADR-096): a busy mesh5 link leaves mesh24 as it was (#211)"):
    start_wmediumd("snr-bands")
    bands = mesh24_beside_busy_mesh5()
    stop_wmediumd("snr-bands")
    assert bands[1] < UNCHANGED * bands[0], bands

with subtest("error-probability mode, HT mesh: ERRPROB_UPDATE cuts and restores the link, and so does a gray link"):
    # No rate fails here, so rate control reaches 2-stream MCS 12-15, which the kernel received only once S2.19 gave it a
    # legacy rate it has (#198).
    start_wmediumd("errprob")
    link_up()
    update("errprob", ("errprob", A, B, 1.0), f"Performing ERRPROB update: from={A}, to={B}, errprob=1.000000")
    link_down()
    update("errprob", ("errprob", A, B, 0.0), f"Performing ERRPROB update: from={A}, to={B}, errprob=0.000000")
    link_up()
    # A gray link needs no mode (ADR-204).
    set_gray("errprob", 1)
    link_down()
    set_gray("errprob", 0)
    link_up()
    stop_wmediumd("errprob")

with subtest("path-loss mode: POSITION_UPDATE moves B out of range and back"):
    # With seven stations A and B never heard each other before S2.19: the SNRs at load read an uninitialised station
    # frequency (#209).
    start_wmediumd("path_loss")
    link_up()
    update("path_loss", ("position", B, 100000, 0, 0), f"for={B}, position=100000.000000,0.000000,0.000000")
    link_down()
    update("path_loss", ("position", B, 10, 0, 0), f"for={B}, position=10.000000,0.000000,0.000000")
    link_up()
    stop_wmediumd("path_loss")

with subtest("on hwsim's own medium, rate control keeps learning under a Block Ack session (S2.20)"):
    link_up()
    rate_control_learns(5)
