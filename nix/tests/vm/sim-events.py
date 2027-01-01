# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-events (S2.09a, S2.13d, S2.14f; 08 §2.4, §4, ADR-107, ADR-134, ADR-204): skein-sim plays a scenario's
events on the testbed, each at its time from the run's t = 0, and logs each once done.

Node 1 (a gateway with an EUD) and node 4 (with one) stand 100 m apart. Each event is checked by what it does, once
skein-sim has logged it, and before the next one changes it:
- link_degrade at 20 s: both directions of 1–4 on mesh24 lose its 10 dB;
- link_restore and jam_band at 30 s: 1–4 is back, and a jammer at -81 dBm near node 1 lowers the links into node 1 on
  mesh24 only, until it ends at 45 s;
- eud_detach at 50 s and eud_attach at 60 s: node 1's EUD port loses its carrier and gets it back;
- uplink_unreachable, uplink_down, uplink_up at 65-67 s: logged as placeholders until S6.01;
- link_cut at 75 s and link_restore at 90 s: node 1 no longer reaches node 4, then does again;
- radar at 105 s, after mesh5's CAC: node 4's wpa_supplicant detects radar on its mesh5 channel; node 1, which shares
  no DFS state with it (ADR-109), neither detects it nor has the channel marked unavailable;
- link_gray at 125 s and link_restore at 150 s: node 1 no longer reaches node 4 and gives up on its frames to it, while
  the stations, batman-adv's neighbour and route, and node 4's EUD's broadcasts stay; then it reaches it again.
A station's signal is the SNR skein-sim sets plus wmediumd's noise level, -91 dBm (ADR-101): the SNRs are those of
`skein-sim check --links --at`, which applies the events in force then.

The run's directory shows the same (ADR-111): events.csv holds each event as played, and the metrics hold the stations'
signals through the degradation and the jammer, node 4 unheard at node 1 through the cut, node 4's mesh5 on another
channel after the radar, and through the gray link node 4 heard and routed to, and its EUD's broadcasts received.
Stopped, the run judges its asserts (ADR-134), each value as this script works it out from the files: the radar's
Channel Move Time, the pair before it, mesh5 on its channel, one peer each; the one built to fail, node 4 back on
5660 MHz after the radar, makes skein-sim exit 1.

