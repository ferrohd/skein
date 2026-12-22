# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test wpa-supplicant (S1.10, ADR-084): Skein's wpa_supplicant forms the meshes of 04 §4 on mac80211_hwsim radios
(channels=1, as DFS needs). Node A uses the radios in the root namespace, node B the ones moved into the namespace `b`,
so traffic crosses the simulated air.

A radar on node A's mesh5 radio stays in A's namespace: Skein's cfg80211 shares DFS state only among the wiphys of one
network namespace (ADR-109), so node B neither detects it nor has the channel marked unavailable, while A's other radio
has.

params: version (the pinned wpa_supplicant release); the configurations mesh5, mesh24, obss_mesh and the access points
neighbour_ap, obss_ap (store paths, written by wpa-supplicant.nix).
"""

import re
from datetime import timedelta


def start(ns, iface, config):
    prefix = f"ip netns exec {ns} " if ns else ""
    machine.succeed(f"{prefix}wpa_supplicant -B -dd -D nl80211 -i {iface} -c {config} -f /tmp/{iface}.log")


def info(ns, iface):
    prefix = f"ip netns exec {ns} " if ns else ""
    return machine.succeed(f"{prefix}iw dev {iface} info")


def phy_of(ns, iface):
    prefix = f"ip netns exec {ns} " if ns else ""
    return machine.succeed(f"{prefix}cat /sys/class/net/{iface}/phy80211/name").strip()


def dfs_state(ns, phy, mhz):
    """The DFS state of the channel at `mhz` on a wiphy, as `iw phy … channels` gives it: usable, available, …"""
    prefix = f"ip netns exec {ns} " if ns else ""
    channels = machine.succeed(f"{prefix}iw phy {phy} channels")
    block = channels.split(f"* {mhz} MHz", 1)[1].split("* ", 1)[0]
    state = re.search(r"DFS state: (\w+)", block)
    assert state, block
    return state.group(1)


machine.wait_for_unit("multi-user.target")

with subtest("Skein's wpa_supplicant is the pinned release"):
    assert machine.succeed("wpa_supplicant -v").splitlines()[0] == f"wpa_supplicant v{params['version']}"

with subtest("hwsim radios with DFS support, two in namespace b"):
    machine.succeed("modprobe mac80211_hwsim radios=7 channels=1", "iw reg set IT", "ip netns add b")
    machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=timedelta(seconds=30))
    # wlan1 (mesh5) and wlan3 (mesh24) belong to node B.
    for iface in ("wlan1", "wlan3"):
        phy = machine.succeed(f"cat /sys/class/net/{iface}/phy80211/name").strip()
        machine.succeed(f"iw phy {phy} set netns name b")

# nixpkgs' unprivileged-daemon patch puts wpa_cli's client socket in /run/wpa_supplicant/client
# (created by NixOS's wireless service, which Skein does not use) and changes wpa_cli's default
# control directory, so both are given here.
machine.succeed("mkdir -p /run/wpa_supplicant/client")


def cli(iface):
    return f"wpa_cli -p /run/wpa_supplicant -i {iface}"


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
