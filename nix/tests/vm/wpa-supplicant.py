# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test wpa-supplicant (S1.10, ADR-084): Skein's wpa_supplicant forms the meshes of 04 §4 on mac80211_hwsim radios
(channels=1, as DFS needs). Node A uses the radios in the root namespace, node B the ones moved into the namespace `b`,
so traffic crosses the simulated air.

A radar on node A's mesh5 radio stays in A's namespace: Skein's cfg80211 shares DFS state only among the wiphys of one
network namespace (ADR-109), so node B neither detects it nor has the channel marked unavailable, while A's other radio
has.

PMF (04 §4.1): Skein's cfg80211 accepts a mesh point's IGTKs (ADR-131), which Linux refuses since 7.3. So each node
holds its own IGTK, for TX, and its peer's, for RX, and B verifies the channel switch announcement that A broadcasts, a
group-addressed robust management frame, by A's IGTK, when A moves its mesh24 (CHAN_SWITCH).

A port ID is only unique within a network namespace: Skein's cfg80211 acts on a released netlink socket only in its own
namespace (ADR-160). So a socket released in B's namespace with the port IDs of A's mesh24 supplicant leaves A's mesh as
it was, where stock cfg80211 takes A's mesh24 out of its mesh.

The skein module's `wpa_supplicant@` units run each band's wpa_supplicant as skein-radiod will (ADR-186), from the
configurations in /run/skein/radiod (ADR-209): started and stopped over D-Bus through skein-systemd, each command within
radiod's command bound (`unit-job`, skein-systemd's example), so one that outlasts it fails the test, and each stop a
clean exit. Their start and stop commands are timed here, RUNS times in each case: a start, a stop while the band is
joined to its peer, and on mesh5 a stop during its CAC. The longest set the bound (ADR-192 item 2, ADR-208, ADR-223):
twice it, rounded up to the next 100 ms. Their control sockets share /run/wpa_supplicant, which a band's stop leaves to
the other band (ADR-209). A slow ExecStop makes systemd kill a stop at TimeoutStopSec: with the units' timeouts as
shipped the stop outlasts the bound and the next stop reads the kill; with the job timeout lifted and a longer bound
unit-job reads it itself, a unit unloaded at once included, as its stop pins the unit; the references it holds are read
while it keeps its connection (`--hold`).

