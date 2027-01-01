# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check sim-scenarios (S2.14a, S2.14b, S2.14d, S2.14e, S2.14g; 08 §2.5, ADR-187, ADR-195, ADR-201, ADR-203, ADR-213):
every scenario
of the library loads with the sim node's own checks (`skein-sim check --node-config`) at its own size and, if it
scales, at each of its sizes: 5, 20 and 50 nodes (ADR-091), a chain at 3 to 9 (k = 2 to 8, ADR-195); and stands as its
comments say, by the link budget `--links` prints:
- the grids (cold-start, typical, dense, grid-walk, dfs-radar) are one mesh on `mesh24` at every size;
- the chains (chain-k, chain-k-mesh24) peer on each node's neighbours alone on each band they run, at every size;
- typical's median node has K ≤ 8 on `mesh24` at 20 and 50 nodes, dense's K ≥ 20 at 50 nodes (T11's K, 04 §12: the
  nodes in mutual range, the node itself among them, so K = 8 is 7 peers each);
- the diamonds peer on exactly 1–2, 1–3, 2–4, 3–4 and 4–5 on each band they run; degraded-not-dead's degradation takes
  1–2 out of range on every band, the smallest that does, and marginal-link holds it in range by 1 dB on each band;
  gray-zone's 1–2 is gray both ways on every band it runs, in range, from its link_gray to its restore, for whole
  minutes, at least five, inside the probe's flow, with 30 s of it before and 60 s after (ADR-213);
- node-churn's field has no articulation point on `mesh24` at every size, so one node down leaves one mesh; its
  schedule has one node down at a time; its roles (the members its tables name) are distinct nodes at every size; and
  its quiet node numbers fewer than 64 broadcasts in every uptime, its busy node more than 64 (ADR-201);
- partition-merge's bar is the only link between its bells on each band at every size, each bell a full mesh on each
  band with its relay in range of every member on `mesh24`, the sides apart in the split, and the split longer than
  batman-adv's originator purge (ADR-203).
Every comparison file (sim/comparisons, ADR-173) compares variants that are scenarios of the library, of the same
sizes, whose nodes stand and move alike at each.

In range: a link whose RSSI is above the band's peering threshold both ways (04 §4.1), the profile's `rssiThresholdDbm`,
as mac80211 compares it: with wpa_supplicant's peering (`user_mpm`), a beacon makes a peer candidate only if
`mesh_rssi_threshold < rx_status->signal` (net/mac80211/mesh.c, `ieee80211_mesh_rx_bcn_presp`). A link at the
threshold keeps a peer it has but never makes one.

