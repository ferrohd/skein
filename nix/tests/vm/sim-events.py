# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-events (S2.09a; 08 §2.4, §4, ADR-107): skein-sim plays a scenario's events on the testbed, each at its
time from the run's t = 0, and logs each once done.

Node 1 (a gateway with an EUD) and node 4 stand 100 m apart. Each event is checked by what it does, once skein-sim has
logged it, and before the next one changes it:
- link_degrade at 20 s: both directions of 1–4 on mesh24 lose its 10 dB;
- link_restore and jam_band at 30 s: 1–4 is back, and a jammer at -81 dBm near node 1 lowers the links into node 1 on
  mesh24 only, until it ends at 45 s;
- eud_detach at 50 s and eud_attach at 60 s: node 1's EUD port loses its carrier and gets it back;
- uplink_unreachable, uplink_down, uplink_up at 65-67 s: logged as placeholders until S6.01;
- link_cut at 75 s and link_restore at 90 s: node 1 no longer reaches node 4, then does again;
- radar at 105 s, after mesh5's CAC: node 4's wpa_supplicant detects radar on its mesh5 channel; node 1, which shares
  no DFS state with it (ADR-109), neither detects it nor has the channel marked unavailable.
A station's signal is the SNR skein-sim sets plus wmediumd's noise level, -91 dBm (ADR-101): the SNRs are those of
`skein-sim check --links --at`, which applies the events in force then.

params: scenario (the run, held until the test stops it), nodeConfig (the node system's /etc/skein, for check).
"""

import re
import shlex
from collections.abc import Callable
from datetime import timedelta

UNIT = "skein-sim-run"
NODES = (1, 4)
# wmediumd's NOISE_LEVEL (wmediumd.h): a frame's signal is its link's SNR plus it.
NOISE_LEVEL_DBM = -91
# Node 4's br0 address (04 §9).
NODE_4 = "10.73.4.1"


def mac(node: int, suffix: str) -> str:
    """The 04 §9 MAC of node N: 02:73:00:NN:00:XX."""
    return f"02:73:00:{node:02x}:00:{suffix}"


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def maybe_inside(node: int, command: str) -> str:
    """The output of a command in a node's container, or nothing if it fails."""
    status, out = machine.execute(in_container(node, command))
    return out if status == 0 else ""


def succeeds_inside(node: int, command: str) -> bool:
    status, _ = machine.execute(in_container(node, command))
    return status == 0


def stations(node: int, band: str) -> dict[str, tuple[str, int]]:
    """A node's mesh peers on a band: MAC -> (plink state, signal in dBm)."""
    found: dict[str, tuple[str, int]] = {}
    for block in maybe_inside(node, f"iw dev {band} station dump").split("Station ")[1:]:
        station = block.split()[0]
        plink = re.search(r"mesh plink:\s+(\S+)", block)
        signal = re.search(r"signal:\s+(-?\d+)", block)
        if plink and signal:
            found[station] = (plink.group(1), int(signal.group(1)))
    return found


def peer_signal(node: int, band: str, other: int) -> int | None:
    """The signal of `other` at `node` on a band, if they are peers (ESTAB)."""
    suffix = "24" if band == "mesh24" else "05"
    plink, signal = stations(node, band).get(mac(other, suffix), ("", 0))
    return signal if plink == "ESTAB" else None


def snr(band: str, sender: int, receiver: int, at: int) -> int:
    """The SNR of `sender` -> `receiver` at `at` s, as `skein-sim check --links --at` gives it."""
    out = machine.succeed(
        f"skein-sim check {params['scenario']} --node-config {params['nodeConfig']} --links --at {at}"
    )
    line = re.search(rf"^\s*{band}\s+{sender} -> {receiver}\s+\S+ dBm\s+(-?\d+) dB", out, re.MULTILINE)
    assert line, out
    return int(line.group(1))


def logged(pattern: str) -> None:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=150)
    )


def state() -> str:
    """What every node's mesh looks like, for a wait that times out."""
    commands = (
        "iw dev mesh24 station dump | grep -E 'Station|plink|signal:|inactive'",
        "iw dev mesh5 station dump | grep -E 'Station|plink|signal:|inactive'",
        "iw dev mesh5 info",
        "ip -o link show usb0",
        "journalctl -u skein-static-wpa-mesh5 -o cat | tail -n 20",
    )
    nodes = "\n".join(
        f"--- node {node}: {command}\n{maybe_inside(node, command)}" for node in NODES for command in commands
    )
    return nodes + "\n--- skein-sim\n" + machine.succeed(f"journalctl -u {UNIT} -o cat | grep -E 'event|jammer'")


def wait_for(condition: Callable[[], bool], timeout: timedelta) -> None:
    """Waits until `condition()` holds; on a timeout, logs every node's mesh before failing."""
    try:
        retry(lambda _: condition(), timeout=timeout)
    except Exception:
        machine.log(state())
        raise


