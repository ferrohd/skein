# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-testbed (S2.02a, S2.02b; ADR-090, ADR-093, ADR-096): skein-sim builds a run's testbed on simhost.

wmediumd runs first, its stations the radios' 04 §9 MACs and one medium per band; a run ends with an error if it stops.

Each node's network namespace `skein-<N>` holds its two hwsim radios, `skein-<N>-mesh24` and `skein-<N>-mesh5`, whose
permanent addresses are the band's 04 §9 MAC, with one channel (no channel contexts) and no interface. A node with an
EUD also holds its EUD port `usb0`, a veth whose other end is `eth0` in the namespace `skein-<N>-eud`, up while the EUD
is attached. One run holds the testbed at a time; its teardown, or its death, leaves no radios, and every run starts
from fresh ones.

params: held (a scenario held until the test stops it), short (one of 5 s), nodes (node ID: attached, detached or
none).
"""

import json
import re
from datetime import timedelta

UNIT = "skein-sim-run"
HELD = params["held"]
SHORT = params["short"]
NODES = {int(node): eud for node, eud in params["nodes"].items()}
# Every wiphy, wherever its namespace: debugfs is not per namespace.
DEBUGFS = "/sys/kernel/debug/ieee80211"
UP = "testbed up"
WMEDIUMD_CONFIG = "/run/wmediumd/wmediumd.cfg"


def mac(node: int, suffix: str) -> str:
    """The 04 §9 MAC of node N: 02:73:00:NN:00:XX."""
    return f"02:73:00:{node:02x}:00:{suffix}"


def skein_names(listing: str) -> set[str]:
    return {name for name in listing.split() if name.startswith("skein-")}


def radios_anywhere() -> set[str]:
    return skein_names(machine.succeed(f"ls {DEBUGFS}"))


def namespaces() -> set[str]:
    return skein_names(machine.succeed("ls /run/netns 2>/dev/null || true"))


def radios_in(ns: str) -> dict[str, tuple[str, int]]:
    """The radios of a namespace (sysfs, as `ip netns exec` mounts it there): name -> (address, wiphy index)."""
    out = machine.succeed(
        f"ip netns exec {ns} sh -c 'for p in /sys/class/ieee80211/*; do "
        'echo "$(basename $p) $(cat $p/macaddress) $(cat $p/index)"; done\''
    )
    radios: dict[str, tuple[str, int]] = {}
    for line in out.splitlines():
        if line.strip() and not line.startswith("*"):
            name, address, index = line.split()
            radios[name] = (address, int(index))
    return radios


def links_in(ns: str) -> dict[str, dict]:
    return {link["ifname"]: link for link in json.loads(machine.succeed(f"ip -n {ns} -j link show"))}


def start(scenario: str) -> None:
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {scenario}")
    # This run's lines alone: the unit's journal also holds the earlier runs'.
    invocation = machine.succeed(f"systemctl show -p InvocationID --value {UNIT}").strip()
    machine.wait_until_succeeds(
        f"journalctl _SYSTEMD_INVOCATION_ID={invocation} -o cat | grep -q '{UP}'", timeout=timedelta(seconds=60)
    )


def medium_running() -> bool:
    status, _ = machine.execute("systemctl is-active --quiet wmediumd")
    return status == 0


def nothing_left() -> None:
    assert radios_anywhere() == set(), radios_anywhere()
    assert namespaces() == set(), namespaces()
    assert skein_names(machine.succeed("ls /sys/class/ieee80211")) == set()
    assert not medium_running(), "wmediumd still runs"
    machine.succeed(f"test ! -e {WMEDIUMD_CONFIG}")


def killed(unit: str) -> None:
    machine.succeed(f"systemctl kill --signal=KILL {unit}")
    machine.wait_until_fails(f"systemctl is-active --quiet {unit}", timeout=timedelta(seconds=30))
    machine.succeed(f"systemctl reset-failed {unit}")


machine.wait_for_unit("multi-user.target")

with subtest("simhost starts with no radios and no namespaces of skein-sim's"):
    nothing_left()

with subtest("a run builds every node's namespace with its two radios, and its EUD port if it has an EUD"):
    start(HELD)
    assert namespaces() == {f"skein-{n}" for n in NODES} | {
        f"skein-{n}-eud" for n, eud in NODES.items() if eud != "none"
    }
    first_indexes: set[int] = set()
    for node, eud in NODES.items():
        ns = f"skein-{node}"
        radios = radios_in(ns)
        assert {name: address for name, (address, _) in radios.items()} == {
            f"{ns}-mesh24": mac(node, "24"),
            f"{ns}-mesh5": mac(node, "05"),
        }, radios
        first_indexes |= {index for _, index in radios.values()}
        for radio in radios:
            # Only a radio without channel contexts (one channel) can simulate radar (08 §2.2).
            machine.succeed(f"test -e {DEBUGFS}/{radio}/hwsim/dfs_simulate_radar")
        links = links_in(ns)
        if eud == "none":
            assert set(links) == {"lo"}, links
            continue
        # No interface on the radios: the node makes its own.
        assert set(links) == {"lo", "usb0"}, links
        assert links["usb0"]["address"] == mac(node, "0e"), links
        assert "UP" not in links["usb0"]["flags"], "the node brings its EUD port up"
        eud_links = links_in(f"{ns}-eud")
        assert set(eud_links) == {"lo", "eth0"}, eud_links
        assert eud_links["eth0"]["address"] == mac(node, "0f"), eud_links
        assert ("UP" in eud_links["eth0"]["flags"]) == (eud == "attached"), (node, eud_links)
    # wmediumd runs with the radios' addresses as stations, node by node, and one medium per band (#211).
    assert medium_running()
    config = machine.succeed(f"cat {WMEDIUMD_CONFIG}")
    stations = [mac(node, band) for node in sorted(NODES) for band in ("24", "05")]
    assert re.findall(r'"([0-9a-f:]{17})"', config) == stations, config
    media = re.search(r"medium_array\s*=\s*\((.*?)\);", config, re.DOTALL)
    assert media is not None, config
    groups = [[int(i) for i in group.split(",")] for group in re.findall(r"\(([^()]*)\)", media.group(1))]
    assert groups == [list(range(0, len(stations), 2)), list(range(1, len(stations), 2))], groups
    wmediumd = machine.succeed("journalctl -u wmediumd -o cat")
    assert f"#_if = {len(stations)}" in wmediumd, wmediumd
    # The radios left simhost's namespace; their interfaces never were in it.
    assert skein_names(machine.succeed("ls /sys/class/ieee80211")) == set()
    root_links = {link["ifname"]: link.get("address", "") for link in json.loads(machine.succeed("ip -j link show"))}
    assert not any(address.startswith("02:73:00:") for address in root_links.values()), root_links

with subtest("one run at a time"):
    refused = machine.fail(f"skein-sim run {SHORT} 2>&1")
    assert "another skein-sim run is active" in refused, refused

with subtest("stopping the run removes its testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "stopped; testbed removed" in journal, journal
    nothing_left()

with subtest("the next run starts from fresh radios"):
    start(HELD)
    second_indexes = {index for node in NODES for _, index in radios_in(f"skein-{node}").values()}
    assert len(second_indexes) == 2 * len(NODES)
    assert first_indexes.isdisjoint(second_indexes), (first_indexes, second_indexes)

with subtest("a killed run leaves no radios; the next run removes the namespaces and stops the wmediumd it left"):
    killed(UNIT)
    # hwsim destroys a radio when the socket that made it closes.
    assert radios_anywhere() == set(), radios_anywhere()
    assert namespaces() != set(), "a killed run cannot remove its namespaces"
    assert medium_running(), "a killed run cannot stop its wmediumd"
    out = machine.succeed(f"skein-sim run {SHORT} 2>&1")
    assert "removing a namespace an earlier run left" in out, out
    assert "stopping the medium an earlier run left" in out, out
    assert "the scenario's duration elapsed; testbed removed" in out, out
    nothing_left()

with subtest("clean removes what a killed run left"):
    start(HELD)
    killed(UNIT)
    left = namespaces()
    out = machine.succeed("skein-sim clean").splitlines()
    assert "stopped wmediumd and removed its configuration" in out, out
    removed = {line.removeprefix("removed network namespace ") for line in out if line.startswith("removed ")}
    assert removed == left, (out, left)
    nothing_left()

with subtest("a run whose wmediumd stops fails at once and removes its testbed"):
    start(HELD)
    killed("wmediumd")
    machine.wait_until_fails(f"systemctl is-active --quiet {UNIT}", timeout=timedelta(seconds=30))
    machine.succeed(f"systemctl is-failed --quiet {UNIT}")
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "wmediumd stopped during the run" in journal, journal
    machine.succeed(f"systemctl reset-failed {UNIT}")
    nothing_left()