usage: sim-scenarios.py SIM NODE_CONFIG, SIM holding scenarios/ and comparisons/
"""

import itertools
import json
import re
import statistics
import subprocess
import sys
import tomllib
from collections.abc import Callable
from pathlib import Path

# The library's sizes: a pull request's experiment (5), the nightly's (20, S2.16) and a local run's (50, S2.17).
SIZES = (5, 20, 50)
# A chain's: k = 2 to 8 hops (08 §2.5, ADR-091, ADR-195).
CHAIN_SIZES = tuple(range(3, 10))
# wmediumd's noise level (`NOISE_LEVEL`, wmediumd.h of the pinned fork): the RSSI hwsim reports is the SNR over it in
# whole dB, and that is what `mesh_rssi_threshold` compares (crates/skein-sim-model/src/link/budget.rs, `rssi`).
NOISE_LEVEL_DBM = -91
# The diamond's links (sim/scenarios/degraded-not-dead.toml).
DIAMOND = {frozenset(pair) for pair in ((1, 2), (1, 3), (2, 4), (3, 4), (4, 5))}
# A link `--links` prints: its band, ends, then its power and SNR, or that it is cut.
LINK = re.compile(r"^\s+(mesh24|mesh5)\s+(\d+) -> (\d+)\s+(.*)$")
SNR = re.compile(r"^-?[\d.]+ dBm\s+(-?\d+) dB")
# A member a table names, and its node in the run: `check`'s `targets:` (ADR-195).
TARGET = re.compile(r"^  (\S+ (?:member|drawn) \S+): node (\d+)$", re.MULTILINE)
# A node's row: its ID, what it is (`node`, a `[[nodes]]` entry, or a group's member: `west #0`, `group 1 #0`), then
# each band and whether it runs, and last how it moves.
NODE = re.compile(
    r"^\s+(?P<id>\d+)\s+(?:node|(?P<group>.+?) #\d+)\s+.*?\bmesh24 (?P<mesh24>\w+).*?\bmesh5 (?P<mesh5>\w+).*\s{2}"
    r"(?P<moves>(?:static|route|random)\b.*)$"
)

Links = dict[tuple[str, int, int], int | None]


def peers(rssi: int, threshold: int) -> bool:
    """Whether a beacon at this RSSI makes a peer candidate: above the threshold, not at it."""
    return rssi > threshold


class Listing:
    """What `skein-sim check --links` prints of a scenario at a size and a time: each node's running bands, its group
    (None for a `[[nodes]]` entry), and each link's RSSI (None if cut)."""

    def __init__(self, text: str) -> None:
        self.bands: dict[int, set[str]] = {}
        self.groups: dict[int, str | None] = {}
        self.moves: dict[int, str] = {}
        self.links: Links = {}
        # The gray directions (ADR-204): `check` prints their budget, then `(gray` before what else acts on them.
        self.gray: set[tuple[str, int, int]] = set()
        for line in text.splitlines():
            if node := NODE.match(line):
                ident = int(node["id"])
                self.bands[ident] = {band for band in ("mesh24", "mesh5") if node[band] == "run"}
                self.groups[ident] = node["group"]
                self.moves[ident] = node["moves"]
            elif link := LINK.match(line):
                band, a, b, rest = link.group(1), int(link.group(2)), int(link.group(3)), link.group(4)
                snr = SNR.match(rest)
                assert snr or rest.startswith("cut:"), line
                self.links[(band, a, b)] = NOISE_LEVEL_DBM + int(snr.group(1)) if snr else None
                if "  (gray" in rest:
                    self.gray.add((band, a, b))
        assert self.bands and self.links, text
        self.targets = dict(TARGET.findall(text))

    def rssi(self, band: str, a: int, b: int) -> int | None:
        return self.links.get((band, a, b))

    def in_range(self, band: str, threshold: int) -> set[frozenset[int]]:
        """The links of a band above the threshold both ways."""
        pairs = set()
        for (on, a, b), rssi in self.links.items():
            back = self.links.get((on, b, a))
            if on == band and a < b and rssi is not None and back is not None and peers(min(rssi, back), threshold):
                pairs.add(frozenset((a, b)))
        return pairs


def listing(path: Path, config: Path, size: int | None, at: int = 0) -> Listing:
    command = ["skein-sim", "check", str(path), "--node-config", str(config), "--links", "--at", str(at)]
    if size is not None:
        command += ["--nodes", str(size)]
    done = subprocess.run(command, capture_output=True, text=True, check=False)
    assert done.returncode == 0, (path.name, size, done.stderr)
    return Listing(done.stdout)


def component(pairs: set[frozenset[int]], start: int) -> set[int]:
    """The nodes the links join to `start`, itself included."""
    reached, frontier = set(), [start]
    while frontier:
        node = frontier.pop()
        if node in reached:
            continue
        reached.add(node)
        frontier += [other for pair in pairs if node in pair for other in pair if other not in reached]
    return reached


def connected(pairs: set[frozenset[int]], nodes: set[int]) -> bool:
    """Whether the links join every node."""
    return component(pairs, min(nodes)) == nodes


def median_k(pairs: set[frozenset[int]], nodes: set[int]) -> float:
    """The median node's K: itself and the others in range."""
    return statistics.median(1 + sum(node in pair for pair in pairs) for node in nodes)


def degradation_time(scenario: dict) -> int:
    """When the scenario's first link_degrade starts."""
    return min(event["at_s"] for event in scenario["events"] if event["kind"] == "link_degrade")