params: version (the pinned wpa_supplicant release); the configurations mesh5, mesh24, obss_mesh, unit_mesh24,
unit_mesh5 and the access points neighbour_ap, obss_ap (store paths, written by wpa-supplicant.nix); radiod_dir
(radiod's runtime directory, skein.wpaSupplicant.configDirectory, which the units read their configurations from);
slow_stop, no_job_timeout and collect_failed (runtime drop-ins: an ExecStop that outlasts TimeoutStopSec, no
JobTimeoutSec, CollectMode=inactive-or-failed); netlink_release (netlink_release.py); guest_files (guest_files.py, which
reads a file or a long output whole).
"""

import re
import runpy
import statistics
from collections.abc import Callable
from datetime import timedelta
from typing import Literal, NamedTuple

guest_files = runpy.run_path(params["guest_files"])

# wpa_supplicant's key ID of a mesh IGTK (`mesh_rsn.c`).
IGTK_INDEX = 4
# BIP-CMAC-128, the group management cipher wpa_supplicant uses by default, as debugfs's `algorithm` writes it: OUI
# 00-0f-ac, type 6 (IEEE 802.11-2020 Table 9-180).
BIP_CMAC_128 = "00-0f-ac:6"
# wpa_supplicant's errors when the kernel refuses to install (NEW_KEY) or to read (GET_KEY) a key.
KEY_REFUSED = ("kernel reports: key setting validation failed", "Failed to get current TX sequence for a key")
# NETLINK_GENERIC (include/uapi/linux/netlink.h), the protocol of nl80211's sockets in /proc/net/netlink.
NETLINK_GENERIC = 16
# How often each of the units' jobs is timed, in each case.
RUNS = 20
# unit-job's exit statuses: of a stop that left a service that did not stop cleanly, and of a job that outlasted its
# bound.
UNCLEAN = 3
TIMED_OUT = 4


class Key(NamedTuple):
    """A key that mac80211 holds on a radio, as its debugfs shows it (`debugfs_key.c`)."""

    path: str
    index: int
    cipher: str
    peer: str | None  # the station of a peer's key; None for the radio's own
    tx_pn: int  # the last PN or IPN sent with it
    rx_pn: int  # the last one received and verified


def start(ns, iface, config):
    prefix = f"ip netns exec {ns} " if ns else ""
    machine.succeed(f"{prefix}wpa_supplicant -B -dd -D nl80211 -i {iface} -c {config} -f /tmp/{iface}.log")


def info(ns, iface):
    prefix = f"ip netns exec {ns} " if ns else ""
    return machine.succeed(f"{prefix}iw dev {iface} info")


def phy_of(ns, iface):
    prefix = f"ip netns exec {ns} " if ns else ""
    return machine.succeed(f"{prefix}cat /sys/class/net/{iface}/phy80211/name").strip()


def address(ns, iface):
    prefix = f"ip netns exec {ns} " if ns else ""
    return machine.succeed(f"{prefix}cat /sys/class/net/{iface}/address").strip()


def keys(ns, iface):
    """The keys mac80211 holds on the radio of an interface (its debugfs, which is not per namespace)."""
    root = f"/sys/kernel/debug/ieee80211/{phy_of(ns, iface)}/keys"
    listing = machine.succeed(
        f"for key in {root}/*; do [ -e $key ] || continue;"
        " echo $key $(cat $key/keyidx $key/algorithm) $(readlink $key/station || echo -)"
        " $(head -n 1 $key/tx_spec) $(head -n 1 $key/rx_spec); done"
    )
    held = []
    for line in listing.splitlines():
        path, index, cipher, station, tx_pn, rx_pn = line.split()
        peer = None if station == "-" else station.rsplit("/", 1)[1]
        held.append(Key(path, int(index), cipher, peer, int(tx_pn, 16), int(rx_pn, 16)))
    return held


def igtk(ns, iface, peer):
    """The IGTK on an interface: the node's own (peer None) or a peer's."""
    return next(key for key in keys(ns, iface) if key.index == IGTK_INDEX and key.peer == peer)


def plinks(ns, iface):
    """The mesh stations of an interface: MAC -> plink state."""
    prefix = f"ip netns exec {ns} " if ns else ""
    found = {}
    station = None
    for line in machine.succeed(f"{prefix}iw dev {iface} station dump").splitlines():
        if match := re.match(r"Station ([0-9a-f:]{17})", line):
            station = match.group(1)
        elif station and (match := re.match(r"\s*mesh plink:\s*(\S+)", line)):
            found[station] = match.group(1)
    return found


def genl_ports(iface):
    """The port IDs of the generic netlink sockets of the wpa_supplicant of an interface in the root namespace: its
    sockets' inodes in the namespace's /proc/net/netlink (columns Eth, Pid and Inode)."""
    pid = machine.succeed(f"pgrep -f -- 'wpa_supplicant .* -i {iface} '").strip()
    inodes = set(re.findall(r"socket:\[(\d+)\]", machine.succeed(f"ls -l /proc/{pid}/fd")))
    ports = []
    for line in machine.succeed("cat /proc/net/netlink").splitlines()[1:]:
        columns = line.split()
        if int(columns[1]) == NETLINK_GENERIC and columns[9] in inodes:
            ports.append(int(columns[2]))
    return ports


def dfs_state(ns, phy, mhz):
    """The DFS state of the channel at `mhz` on a wiphy, as `iw phy … channels` gives it: usable, available, …"""
    prefix = f"ip netns exec {ns} " if ns else ""
    channels = guest_files["output"](machine, f"{prefix}iw phy {phy} channels").decode()
    block = channels.split(f"* {mhz} MHz", 1)[1].split("* ", 1)[0]
    state = re.search(r"DFS state: (\w+)", block)
    assert state, block
    return state.group(1)


machine.wait_for_unit("multi-user.target")

with subtest("Skein's wpa_supplicant is the pinned release"):
    assert machine.succeed("wpa_supplicant -v").splitlines()[0] == f"wpa_supplicant v{params['version']}"

with subtest("hwsim radios with DFS support, two in namespace b, two in namespace c"):
    machine.succeed("modprobe mac80211_hwsim radios=11 channels=1", "iw reg set IT", "ip netns add b", "ip netns add c")
    machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=timedelta(seconds=30))
    # wlan1 (mesh5) and wlan3 (mesh24) belong to node B; wlan9 (mesh24) and wlan10 (mesh5) to the units' peer.
    for ns, iface in (("b", "wlan1"), ("b", "wlan3"), ("c", "wlan9"), ("c", "wlan10")):
        phy = machine.succeed(f"cat /sys/class/net/{iface}/phy80211/name").strip()
        machine.succeed(f"iw phy {phy} set netns name {ns}")

# nixpkgs' unprivileged-daemon patch puts wpa_cli's client socket in /run/wpa_supplicant/client
# (created by NixOS's wireless service, which Skein does not use) and changes wpa_cli's default
# control directory, so both are given here.
machine.succeed("mkdir -p /run/wpa_supplicant/client")


def cli(iface):
    return f"wpa_cli -p /run/wpa_supplicant -i {iface}"


Band = Literal["mesh24", "mesh5"]
Job = Literal["start", "stop"]


class Case(NamedTuple):
    """A case of the units' timed jobs: a job of one band's unit, in one state of the band."""

    name: str
    job: Job
    band: Band


START_MESH24 = Case("start mesh24", "start", "mesh24")
STOP_MESH24_JOINED = Case("stop mesh24, joined", "stop", "mesh24")
START_MESH5_BEFORE_ITS_CAC = Case("start mesh5, before its CAC", "start", "mesh5")
STOP_MESH5_IN_ITS_CAC = Case("stop mesh5, in its CAC", "stop", "mesh5")
START_MESH5_JOINING = Case("start mesh5, joining", "start", "mesh5")
STOP_MESH5_JOINED = Case("stop mesh5, joined", "stop", "mesh5")


def unit_job(job: Job, band: Band) -> timedelta:
    """How long `job` of the band's wpa_supplicant@ unit took, over D-Bus through skein-systemd, from its request to its
    JobRemoved signal, a stop with its read of how the service's run ended (unit-job prints whole microseconds). unit-job
    fails a job that outlasts radiod's command bound, and a stop that leaves the service killed or failed."""
    took = machine.succeed(f"unit-job {job} wpa_supplicant@{band}.service").strip()
    return timedelta(microseconds=int(took))


def peered(band: Band) -> None:
    """Until the band's mesh point has its peer in namespace c: a link in ESTAB."""
    retry(lambda _: "ESTAB" in plinks(None, band).values(), timeout=timedelta(seconds=30))


def cac_starts() -> int:
    """How many CACs the mesh5 unit's wpa_supplicant has started, as its journal says. grep exits with 1 when it counts
    none, and with 2 on an error, which fails the command."""
    return int(
        machine.succeed("journalctl -o cat -u wpa_supplicant@mesh5.service | grep -c DFS-CAC-START || [ $? -eq 1 ]")
    )


def cac_started(before: int) -> None:
    """Until the mesh5 unit's wpa_supplicant has started a CAC since it had started `before`."""
    retry(lambda _: cac_starts() > before, timeout=timedelta(seconds=30))


def p99(durations: list[float]) -> float:
    """The 99th percentile, linearly interpolated between the closest ranks (inclusive): with fewer than 100 durations,
    between the two longest."""
    return statistics.quantiles(durations, n=100, method="inclusive")[98]


with subtest("the wpa_supplicant@ units: each band's interface, configuration and peer"):
    # radiod creates each band's mesh point before it starts the band's unit (ADR-196): here on wlan7's and wlan8's
    # radios, in the root namespace, as the units run there.
    for iface, band in (("wlan7", "mesh24"), ("wlan8", "mesh5")):
        phy = phy_of(None, iface)
        machine.succeed(f"iw dev {iface} del", f"iw phy {phy} interface add {band} type mp")
    # /run/skein is tmpfiles', no unit's (ADR-209).
    assert machine.succeed("stat -c '%F %a %U %G' /run/skein").strip() == "directory 755 root root"
    # radiod's own directory, which its unit's RuntimeDirectory=skein/radiod makes (ADR-209 item 1); that unit comes
    # with S3.04.
    machine.succeed(f"mkdir -m 755 {params['radiod_dir']}")
    for band in ("mesh24", "mesh5"):
        machine.succeed(f"install -m 600 {params[f'unit_{band}']} {params['radiod_dir']}/wpa_supplicant-{band}.conf")
    start("c", "wlan9", params["unit_mesh24"])
    start("c", "wlan10", params["unit_mesh5"])

jobs: dict[Case, list[timedelta]] = {}


def timed(case: Case) -> None:
    jobs.setdefault(case, []).append(unit_job(case.job, case.band))


with subtest("the wpa_supplicant@ units started and stopped over D-Bus through skein-systemd, their jobs timed"):
    # Both bands at once, as radiod runs them, so their waits overlap: mesh24 joins its peer while mesh5 is in its CAC.
    # Each start of mesh5 begins a CAC, as none has completed on 108+112 in the root namespace.
    for _ in range(RUNS):
        before = cac_starts()
        timed(START_MESH24)
        timed(START_MESH5_BEFORE_ITS_CAC)
        peered("mesh24")
        cac_started(before)
        timed(STOP_MESH24_JOINED)
        timed(STOP_MESH5_IN_ITS_CAC)
    # Joined: after one CAC of 60 s (ETSI), the channel stays available (cfg80211's pre-CAC in ETSI), so the starts
    # after it join at once; a CAC on every start would fail `peered`.
    unit_job("start", "mesh5")
    machine.wait_until_succeeds(
        "journalctl -o cat -u wpa_supplicant@mesh5.service | grep -q 'DFS-CAC-COMPLETED success=1'",
        timeout=timedelta(seconds=90),
    )
    peered("mesh5")
    timed(STOP_MESH5_JOINED)
    for _ in range(RUNS - 1):
        timed(START_MESH5_JOINING)
        peered("mesh5")
        timed(STOP_MESH5_JOINED)
    rows = [f"{'job':32} {'runs':>4} {'median':>9} {'p99':>9} {'max':>9}"]
    for case, durations in jobs.items():
        ms = [d / timedelta(milliseconds=1) for d in durations]
        rows.append(f"{case.name:32} {len(ms):4} {statistics.median(ms):9.1f} {p99(ms):9.1f} {max(ms):9.1f}")
    everything = [d / timedelta(milliseconds=1) for durations in jobs.values() for d in durations]
    rows.append(f"{'all':32} {len(everything):4} {'':9} {p99(everything):9.1f} {max(everything):9.1f}")
    print("the wpa_supplicant@ units' jobs, in ms:\n" + "\n".join(rows), flush=True)

with subtest("a band's stop leaves the control socket of the other band's wpa_supplicant (ADR-209)"):
    unit_job("start", "mesh24")
    unit_job("start", "mesh5")
    machine.wait_until_succeeds("test -S /run/wpa_supplicant/mesh5", timeout=timedelta(seconds=30))
    unit_job("stop", "mesh5")
    machine.succeed("test -S /run/wpa_supplicant/mesh24", f"{cli('mesh24')} ping | grep -q PONG")
    machine.fail("test -e /run/wpa_supplicant/mesh5")
    unit_job("stop", "mesh24")
    machine.succeed("test -d /run/wpa_supplicant")
    # The peer goes too, so nodes A and B have the air to themselves.
    machine.succeed("ip netns pids c | xargs -r kill")
    machine.wait_until_succeeds('test -z "$(ip netns pids c)"', timeout=timedelta(seconds=30))


MESH24 = "wpa_supplicant@mesh24.service"
DROP_INS = f"/run/systemd/system/{MESH24}.d"


def drop_ins(*names: str) -> None:
    """mesh24's unit with these runtime drop-ins alone, of slow_stop, no_job_timeout and collect_failed."""
    machine.succeed(f"rm -rf {DROP_INS}", f"mkdir -p {DROP_INS}")
    for name in names:
        machine.succeed(f"install -m 644 {params[name]} {DROP_INS}/{name}.conf")
    machine.succeed("systemctl daemon-reload")


def refs() -> str:
    """The bus clients that hold a reference to mesh24's unit (its Refs property)."""
    return machine.succeed(f"systemctl show -p Refs --value {MESH24}").strip()


def held_stop(within: str, while_connected: Callable[[], None]) -> int:
    """unit-job's exit status from a stop of mesh24's unit with --hold: `while_connected` runs after the stop, while
    unit-job still holds its connection to the bus, and with it its references."""
    machine.succeed("rm -f /tmp/held.*", "mkfifo /tmp/held.stdin")
    machine.succeed(
        f"(unit-job stop {MESH24} {within} --hold < /tmp/held.stdin > /tmp/held.out 2>&1;"
        " echo $? > /tmp/held.status) >/dev/null 2>&1 &"
    )
    # unit-job's stdin stays open as long as this writer lives; `exec`, so the PID recorded is the writer's own.
    machine.succeed("(exec sleep 600 > /tmp/held.stdin 2>/dev/null) & echo $! > /tmp/held.writer")
    machine.wait_until_succeeds("test -s /tmp/held.out", timeout=timedelta(seconds=10))
    while_connected()
    machine.succeed("kill $(cat /tmp/held.writer)")
    machine.wait_until_succeeds("test -s /tmp/held.status", timeout=timedelta(seconds=10))
    return int(machine.succeed("cat /tmp/held.status"))


def no_refs() -> None:
    machine.wait_until_succeeds(f'test -z "$(systemctl show -p Refs --value {MESH24})"', timeout=timedelta(seconds=5))


def held_ref() -> None:
    assert refs() != "", "no reference while unit-job is connected"


with subtest("the client reads a killed stop's result: with no job timeout and a longer bound, UNCLEAN"):
    drop_ins("slow_stop", "no_job_timeout")
    unit_job("start", "mesh24")
    # The stop lasts until systemd kills it at TimeoutStopSec; with the job left to end and a bound past it, unit-job
    # reads the result, `timeout`, and its reference is gone while it is still connected.
    status = held_stop("--within 2s", no_refs)
    assert status == UNCLEAN, machine.succeed("cat /tmp/held.out")
    assert machine.succeed(f"systemctl show -p Result --value {MESH24}").strip() == "timeout"
    machine.succeed(f"systemctl reset-failed {MESH24}")

with subtest("the stop pins the unit: a killed unit unloaded at once still reads as killed"):
    # CollectMode=inactive-or-failed unloads the failed unit as soon as nothing references it: unpinned, the result read
    # after the stop would load it anew and read `success`. Only the exit status is asserted, as the unit is gone after.
    drop_ins("slow_stop", "no_job_timeout", "collect_failed")
    unit_job("start", "mesh24")
    status, output = machine.execute(f"unit-job stop {MESH24} --within 2s 2>&1")
    assert status == UNCLEAN, f"exit status {status}: {output}"

with subtest("the shipped timeouts: a stop systemd kills outlasts radiod's bound, and the next stop reads the kill"):
    # Only ExecStop is slowed: JobTimeoutSec and the command's deadline, both the bound, end the stop before
    # TimeoutStopSec kills the service. unit-job gives up with its reference held until its connection ends.
    drop_ins("slow_stop")
    unit_job("start", "mesh24")
    status = held_stop("", held_ref)
    assert status == TIMED_OUT, machine.succeed("cat /tmp/held.out")
    assert refs() == "", refs()
    machine.wait_until_succeeds(f"systemctl is-failed --quiet {MESH24}", timeout=timedelta(seconds=10))
    assert machine.succeed(f"systemctl show -p Result --value {MESH24}").strip() == "timeout"
    # radiod's next command is the next stop: the unit is failed, the job ends at once, and the result is the kill's.
    status, output = machine.execute(f"unit-job stop {MESH24} 2>&1")
    assert status == UNCLEAN, f"exit status {status}: {output}"
    drop_ins()
    machine.succeed(f"rm -r {DROP_INS}", "systemctl daemon-reload", f"systemctl reset-failed {MESH24}")


with subtest("mesh5 and mesh24 start on both nodes"):
    # nixpkgs' hostapd has no debug-file option (-f): wait for the interface to become an AP.
    machine.succeed(f"hostapd -B {params['neighbour_ap']}")
    machine.wait_until_succeeds("iw dev wlan6 info | grep -q 'type AP'", timeout=timedelta(seconds=30))
    start(None, "wlan0", params["mesh5"])
    start("b", "wlan1", params["mesh5"])
    start(None, "wlan2", params["mesh24"])
    start("b", "wlan3", params["mesh24"])
    for iface in ("wlan2", "wlan3"):
        machine.wait_until_succeeds(f"{cli(iface)} ping | grep -q PONG", timeout=timedelta(seconds=30))
        machine.succeed(f"{cli(iface)} scan")
        machine.wait_until_succeeds(f"{cli(iface)} scan_results | grep -q neighbour", timeout=timedelta(seconds=30))
        machine.succeed(f"{cli(iface)} enable_network 0")

with subtest("mesh24: HE40 on channels 1+5 with noscan despite a neighbour network, SAE peers"):
    for ns, iface in ((None, "wlan2"), ("b", "wlan3")):
        machine.wait_until_succeeds(f"grep -q MESH-PEER-CONNECTED /tmp/{iface}.log", timeout=timedelta(seconds=30))
        dev = info(ns, iface)
        assert "channel 1 (2412 MHz), width: 40 MHz, center1: 2422 MHz" in dev, dev
    machine.succeed(
        "ip addr add 198.51.100.1/24 dev wlan2",
        "ip -n b addr add 198.51.100.2/24 dev wlan3",
        "ip -n b link set lo up",
    )

with subtest("mcast_rate=24 is passed at the mesh join and used on the air"):
    machine.succeed("grep -q 'mcast_rate=24.0' /tmp/wlan2.log")
    machine.succeed("ip link set hwsim0 up")
    machine.succeed(
        "timeout 20 tcpdump -i hwsim0 -e -n -c 1 -w /tmp/bcast.pcap"
        " 'type data and wlan addr1 ff:ff:ff:ff:ff:ff' >/dev/null 2>&1 &"
    )
    machine.sleep(duration=timedelta(seconds=1))
    # The first ping sends an ARP request: a broadcast data frame at the multicast rate.
    machine.wait_until_succeeds("ping -c 1 -W 1 198.51.100.2", timeout=timedelta(seconds=30))
    machine.wait_until_succeeds("test -s /tmp/bcast.pcap", timeout=timedelta(seconds=20))
    frame = machine.succeed("tcpdump -r /tmp/bcast.pcap -e -n 2>/dev/null")
    assert "24.0 Mb/s" in frame, frame

with subtest("mesh5: CAC on the DFS pair 100+104, then SAE peers at 40 MHz"):
    for iface in ("wlan0", "wlan1"):
        machine.wait_until_succeeds(
            f"grep -q 'DFS-CAC-START freq=5500' /tmp/{iface}.log", timeout=timedelta(seconds=30)
        )
    # The CAC lasts 60 s (ETSI, non-weather-radar channel).
    for ns, iface in ((None, "wlan0"), ("b", "wlan1")):
        machine.wait_until_succeeds(
            f"grep -q 'DFS-CAC-COMPLETED success=1' /tmp/{iface}.log", timeout=timedelta(seconds=90)
        )
        machine.wait_until_succeeds(f"grep -q MESH-PEER-CONNECTED /tmp/{iface}.log", timeout=timedelta(seconds=30))
        dev = info(ns, iface)
        assert "channel 100 (5500 MHz), width: 40 MHz, center1: 5510 MHz" in dev, dev
    machine.succeed("ip addr add 192.0.2.1/24 dev wlan0", "ip -n b addr add 192.0.2.2/24 dev wlan1")
    machine.wait_until_succeeds("ping -c 1 -W 1 192.0.2.2", timeout=timedelta(seconds=30))

with subtest("PMF on both meshes: no key refused, each node's own IGTK and its peer's at key index 4"):
    for ns, iface, peer_ns, peer_iface in (
        (None, "wlan2", "b", "wlan3"),
        ("b", "wlan3", None, "wlan2"),
        (None, "wlan0", "b", "wlan1"),
        ("b", "wlan1", None, "wlan0"),
    ):
        # Read whole (guest_files.py): a piece the console dropped could hide a refused key.
        wpa_log = guest_files["text"](machine, f"/tmp/{iface}.log")
        refused = [line for line in wpa_log.splitlines() if any(error in line for error in KEY_REFUSED)]
        held = keys(ns, iface)
        assert not refused, f"{iface}: keys refused:\n" + "\n".join(refused) + f"\nmac80211's keys: {held}"
        # The node's own IGTK, for TX, has no station; its peer's, for RX, is the peer's.
        igtks = {key.peer: key for key in held if key.index == IGTK_INDEX}
        assert set(igtks) == {None, address(peer_ns, peer_iface)}, f"{iface}: IGTKs {igtks}, keys {held}"
        assert all(key.cipher == BIP_CMAC_128 for key in igtks.values()), igtks

with subtest("PMF: B verifies the channel switch announcement that A broadcasts, by A's IGTK"):
    # A moves its mesh24 to channels 9+13 (CHAN_SWITCH, as wpa_supplicant's DFS does after a radar): its announcement
    # is a robust action frame (Spectrum Management) to every peer, so it carries an MMIE made with A's IGTK, and B,
    # which uses MFP with A, accepts it only with a valid MIC and a new IPN; without the IGTKs (stock cfg80211 since
    # 7.3), A sends it unprotected and B drops it. Not the move after A's radar below: in ETSI, hostapd may pick a DFS
    # channel for it at random (`hostapd_dfs_start_channel_switch`, DFS_ANY_CHANNEL), and A then restarts its mesh for
    # a CAC instead, with new keys and no announcement.
    a_mac = address(None, "wlan2")
    a_sent, b_verified = igtk(None, "wlan2", None).tx_pn, igtk("b", "wlan3", a_mac).rx_pn
    machine.succeed(f"{cli('wlan2')} chan_switch 5 2452 sec_channel_offset=1 center_freq1=2462 bandwidth=40 ht he")
    machine.wait_until_succeeds(
        "grep -q 'CTRL-EVENT-CHANNEL-SWITCH freq=2452' /tmp/wlan2.log", timeout=timedelta(seconds=10)
    )
    retry(lambda _: igtk(None, "wlan2", None).tx_pn > a_sent, timeout=timedelta(seconds=10))
    retry(lambda _: igtk("b", "wlan3", a_mac).rx_pn > b_verified, timeout=timedelta(seconds=10))

with subtest("a socket released in B's namespace with the port IDs of A's mesh24 supplicant leaves A's mesh as it was"):
    # A port ID is only unique within a network namespace, and wpa_supplicants in two simulator nodes' containers get
    # the same ones when they get the same PID in the same second (libnl, #563). Skein's cfg80211 acts on a released
    # socket only in its own namespace (ADR-160); stock cfg80211 took A's mesh24 out of its mesh here, without telling
    # A's wpa_supplicant (cfg80211_autodisconnect_wk), and dropped its frame registrations.
    b_mac = address("b", "wlan3")
    assert plinks(None, "wlan2").get(b_mac) == "ESTAB", plinks(None, "wlan2")
    # A mesh point that left its mesh has no channel in `iw dev … info`.
    channel = re.search(r"channel .*", info(None, "wlan2"))
    assert channel, info(None, "wlan2")
    ports = genl_ports("wlan2")
    assert ports, "A's mesh24 wpa_supplicant holds no generic netlink socket"
    machine.succeed(f"ip netns exec b python3 {params['netlink_release']} {' '.join(map(str, ports))}")
    # The disconnection is a work item queued by the release: well within 3 s in the run without the patch.
    machine.sleep(3)
    link = machine.succeed("ip -o link show wlan2")
    assert "LOWER_UP" in link and "NO-CARRIER" not in link, f"ports {ports}: {link}"
    dev = info(None, "wlan2")
    assert channel.group(0) in dev, f"ports {ports}: {dev}"
    assert plinks(None, "wlan2").get(b_mac) == "ESTAB", plinks(None, "wlan2")
    machine.succeed("ping -c 1 -W 1 198.51.100.2")

with subtest("a radar on node A's mesh5 stays in A's namespace: A's other radio has the channel unavailable, B not"):
    # Both CACs completed: each node's wiphys hold the channel available, A's other radio (wlan2's) by sharing.
    a_phy, a_other, b_phy = phy_of(None, "wlan0"), phy_of(None, "wlan2"), phy_of("b", "wlan1")
    assert dfs_state(None, a_other, 5500) == "available", dfs_state(None, a_other, 5500)
    assert dfs_state("b", b_phy, 5500) == "available", dfs_state("b", b_phy, 5500)
    machine.succeed(f"echo 1 > /sys/kernel/debug/ieee80211/{a_phy}/hwsim/dfs_simulate_radar")
    machine.wait_until_succeeds("grep -q 'DFS-RADAR-DETECTED freq=5500' /tmp/wlan0.log", timeout=timedelta(seconds=10))
    # Shared within A's namespace, by a work item that follows the event.
    retry(lambda _: dfs_state(None, a_other, 5500) == "unavailable", timeout=timedelta(seconds=10))
    # Not across namespaces: B does not hear of it. It may still follow A's channel switch over the air, as a mesh peer.
    machine.sleep(5)
    machine.fail("grep -q DFS-RADAR-DETECTED /tmp/wlan1.log")
    assert dfs_state("b", b_phy, 5500) == "available", dfs_state("b", b_phy, 5500)

with subtest("fixed_freq=1 keeps the primary channel despite an access point on the secondary"):
    machine.succeed(f"hostapd -B {params['obss_ap']}")
    machine.wait_until_succeeds("iw dev wlan5 info | grep -q 'type AP'", timeout=timedelta(seconds=30))
    start(None, "wlan4", params["obss_mesh"])
    machine.wait_until_succeeds(f"{cli('wlan4')} ping | grep -q PONG", timeout=timedelta(seconds=30))
    machine.succeed(f"{cli('wlan4')} scan")
    machine.wait_until_succeeds(f"{cli('wlan4')} scan_results | grep -q obss", timeout=timedelta(seconds=30))
    machine.succeed(f"{cli('wlan4')} enable_network 0")
    machine.wait_until_succeeds("grep -q MESH-GROUP-STARTED /tmp/wlan4.log", timeout=timedelta(seconds=30))
    dev = info(None, "wlan4")
    assert "channel 36 (5180 MHz), width: 40 MHz, center1: 5190 MHz" in dev, dev
