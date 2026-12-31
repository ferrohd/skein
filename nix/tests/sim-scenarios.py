# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check sim-scenarios (S2.14a, S2.14b; 08 §2.5, ADR-187, ADR-195): every scenario of the library loads with the sim
node's own checks (`skein-sim check --node-config`) at its own size and, if it scales, at each of its sizes: 5, 20 and 50
nodes (ADR-091), a chain at 3 to 9 (k = 2 to 8, ADR-195); and stands as its comments say, by the link budget `--links`
prints:
- the grids (cold-start, typical, dense, grid-walk, dfs-radar) are one mesh on `mesh24` at every size;
- the chains (chain-k, chain-k-mesh24) peer on each node's neighbours alone on each band they run, at every size;
- typical's median node has K ≤ 8 on `mesh24` at 20 and 50 nodes, dense's K ≥ 20 at 50 nodes (T11's K, 04 §12: the
  nodes in mutual range, the node itself among them, so K = 8 is 7 peers each);
- the diamonds peer on exactly 1–2, 1–3, 2–4, 3–4 and 4–5 on each band they run; degraded-not-dead's degradation takes
  1–2 out of range on every band, the smallest that does, and marginal-link holds it in range by 1 dB on each band.
Every comparison file (sim/comparisons, ADR-173) compares variants that are scenarios of the library, of the same
sizes, whose nodes stand and move alike at each.

In range: a link whose RSSI is above the band's peering threshold both ways (04 §4.1), the profile's `rssiThresholdDbm`,
as mac80211 compares it: with wpa_supplicant's peering (`user_mpm`), a beacon makes a peer candidate only if
`mesh_rssi_threshold < rx_status->signal` (net/mac80211/mesh.c, `ieee80211_mesh_rx_bcn_presp`). A link at the
threshold keeps a peer it has but never makes one.

usage: sim-scenarios.py SIM NODE_CONFIG, SIM holding scenarios/ and comparisons/
"""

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
# A node's row: its ID, then each band and whether it runs, and last how it moves.
NODE = re.compile(r"^\s+(\d+)\s+.*?\bmesh24 (\w+).*?\bmesh5 (\w+).*\s{2}((?:static|route|random)\b.*)$")

Links = dict[tuple[str, int, int], int | None]


def peers(rssi: int, threshold: int) -> bool:
    """Whether a beacon at this RSSI makes a peer candidate: above the threshold, not at it."""
    return rssi > threshold


class Listing:
    """What `skein-sim check --links` prints of a scenario at a size and a time: each node's running bands, and each
    link's RSSI (None if cut)."""

    def __init__(self, text: str) -> None:
        self.bands: dict[int, set[str]] = {}
        self.moves: dict[int, str] = {}
        self.links: Links = {}
        for line in text.splitlines():
            if node := NODE.match(line):
                ident = int(node.group(1))
                self.bands[ident] = {
                    band for band, state in zip(("mesh24", "mesh5"), node.group(2, 3)) if state == "run"
                }
                self.moves[ident] = node.group(4)
            elif link := LINK.match(line):
                band, a, b, rest = link.group(1), int(link.group(2)), int(link.group(3)), link.group(4)
                snr = SNR.match(rest)
                assert snr or rest.startswith("cut:"), line
                self.links[(band, a, b)] = NOISE_LEVEL_DBM + int(snr.group(1)) if snr else None
        assert self.bands and self.links, text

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


def connected(pairs: set[frozenset[int]], nodes: set[int]) -> bool:
    """Whether the links join every node."""
    reached, frontier = set(), [min(nodes)]
    while frontier:
        node = frontier.pop()
        if node in reached:
            continue
        reached.add(node)
        frontier += [other for pair in pairs if node in pair for other in pair if other not in reached]
    return reached == nodes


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