Pin = Callable[[Path, dict, Path, dict[str, int]], None]


def sizes_of(path: Path) -> tuple[int, ...]:
    """The sizes a scalable scenario runs at."""
    return SIZES_OF.get(path.stem, SIZES)


def one_mesh(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    for size in sizes_of(path):
        seen = listing(path, config, size)
        pairs = seen.in_range("mesh24", thresholds["mesh24"])
        assert connected(pairs, set(seen.bands)), (path.name, size, "not one mesh on mesh24")


def k_at_most(k: int, sizes: tuple[int, ...]) -> Pin:
    def pin(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
        for size in sizes:
            seen = listing(path, config, size)
            median = median_k(seen.in_range("mesh24", thresholds["mesh24"]), set(seen.bands))
            assert median <= k, (path.name, size, f"median K {median} on mesh24, above {k}")
            print(f"{path.name} at {size} nodes: median K {median} on mesh24")

    return pin


def k_at_least(k: int, sizes: tuple[int, ...]) -> Pin:
    def pin(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
        for size in sizes:
            seen = listing(path, config, size)
            median = median_k(seen.in_range("mesh24", thresholds["mesh24"]), set(seen.bands))
            assert median >= k, (path.name, size, f"median K {median} on mesh24, below {k}")
            print(f"{path.name} at {size} nodes: median K {median} on mesh24")

    return pin


def no_cut_vertex(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """One node down leaves one mesh on `mesh24`, at every size: no node's loss splits the rest."""
    for size in sizes_of(path):
        seen = listing(path, config, size)
        nodes = set(seen.bands)
        pairs = seen.in_range("mesh24", thresholds["mesh24"])
        cuts = [v for v in sorted(nodes) if not connected({p for p in pairs if v not in p}, nodes - {v})]
        assert not cuts, (path.name, size, "articulation points", cuts)


def target_key(target: object) -> str:
    """A node a table names, as text: a node ID, `{ group, member }` and `{ group, drawn }` as `check` prints them, or
    every member of a group, `{ group }`."""
    if not isinstance(target, dict):
        return str(target)
    for which in ("member", "drawn"):
        if which in target:
            return f"{target['group']} {which} {target[which]}"
    return f"{target['group']} every"


# How long a restarted node is out: until its first neighbour, about 8 s after the event (2.4 s of reboot, PR #543;
# the first neighbour 5.1–5.6 s after it is on, #420).
OUT_S = 8.0


def one_down_at_a_time(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """No two nodes out at once: a crash or a shutdown until its node is up again and has a neighbour, a reboot until
    it has a neighbour again (OUT_S)."""
    outs = []
    down: dict[str, float] = {}
    for event in sorted(scenario["events"], key=lambda e: e["at_s"]):
        if "node" not in event:
            continue
        node, at = target_key(event["node"]), float(event["at_s"])
        match event["kind"]:
            case "crash" | "node_down":
                down[node] = at
            case "node_up":
                outs.append((down.pop(node), at + OUT_S, node))
            case "reboot":
                outs.append((at, at + OUT_S, node))
    outs += [(start, float(scenario["duration_s"]), node) for node, start in down.items()]
    outs.sort()
    for (_, end, node), (start, _, other) in itertools.pairwise(outs):
        assert start >= end or node == other, (path.name, "two nodes out at once", node, other, start)


def roles_apart(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """The members the tables name are distinct nodes at every size."""
    for size in sizes_of(path):
        targets = listing(path, config, size).targets
        nodes = list(targets.values())
        assert len(set(nodes)) == len(nodes), (path.name, size, "roles on one node", targets)


# Bridge loop avoidance's hold of a restarted node's broadcasts: 31 s from its new `bat0` (#420), which comes about
# 2.4 s after the reboot starts (PR #543). Its announcer numbers 2 gratuitous ARPs per instance (#420).
HOLD_S = 33.4
ANNOUNCER_ARPS = 2
# batman-adv's broadcast window (`BATADV_BCAST_MAX_AGE`, main.h): a peer drops a new instance's numbers its window
# still holds from the old one (#420's case A).
WINDOW = 64


def quiet_and_busy(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """Between two reboots, every rebooting node but the busy one numbers fewer than WINDOW broadcasts, and the busy
    one, the sender of the flow `busy`, more: a quiet node's peers drop the next instance's, a busy node's reset."""
    rates: dict[str, list[float]] = {}
    for flow in scenario["traffic"]:
        if flow["kind"] == "broadcast":
            for sender in flow["from"]:
                rates.setdefault(target_key(sender), []).append(float(flow["every_s"]))
    every = rates.pop(target_key({"group": scenario["groups"][0]["name"]}))
    (busy,) = [target_key(sender) for f in scenario["traffic"] if f.get("name") == "busy" for sender in f["from"]]
    reboots: dict[str, list[float]] = {}
    for event in scenario["events"]:
        if event["kind"] == "reboot":
            reboots.setdefault(target_key(event["node"]), []).append(float(event["at_s"]))
    for node, times in reboots.items():
        periods = every + rates.get(node, [])
        uptimes = [b - a - HOLD_S for a, b in zip(sorted(times), sorted(times)[1:])]
        numbered = [sum(int(up // period) for period in periods) + ANNOUNCER_ARPS for up in uptimes]
        if node == busy:
            assert min(numbered) > WINDOW, (path.name, node, "a busy node numbers too few", numbered)
        else:
            assert max(numbered) < WINDOW, (path.name, node, "a quiet node numbers too many", numbered)


def split_of(scenario: dict) -> tuple[frozenset[int], float, float]:
    """A barbell's bar, the link its split cuts, and when the split starts and ends: its link_cut and link_restore."""
    (cut,) = [event for event in scenario["events"] if event["kind"] == "link_cut"]
    (restore,) = [event for event in scenario["events"] if event["kind"] == "link_restore"]
    assert set(cut["nodes"]) == set(restore["nodes"]) and "band" not in cut, (cut, restore)
    return frozenset(cut["nodes"]), float(cut["at_s"]), float(restore["at_s"])


def barbell(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """At every size, two bells joined by the bar alone: on each band the bar's link is in range and the only link
    between its sides, a relay and the whole of one group each; each bell is a full mesh on each band, with its relay in
    range of every member on `mesh24`; and in the split the sides are apart on each band."""
    bar, cut, restore = split_of(scenario)
    for size in sizes_of(path):
        seen = listing(path, config, size)
        mesh24 = seen.in_range("mesh24", thresholds["mesh24"])
        relays = sorted(bar)
        sides = [component(mesh24 - {bar}, relay) for relay in relays]
        assert sides[0].isdisjoint(sides[1]), (path.name, size, "the sides joined on mesh24 besides the bar", sides)
        assert sides[0] | sides[1] == set(seen.bands), (path.name, size, "nodes on neither side", sides)
        bells = {}
        for relay, side in zip(relays, sides, strict=True):
            (group,) = {seen.groups[node] for node in side - {relay}}
            bells[relay] = {node for node, of in seen.groups.items() if of == group}
            assert group is not None and side - {relay} == bells[relay], (path.name, size, "a side not one bell", side)
            out = sorted(node for node in bells[relay] if frozenset((relay, node)) not in mesh24)
            assert not out, (path.name, size, "members out of their relay's range on mesh24", relay, out)
        split = listing(path, config, size, at=int((cut + restore) / 2))
        for band in sorted(set.union(*seen.bands.values())):
            pairs = seen.in_range(band, thresholds[band])
            crossing = {pair for pair in pairs if len(pair & sides[0]) == 1}
            assert crossing == {bar}, (path.name, size, band, "links between the sides", crossing)
            for bell in bells.values():
                missing = [pair for pair in itertools.combinations(sorted(bell), 2) if frozenset(pair) not in pairs]
                assert not missing, (path.name, size, band, "a bell that is not a full mesh", missing)
            joined = {pair for pair in split.in_range(band, thresholds[band]) if len(pair & sides[0]) == 1}
            assert not joined, (path.name, size, band, "the sides joined in the split", joined)


# batman-adv frees an originator it has not heard for 2 × `BATADV_PURGE_TIMEOUT` (200 s, main.h), in a purge that runs
# every `BATADV_ORIG_WORK_PERIOD` (1 s, originator.c): by 401 s after its last OGM.
ORIGINATOR_PURGE_S = 401


def split_past_purge(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """The split outlasts the originator purge, so the merge finds the far side anew."""
    _, cut, restore = split_of(scenario)
    assert restore - cut > ORIGINATOR_PURGE_S, (path.name, "a split within the originator purge", cut, restore)


def chain(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """Each node peers with its chain neighbours alone, on each band it runs: nodes 1 to N in the chain's order."""
    for size in sizes_of(path):
        seen = listing(path, config, size)
        assert set(seen.bands) == set(range(1, size + 1)), (path.name, size, sorted(seen.bands))
        neighbours = {frozenset((n, n + 1)) for n in range(1, size)}
        for band in sorted(set.union(*seen.bands.values())):
            pairs = seen.in_range(band, thresholds[band])
            assert pairs == neighbours, (path.name, size, band, sorted(map(sorted, pairs - neighbours)))


def diamond(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    seen = listing(path, config, None)
    for band in sorted(set.union(*seen.bands.values())):
        pairs = seen.in_range(band, thresholds[band])
        assert pairs == DIAMOND, (path.name, band, sorted(map(sorted, pairs)))


def degraded_just_out(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """1–2 out of range on every band once degraded, and 1 dB less would leave it in range on one: the smallest
    attenuation."""
    seen = listing(path, config, None, degradation_time(scenario))
    rssi = {band: seen.rssi(band, 1, 2) for band in set.union(*seen.bands.values())}
    assert not any(peers(rssi[band], thresholds[band]) for band in rssi), (path.name, "still in range", rssi)
    assert any(peers(rssi[band] + 1, thresholds[band]) for band in rssi), (path.name, "not the smallest", rssi)


def held_just_in_range(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """1–2 held in range on every band, and 1 dB more on any band would take it out: the largest attenuations."""
    seen = listing(path, config, None, degradation_time(scenario))
    rssi = {band: seen.rssi(band, 1, 2) for band in set.union(*seen.bands.values())}
    assert all(peers(rssi[band], thresholds[band]) for band in rssi), (path.name, "out of range", rssi)
    assert not any(peers(rssi[band] - 1, thresholds[band]) for band in rssi), (path.name, "not the largest", rssi)


def gray_window(scenario: dict) -> tuple[dict, int, int]:
    """The scenario's link_gray, when it starts, and when the link_restore of its link ends it."""
    (gray,) = [event for event in scenario["events"] if event["kind"] == "link_gray"]
    (restore,) = [
        event
        for event in scenario["events"]
        if event["kind"] == "link_restore"
        and set(event["nodes"]) == set(gray["nodes"])
        and event["at_s"] > gray["at_s"]
    ]
    return gray, gray["at_s"], restore["at_s"]


# T15's route changes per minute (08 §3): the gray window's whole minutes, at least five.
GRAY_MINUTES = 5
# Seconds of the probe before the gray link turns gray, and after it is restored: its route as it was, and as it comes
# back (ADR-213).
GRAY_BEFORE_S, GRAY_AFTER_S = 30, 60


def gray_link_held(path: Path, scenario: dict, config: Path, thresholds: dict[str, int]) -> None:
    """The diamond's 1–2 turns gray on every band its nodes run, and stays gray both ways, in range, until its restore:
    a gray link keeps its SNR (ADR-204), so only its unicast data is lost; then it is as it was. The window is whole
    minutes, at least five, inside the probe's flow with its margins."""
    gray, start, end = gray_window(scenario)
    assert set(gray["nodes"]) == {1, 2} and "band" not in gray, (path.name, gray)
    minutes, rest = divmod(end - start, 60)
    assert rest == 0 and minutes >= GRAY_MINUTES, (path.name, "not whole minutes, at least five", start, end)
    (probe,) = [flow for flow in scenario["traffic"] if flow["kind"] == "probe"]
    flow_end = probe["start_s"] + probe.get("duration_s", scenario["duration_s"] - probe["start_s"])
    assert probe["start_s"] <= start - GRAY_BEFORE_S and end + GRAY_AFTER_S <= flow_end, (path.name, probe, start, end)
    for at in (start, (start + end) // 2, end - 1):
        seen = listing(path, config, None, at)
        for band in sorted(set.union(*seen.bands.values())):
            for a, b in ((1, 2), (2, 1)):
                rssi = seen.rssi(band, a, b)
                assert rssi is not None and peers(rssi, thresholds[band]), (path.name, at, band, a, b, rssi)
                assert (band, a, b) in seen.gray, (path.name, at, band, a, b, "not gray")
    restored = listing(path, config, None, end)
    assert not restored.gray, (path.name, end, "still gray", restored.gray)


# The scalable scenarios that do not run at SIZES.
SIZES_OF: dict[str, tuple[int, ...]] = {
    "chain-k": CHAIN_SIZES,
    "chain-k-mesh24": CHAIN_SIZES,
}

# Each scenario's pins, by name; every file of the library has an entry, and every entry a file.
PINS: dict[str, list[Pin]] = {
    "chain-k": [chain],
    "chain-k-mesh24": [chain],
    "cold-start": [one_mesh],
    "typical": [one_mesh, k_at_most(8, (20, 50))],
    "dense": [one_mesh, k_at_least(20, (50,))],
    "grid-walk": [one_mesh],
    "dfs-radar": [one_mesh],
    "degraded-not-dead": [diamond, degraded_just_out],
    "degraded-not-dead-mesh24": [diamond, degraded_just_out],
    "marginal-link": [diamond, held_just_in_range],
    "gray-zone": [diamond, gray_link_held],
    "gray-zone-mesh24": [diamond, gray_link_held],
    "node-churn": [one_mesh, no_cut_vertex, one_down_at_a_time, roles_apart, quiet_and_busy],
    "partition-merge": [barbell, split_past_purge],
}


def comparisons(sim: Path, config: Path) -> None:
    """Each comparison file's variants are scenarios of the library, of the same sizes, whose nodes stand and move alike
    at each: the variants of a pair differ in what the comparison is about, not where their nodes are."""
    for path in sorted((sim / "comparisons").glob("*.toml")):
        comparison = tomllib.loads(path.read_text())
        assert comparison["name"] == path.stem, (path.name, comparison["name"])
        variants = [(path.parent / v["scenario"]).resolve() for v in comparison["variants"].values()]
        assert len(variants) >= 2, (path.name, "a comparison has two variants at least")
        for variant in variants:
            assert variant.parent == (sim / "scenarios").resolve() and variant.stem in PINS, (path.name, variant)
        assert len({sizes_of(variant) for variant in variants}) == 1, (path.name, "variants of other sizes")
        for size in sizes_of(variants[0]):
            moves = [listing(variant, config, size).moves for variant in variants]
            assert all(m == moves[0] for m in moves), (path.name, size, "nodes that stand or move apart", moves)
        print(f"{path.name}: compares {', '.join(v.stem for v in variants)}")


def main(sim: Path, config: Path) -> None:
    profiles = json.loads((config / "profiles.json").read_text())
    files = sorted((sim / "scenarios").glob("*.toml"))
    assert sorted(path.stem for path in files) == sorted(PINS), ([path.stem for path in files], sorted(PINS))
    for path in files:
        scenario = tomllib.loads(path.read_text())
        assert scenario["name"] == path.stem, (path.name, scenario["name"])
        # Its own size, and each of its sizes if it scales.
        listing(path, config, None)
        if "node_count" in scenario:
            for size in sizes_of(path):
                listing(path, config, size)
        thresholds = profiles[scenario["settings"]["node"]["profile"]]["mesh"]["rssiThresholdDbm"]
        for pin in PINS[path.stem]:
            pin(path, scenario, config, thresholds)
        print(f"{path.name}: loads and stands as described")
    comparisons(sim, config)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