def signals(expected: dict[tuple[int, int], int]) -> Callable[[], bool]:
    """Whether each (sender, receiver) on mesh24 shows its expected SNR as signal."""
    return lambda: all(
        peer_signal(receiver, "mesh24", sender) == value + NOISE_LEVEL_DBM
        for (sender, receiver), value in expected.items()
    )


def carrier(node: int) -> str:
    """The carrier of a node's EUD port: "1", "0", or nothing when it cannot be read."""
    return maybe_inside(node, "cat /sys/class/net/usb0/carrier").strip()


machine.wait_for_unit("multi-user.target")

with subtest("a run with events starts, and both nodes peer on mesh24 at the budget's signal"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    plain = {(1, 4): snr("mesh24", 1, 4, 0), (4, 1): snr("mesh24", 4, 1, 0)}
    wait_for(signals(plain), timeout=timedelta(seconds=19))

with subtest("link_degrade at 20 s: both directions of 1–4 on mesh24 lose its 10 dB"):
    degraded = {(1, 4): snr("mesh24", 1, 4, 20), (4, 1): snr("mesh24", 4, 1, 20)}
    assert degraded == {link: value - 10 for link, value in plain.items()}, (degraded, plain)
    logged(r": event .*kind=link_degrade .*links=2")
    wait_for(signals(degraded), timeout=timedelta(seconds=9))

with subtest("jam_band at 30 s: only the links into node 1 lose what the jammer adds to its noise"):
    jammed = {(1, 4): snr("mesh24", 1, 4, 30), (4, 1): snr("mesh24", 4, 1, 30)}
    # -91 dBm ⊕ -81 dBm = -80.59 dBm: 10.41 dB more noise at node 1, none at node 4.
    assert jammed[(1, 4)] == plain[(1, 4)], (jammed, plain)
    assert plain[(4, 1)] - jammed[(4, 1)] in (10, 11), (jammed, plain)
    logged(r": event .*kind=jam_band .*links=")
    wait_for(signals(jammed), timeout=timedelta(seconds=12))

with subtest("the jammer ends at 45 s: the links into node 1 are back"):
    logged(r": jammer ends .*kind=jam_band .*node=1 .*links=1")
    wait_for(signals(plain), timeout=timedelta(seconds=4))

with subtest("eud_detach at 50 s and eud_attach at 60 s: node 1's EUD port loses its carrier and gets it back"):
    assert carrier(1) == "1", state()
    logged(r": event .*kind=eud_detach")
    wait_for(lambda: carrier(1) == "0", timeout=timedelta(seconds=8))
    assert "state DOWN" in machine.succeed("ip -n skein-1-eud -o link show eth0")
    logged(r": event .*kind=eud_attach")
    wait_for(lambda: carrier(1) == "1", timeout=timedelta(seconds=4))

with subtest("the uplink events are logged as placeholders until S6.01"):
    for kind in ("uplink_unreachable", "uplink_down", "uplink_up"):
        logged(rf": event .*kind={kind} .*placeholder=")

with subtest("link_cut at 75 s: node 1 no longer reaches node 4; link_restore at 90 s: it does again"):
    wait_for(lambda: succeeds_inside(1, f"ping -c 1 -W 1 {NODE_4}"), timeout=timedelta(seconds=7))
    logged(r": event .*kind=link_cut .*links=4")
    # Not one reply in three.
    wait_for(lambda: not succeeds_inside(1, f"ping -c 3 -W 1 {NODE_4}"), timeout=timedelta(seconds=10))
    logged(r": event .*kind=link_restore .*on both bands .*links=4")
    wait_for(lambda: succeeds_inside(1, f"ping -c 1 -W 1 {NODE_4}"), timeout=timedelta(seconds=30))

with subtest("radar at 105 s: node 4 detects radar on mesh5's channel, 132 (5660 MHz); node 1 does not"):
    mesh5 = "journalctl -u skein-static-wpa-mesh5 -o cat"
    wait_for(lambda: peer_signal(4, "mesh5", 1) is not None, timeout=timedelta(seconds=30))
    logged(r": event .*kind=radar .*radio=skein-4-mesh5")
    wait_for(lambda: "DFS-RADAR-DETECTED freq=5660" in maybe_inside(4, mesh5), timeout=timedelta(seconds=10))
    # cfg80211 would have told node 1 within milliseconds, had it shared the state. Node 1 may still follow node 4's
    # channel switch over the air, as a mesh peer.
    machine.sleep(5)
    assert "DFS-RADAR-DETECTED" not in maybe_inside(1, mesh5), state()
    channels = machine.succeed("ip netns exec skein-1 iw phy skein-1-mesh5 channels")
    assert re.search(r"\* 5660 MHz [^*]*DFS state: available", channels), channels
    machine.log(state())

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "stopped; testbed removed" in journal, journal
