# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test wmediumd (S1.11, ADR-063, ADR-087): the pinned Mininet-WiFi fork of wmediumd, with Skein's patches, is the
medium of mac80211_hwsim radios (channels=1, as in the simulator, 08 §2.1), and its wserver socket changes a link at
runtime in each of its three modes: SNR_UPDATE and ONE_WAY_SNR_UPDATE (S2.18), ERRPROB_UPDATE and POSITION_UPDATE
(08 §2.3). Nodes A and B form an open 802.11s mesh on channel 1
from two network namespaces, so their frames cross the medium; node C is on channel 6.

params: version (the pinned wmediumd), stations (a, b, c: their interface MACs), configs (snr, errprob, path_loss:
wmediumd configuration files), wserver (the client script, wserver.py).
"""

from datetime import timedelta

A = params["stations"]["a"]
B = params["stations"]["b"]
C = params["stations"]["c"]
# A MAC no station has.
UNKNOWN = "02:73:00:fe:00:24"
SOCKET = "/var/run/wmediumd.sock"
# What mac80211_hwsim logs when wmediumd's registration ends and every radio hears every other.
FALLBACK = "switching to perfect channel medium"


def wserver(*args: object) -> str:
    return machine.succeed(f"python3 {params['wserver']} {' '.join(map(str, args))}").strip()


def update(mode: str, request: tuple[object, ...], logged: str) -> None:
    """Sends a wserver update that must succeed and finds wmediumd's log line for it. The line shows the values wmediumd
    read, so a wrong byte order or encoding is caught even where the link would still go down and up."""
    assert wserver(*request) == "success", request
    machine.wait_until_succeeds(
        f"journalctl -o cat -u wmediumd-{mode} | grep -qF '{logged}'", timeout=timedelta(seconds=30)
    )


def start_wmediumd(mode: str) -> None:
    # A marker in the kernel log, so each mode's checks read only the messages logged since it started.
    machine.succeed(f"echo skein-wmediumd-{mode} > /dev/kmsg")
    machine.succeed(f"systemd-run --unit=wmediumd-{mode} wmediumd -s -l 5 -c {params['configs'][mode]}")
    machine.wait_until_succeeds(f"test -S {SOCKET}", timeout=timedelta(seconds=30))


def kernel_log_since(mode: str) -> str:
    return machine.succeed(f"dmesg | sed -n '/skein-wmediumd-{mode}/,$p'")


def stop_wmediumd(mode: str) -> None:
    # SIGINT is the fork's clean shutdown: it removes the socket (SIGTERM leaves it behind).
    assert FALLBACK not in kernel_log_since(mode), f"the medium fell back while wmediumd ran ({mode})"
    machine.succeed(f"systemctl kill --signal=INT wmediumd-{mode}")
    machine.wait_until_fails(f"systemctl is-active --quiet wmediumd-{mode}", timeout=timedelta(seconds=30))
    machine.succeed(f"test ! -e {SOCKET}")


def link_up() -> None:
    machine.wait_until_succeeds("ping -c 1 -W 1 192.0.2.2", timeout=timedelta(seconds=30))


def link_down() -> None:
    machine.wait_until_fails("ping -c 2 -W 1 192.0.2.2", timeout=timedelta(seconds=30))


def data_received(ns: str | None, iface: str) -> int:
    """The data frames iface has passed up: its only peer is the other mesh point. Management frames don't count
    (wmediumd delivers unicast ones whatever the link's SNR)."""
    prefix = f"ip netns exec {ns} " if ns else ""
    return int(machine.succeed(f"{prefix}cat /sys/class/net/{iface}/statistics/rx_packets"))


def mesh_point(ns: str | None, iface: str, address: str, freq: int, ip: str) -> None:
    prefix = f"ip netns exec {ns} " if ns else ""
    machine.succeed(
        f"{prefix}ip link set {iface} down",
        f"{prefix}iw dev {iface} set type mp",
        f"{prefix}ip link set {iface} address {address}",
        f"{prefix}ip link set {iface} up",
        f"{prefix}iw dev {iface} mesh join skein-test freq {freq}",
        f"{prefix}ip addr add {ip}/24 dev {iface}",
    )


machine.wait_for_unit("multi-user.target")

with subtest("wmediumd is the pinned Mininet-WiFi fork (S1.11 acceptance: wmediumd -h)"):
    version = machine.succeed("wmediumd -V").strip()
    assert version == f"wmediumd v{params['version']} - a wireless medium simulator for mac80211_hwsim", version
    # -h exits 0; -s (the wserver) exists only in the fork.
    assert "start the server on a socket" in machine.succeed("wmediumd -h")

with subtest("SNR mode: the wserver socket is created, root only (S1.11 acceptance)"):
    machine.succeed("modprobe mac80211_hwsim radios=3 channels=1")
    start_wmediumd("snr")
    owner, mode = machine.succeed(f"stat -L -c '%U %a' {SOCKET}").split()
    assert owner == "root" and int(mode, 8) & 0o022 == 0, (owner, mode)

with subtest("A and B peer on channel 1 through wmediumd, from two network namespaces"):
    machine.succeed("ip netns add b")
    phy = machine.succeed("cat /sys/class/net/wlan1/phy80211/name").strip()
    machine.succeed(f"iw phy {phy} set netns name b")
    # Test addresses from TEST-NET-1 (RFC 5737).
    mesh_point(None, "wlan0", A, 2412, "192.0.2.1")
    mesh_point("b", "wlan1", B, 2412, "192.0.2.2")
    mesh_point(None, "wlan2", C, 2437, "192.0.2.3")
    link_up()

with subtest("SNR_UPDATE cuts and restores the link; one update sets both directions"):
    update("snr", ("snr", A, B, -10), f"Performing SNR update: from={A}, to={B}, snr=-10")
    link_down()
    # Only B -> A is raised, yet the link works again: the fork writes both directions (08 §2.3).
    update("snr", ("snr", B, A, 30), f"Performing SNR update: from={B}, to={A}, snr=30")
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

with subtest("wserver replies: unknown station, update of another mode"):
    assert wserver("snr", A, UNKNOWN, 30) == "interface-not-found"
    assert wserver("snr-one-way", UNKNOWN, B, 30) == "interface-not-found"
    assert wserver("errprob", A, B, 0.5) == "wrong-mode"

with subtest("frames reach only radios on the same channel"):
    assert B in machine.succeed("iw dev wlan0 station dump")
    assert machine.succeed("iw dev wlan2 station dump").strip() == ""

with subtest("stopping wmediumd removes the socket and hands the radios to the perfect medium"):
    # stop_wmediumd also checks that the medium never fell back while clients came and went.
    stop_wmediumd("snr")
    assert FALLBACK in kernel_log_since("snr")

with subtest("error-probability mode: ERRPROB_UPDATE cuts and restores the link"):
    start_wmediumd("errprob")
    link_up()
    update("errprob", ("errprob", A, B, 1.0), f"Performing ERRPROB update: from={A}, to={B}, errprob=1.000000")
    link_down()
    update("errprob", ("errprob", A, B, 0.0), f"Performing ERRPROB update: from={A}, to={B}, errprob=0.000000")
    link_up()
    stop_wmediumd("errprob")

with subtest("path-loss mode: POSITION_UPDATE moves B out of range and back"):
    start_wmediumd("path_loss")
    link_up()
    update("path_loss", ("position", B, 100000, 0, 0), f"for={B}, position=100000.000000,0.000000,0.000000")
    link_down()
    update("path_loss", ("position", B, 10, 0, 0), f"for={B}, position=10.000000,0.000000,0.000000")
    link_up()
    stop_wmediumd("path_loss")