params: scenario (the run, held until the test stops it), nodeConfig (the node system's /etc/skein, for check),
guest_files (guest_files.py, which reads a file or a long output whole).
"""

import math
import re
import runpy
import shlex
from collections.abc import Callable
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-events"
# The radar, and the asserts' windows (sim-events.nix): the pair from the end of the CAC, peers once mesh24 runs.
RADAR = 105.0
PAIR_FROM = 60.0
PEERS_FROM = 10.0
# Exit statuses (ADR-127): an assert did not hold.
BROKEN = 1
NODES = (1, 4)
# wmediumd's NOISE_LEVEL (wmediumd.h): a frame's signal is its link's SNR plus it.
NOISE_LEVEL_DBM = -91
# Node 4's br0 address (04 §9).
NODE_4 = "10.73.4.1"
# The gray link (sim-events.nix): from its event to its restore.
GRAY, GRAY_RESTORED = 125.0, 150.0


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


def tx_failed(node: int, other: int) -> int:
    """The frames `node` gave up sending to `other`, both bands: mac80211's count of those never acknowledged."""
    total = 0
    for band, suffix in (("mesh24", "24"), ("mesh5", "05")):
        found = re.search(r"tx failed:\s+(\d+)", maybe_inside(node, f"iw dev {band} station get {mac(other, suffix)}"))
        total += int(found.group(1)) if found else 0
    return total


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


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def carrier(node: int) -> str:
    """The carrier of a node's EUD port: "1", "0", or nothing when it cannot be read."""
    return maybe_inside(node, "cat /sys/class/net/usb0/carrier").strip()


machine.wait_for_unit("multi-user.target")

with subtest("a run with events starts, and both nodes peer on mesh24 at the budget's signal"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    plain = {(1, 4): snr("mesh24", 1, 4, 0), (4, 1): snr("mesh24", 4, 1, 0)}
    wait_for(signals(plain), timeout=timedelta(seconds=19))
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"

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
    # Read whole (guest_files.py): with a piece dropped, 5660 MHz's line could run into another channel's DFS state.
    channels = guest_files["output"](machine, "ip netns exec skein-1 iw phy skein-1-mesh5 channels").decode()
    assert re.search(r"\* 5660 MHz [^*]*DFS state: available", channels), channels
    machine.log(state())

with subtest(
    "link_gray at 125 s: unicast to node 4 fails, its station, neighbour, route and broadcasts stay; then back"
):
    wait_for(lambda: succeeds_inside(1, f"ping -c 1 -W 1 {NODE_4}"), timeout=timedelta(seconds=20))
    failed = tx_failed(1, 4)
    logged(r": event t_s=125\.0 .*kind=link_gray .*on both bands .*links=4")
    # Not one reply in three: every try of the echo requests and replies lost, never acknowledged (ADR-204).
    wait_for(lambda: not succeeds_inside(1, f"ping -c 3 -W 1 {NODE_4}"), timeout=timedelta(seconds=10))
    assert tx_failed(1, 4) > failed, (failed, tx_failed(1, 4))
    # Both stations stay peers: the beacons and broadcasts keep them active.
    assert peer_signal(1, "mesh24", 4) is not None and peer_signal(4, "mesh24", 1) is not None, state()
    logged(r": event t_s=150\.0 .*kind=link_restore .*on both bands .*links=4")
    wait_for(lambda: succeeds_inside(1, f"ping -c 1 -W 1 {NODE_4}"), timeout=timedelta(seconds=30))

    # Through the gray link, a second after it came, to a second before its restore: batman-adv hears node 4 (its ELP
    # broadcasts), keeps its route to it direct, and node 1's EUD gets node 4's EUD's broadcasts.
    def inside(r: dict[str, str]) -> bool:
        return GRAY + 1 <= float(r["t_s"]) < GRAY_RESTORED - 1

    last_seen = [
        int(r["last_seen_ms"])
        for r in rows(f"{run}/metrics/neighbours.csv")
        if (r["node"], r["neighbour_node"], r["band"]) == ("1", "4", "mesh24") and inside(r)
    ]
    assert last_seen and max(last_seen) < 3_000, last_seen
    hops = {
        r["next_hop_node"]
        for r in rows(f"{run}/metrics/originators.csv")
        if (r["node"], r["originator_node"]) == ("1", "4") and inside(r)
    }
    assert hops == {"4"}, hops
    plinks = {
        r["plink"]
        for r in rows(f"{run}/metrics/stations.csv")
        if (r["node"], r["station_node"], r["band"]) == ("1", "4", "mesh24") and inside(r)
    }
    assert plinks == {"ESTAB"}, plinks
    flow = rows(f"{run}/flows/gray-broadcast.csv")
    sent = {r["seq"] for r in flow if r["event"] == "sent" and inside(r)}
    got = {r["seq"] for r in flow if r["event"] == "received" and r["receiver"] == "1"}
    assert sent and len(sent & got) >= 0.9 * len(sent), (len(sent), len(sent & got))
    machine.log(
        f"through the gray link: {len(sent & got)} of {len(sent)} broadcasts, node 4 last seen {max(last_seen)} ms"
    )

with subtest("events.csv: a row per event as played, and one for the jammer's end (ADR-111)"):
    played = [
        (r["t_s"], r["kind"], r["node"], r["peer"], r["band"], r["links"], r["note"]) for r in rows(f"{run}/events.csv")
    ]
    assert played == [
        ("20.000000", "link_degrade", "1", "4", "mesh24", "2", ""),
        ("30.000000", "link_restore", "1", "4", "mesh24", "2", ""),
        # The restore set the jammer's links too: link events at one time take effect together (ADR-107).
        ("30.000000", "jam_band", "1", "", "mesh24", "0", ""),
        ("45.000000", "jam_band", "1", "", "mesh24", "1", "end"),
        ("50.000000", "eud_detach", "1", "", "", "", ""),
        ("60.000000", "eud_attach", "1", "", "", "", ""),
        ("65.000000", "uplink_unreachable", "1", "", "", "", "placeholder"),
        ("66.000000", "uplink_down", "1", "", "", "", "placeholder"),
        ("67.000000", "uplink_up", "1", "", "", "", "placeholder"),
        ("75.000000", "link_cut", "1", "4", "", "4", ""),
        ("90.000000", "link_restore", "1", "4", "", "4", ""),
        ("105.000000", "radar", "4", "", "mesh5", "", ""),
        # Each sets the gray flag of the link's four directions (ADR-204).
        ("125.000000", "link_gray", "1", "4", "", "4", ""),
        ("150.000000", "link_restore", "1", "4", "", "4", ""),
    ], played
    assert all(int(r["late_ms"]) < 1000 for r in rows(f"{run}/events.csv")), guest_files["text"](
        machine, f"{run}/events.csv"
    )

with subtest("the metrics: each mesh24 station's signal is the budget's through the degradation and the jammer"):
    station_rows = rows(f"{run}/metrics/stations.csv")

    def signals_between(start: float, end: float) -> dict[tuple[int, int], set[int]]:
        """The signals of each (sender, receiver) on mesh24 in the rows from `start` to `end` s, peers alone."""
        seen: dict[tuple[int, int], set[int]] = {}
        for r in station_rows:
            if r["band"] == "mesh24" and r["plink"] == "ESTAB" and start <= float(r["t_s"]) < end:
                seen.setdefault((int(r["station_node"]), int(r["node"])), set()).add(int(r["signal_dbm"]))
        return seen

    # A second's margin after each change: a station's signal is that of the last frame it sent.
    for (start, end), expected in (((8, 20), plain), ((22, 30), degraded), ((32, 45), jammed), ((47, 50), plain)):
        seen = signals_between(start, end)
        wanted = {link: {snr + NOISE_LEVEL_DBM} for link, snr in expected.items()}
        assert seen == wanted, (start, end, seen, wanted)

with subtest("the metrics: through the cut node 4 goes unheard at node 1, and is heard again after the restore"):

    def unheard(start: float, end: float) -> tuple[list[int], list[int]]:
        """Node 4 at node 1 on mesh24 from `start` to `end` s: batman's last seen, mac80211's inactive time (ms)."""
        last_seen = [
            int(r["last_seen_ms"])
            for r in rows(f"{run}/metrics/neighbours.csv")
            if (r["node"], r["neighbour_node"], r["band"]) == ("1", "4", "mesh24") and start <= float(r["t_s"]) < end
        ]
        inactive = [
            int(r["inactive_ms"])
            for r in station_rows
            if (r["node"], r["station_node"], r["band"]) == ("1", "4", "mesh24") and start <= float(r["t_s"]) < end
        ]
        return last_seen, inactive

    # Cut from 75 s to 90 s: at its end, nothing heard for about 14 s; mesh_max_inactivity (30 s) keeps the station.
    for unheard_for in unheard(88, 90):
        assert unheard_for and min(unheard_for) >= 10_000, unheard(70, 100)
    for heard in unheard(93, 100):
        assert heard and max(heard) < 3_000, unheard(70, 100)

with subtest("the metrics: the radar moves node 4's mesh5 off 5660 MHz"):
    channels = [
        (float(r["t_s"]), int(r["frequency_mhz"]))
        for r in rows(f"{run}/metrics/interfaces.csv")
        if (r["node"], r["band"]) == ("4", "mesh5") and r["frequency_mhz"]
    ]
    assert {mhz for t, mhz in channels if 60 <= t < 105} == {5660}, channels
    after = {mhz for t, mhz in channels if t >= 107}
    assert after and 5660 not in after and all(5170 <= mhz <= 5730 for mhz in after), channels
    machine.log(f"node 4's mesh5 after the radar: {sorted(after)} MHz")

with subtest("stopping the run removes the testbed, and judges its asserts: the one built to fail makes it exit 1"):
    machine.succeed(f"systemctl stop {UNIT}")
    # journald reads the unit's output on its own schedule, so its last lines can reach the journal after the stop
    # returns (#997): wait for the line, and take the asserts' count from the report, whole once skein-sim has exited.
    logged(r"stopped; testbed removed")
    status = machine.succeed(f"systemctl show -p ExecMainStatus --value {UNIT}").strip()
    assert status == str(BROKEN), status
    report = {(r["assert"], r["threshold"]): r for r in rows(f"{run}/report/asserts.csv")}
    machine.log(f"report: {report}")
    assert {key: r["verdict"] for key, r in report.items()} == {
        ("radar-moves", "max <= 10"): "pass",
        ("radar-moves", "count == 1"): "pass",
        ("pair-before-radar", "min == 5660"): "pass",
        ("pair-before-radar", "max == 5660"): "pass",
        ("mesh5-on", "rate == 1"): "pass",
        ("one-peer", "max == 1"): "pass",
        ("still-on-5660", "min == 5660"): "fail",
    }, report
    # "4 of 5 asserts held", as skein-sim prints it: an assert holds if each of its thresholds passes.
    asserts = {name for name, _ in report}
    held = {name for name in asserts if all(r["verdict"] == "pass" for (n, _), r in report.items() if n == name)}
    assert (len(held), len(asserts)) == (4, 5), report

with subtest("each value of the report is the one worked out from the interfaces, stations and events"):
    stopped = float(re.findall(r"^stopped_s = ([\d.]+)$", machine.succeed(f"cat {run}/run.toml"), re.MULTILINE)[0])
    every_dump = [
        (float(r["t_s"]), r["node"], r["band"], int(r["frequency_mhz"]) if r["frequency_mhz"] else None)
        for r in rows(f"{run}/metrics/interfaces.csv")
    ]
    dumps = [dump for dump in every_dump if dump[0] < stopped]
    (radar,) = [float(r["t_s"]) + int(r["late_ms"]) / 1000 for r in rows(f"{run}/events.csv") if r["kind"] == "radar"]
    node_4 = sorted((t, mhz) for t, node, band, mhz in dumps if (node, band) == ("4", "mesh5"))
    before = [mhz for t, mhz in node_4 if t <= radar][-1]
    moved = next(t for t, mhz in node_4 if t > radar and mhz != before) - radar
    assert math.isclose(float(report[("radar-moves", "max <= 10")]["value"]), moved, abs_tol=1e-9), (report, moved)
    pair = [mhz for t, node, band, mhz in dumps if band == "mesh5" and PAIR_FROM <= t < RADAR and mhz]
    assert report[("pair-before-radar", "min == 5660")]["value"] == str(min(pair)), (report, pair)
    on = [mhz is not None for t, node, band, mhz in dumps if band == "mesh5" and PAIR_FROM <= t < RADAR]
    assert report[("mesh5-on", "rate == 1")]["samples"] == str(len(on)) and all(on), (report, on)
    # Each mesh24 dump's established peers: the stations of its node's dump right after it.
    established = [
        (float(r["t_s"]), r["node"])
        for r in rows(f"{run}/metrics/stations.csv")
        if r["band"] == "mesh24" and r["plink"] == "ESTAB"
    ]
    # Each dump's stations are those before its node's next dump, which may come after the stop.
    mesh24 = {node: sorted(t for t, n, band, _ in every_dump if (n, band) == (node, "mesh24")) for node in ("1", "4")}
    peers = []
    for node, times in mesh24.items():
        for t, after in zip(times, [*times[1:], math.inf]):
            if PEERS_FROM <= t < stopped:
                peers.append(sum(1 for at, n in established if n == node and t <= at < after))
    assert report[("one-peer", "max == 1")]["samples"] == str(len(peers)) and max(peers) == 1, (report, peers)
    later = [mhz for t, mhz in node_4 if t >= RADAR + 2 and mhz]
    assert report[("still-on-5660", "min == 5660")]["value"] == str(min(later)), (report, later)
    machine.log(f"channel move {moved:.3f} s, pair {set(pair)}, peers at most {max(peers)}, then on {set(later)} MHz")
