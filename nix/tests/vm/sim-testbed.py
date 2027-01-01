# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-testbed (S2.02a-c; ADR-090, ADR-093, ADR-096, ADR-098): skein-sim builds a run's testbed on simhost.

wmediumd runs first, its stations the radios' 04 §9 MACs and one medium per band; a run ends with an error if it stops.

Each node's network namespace `skein-<N>` holds its two hwsim radios, `skein-<N>-mesh24` and `skein-<N>-mesh5`, whose
permanent addresses are the band's 04 §9 MAC, with one channel (no channel contexts) and no interface. A node with an
EUD also holds its EUD port `usb0`, a veth whose other end is `eth0` in the namespace `skein-<N>-eud`, up while the EUD
is attached. Each node's container `skein-<N>` boots the node system in that namespace, with its `node.toml` and the
run's passphrase in `/persist/skein`. One run holds the testbed at a time; its teardown, or its death, leaves no
radios, and every run starts from fresh radios and fresh containers.

params: held (a scenario held until the test stops it), short (one of 5 s), nodes (node ID: attached, detached or
none), guest_files (guest_files.py, which reads a file or a long output whole), journal (journal.py, skein-sim's
journal: a line waited for in the guest, the journal read whole).
"""

import json
import re
import runpy
import shlex
import time
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
# skein-sim's and wmediumd's journals: each line the script needs waited for in the guest, a journal read whole (#999).
Journal = runpy.run_path(params["journal"])["Journal"]
skein_sim = Journal(machine, UNIT, guest_files["output"])
medium = Journal(machine, "wmediumd", guest_files["output"])
HELD = params["held"]
SHORT = params["short"]
NODES = {int(node): eud for node, eud in params["nodes"].items()}
# Every wiphy, wherever its namespace: debugfs is not per namespace.
DEBUGFS = "/sys/kernel/debug/ieee80211"
UP = "testbed up"
WMEDIUMD_CONFIG = "/run/wmediumd/wmediumd.cfg"
# NixOS's container template (nixos-containers.nix) and what its start script makes.
CONTAINER_FILES = (
    "/etc/nixos-containers",
    "/var/lib/nixos-containers",
    "/nix/var/nix/profiles/per-container",
    "/nix/var/nix/gcroots/per-container",
)
PASSPHRASE = "/persist/skein/mesh-passphrase"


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


def start(scenario: str) -> float:
    """Starts a run and waits until its testbed is up, containers booted; returns how long that took."""
    began = time.monotonic()
    # journald drops none of skein-sim's lines (its rate limit is off): the passphrase's absence check relies on it.
    machine.succeed(f"systemd-run --unit={UNIT} -p LogRateLimitIntervalSec=0 skein-sim run {scenario}")
    # This run's lines alone: the unit's journal also holds the earlier runs'.
    skein_sim.wait(UP, invocation=skein_sim.invocation())
    return time.monotonic() - began


def inside(node: int, command: str) -> str:
    """Runs a shell command in a node's container (nsenter into every namespace of its init), with its own tools."""
    script = shlex.quote(f"PATH=/run/current-system/sw/bin; {command}")
    return machine.succeed(f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c {script}")


def containers() -> set[str]:
    """The containers that run: machined's machines, and the template's units that are not stopped."""
    machines = {line.split()[0] for line in machine.succeed("machinectl list --no-legend").splitlines() if line}
    units = {
        unit
        for unit, _load, active, *_ in (
            line.split()
            for line in machine.succeed("systemctl list-units --all --plain --no-legend 'container@*'").splitlines()
            if line
        )
        if active != "inactive"
    }
    return skein_names(" ".join(machines)) | units


def container_files() -> set[str]:
    return {
        f"{d}/{name}" for d in CONTAINER_FILES for name in skein_names(machine.succeed(f"ls {d} 2>/dev/null || true"))
    }


def medium_running() -> bool:
    status, _ = machine.execute("systemctl is-active --quiet wmediumd")
    return status == 0


def nothing_left() -> None:
    assert containers() == set(), containers()
    assert container_files() == set(), container_files()
    # The containers' journals stayed in their roots: no link into simhost's journal.
    assert machine.succeed("find /var/log/journal -type l 2>/dev/null || true") == "", "journal links left"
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
    booted = start(HELD)
    print(f"testbed of {len(NODES)} nodes up, containers booted, in {booted:.1f} s")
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
    config = guest_files["text"](machine, WMEDIUMD_CONFIG)
    stations = [mac(node, band) for node in sorted(NODES) for band in ("24", "05")]
    assert re.findall(r'"([0-9a-f:]{17})"', config) == stations, config
    media = re.search(r"medium_array\s*=\s*\((.*?)\);", config, re.DOTALL)
    assert media is not None, config
    groups = [[int(i) for i in group.split(",")] for group in re.findall(r"\(([^()]*)\)", media.group(1))]
    assert groups == [list(range(0, len(stations), 2)), list(range(1, len(stations), 2))], groups
    # wmediumd logs how many interfaces its configuration gives once it loaded it: wait for the line in the guest.
    medium.wait(rf"#_if = {len(stations)}\b")
    # The radios left simhost's namespace; their interfaces never were in it.
    assert skein_names(machine.succeed("ls /sys/class/ieee80211")) == set()
    root_links = {link["ifname"]: link.get("address", "") for link in json.loads(machine.succeed("ip -j link show"))}
    assert not any(address.startswith("02:73:00:") for address in root_links.values()), root_links

with subtest("every node's container boots in its namespace and sees exactly its radios and its EUD port"):
    running = containers()
    assert running == {f"skein-{n}" for n in NODES} | {f"container@skein-{n}.service" for n in NODES}, running
    passphrases: set[str] = set()
    for node, eud in NODES.items():
        machine.succeed(f"systemctl is-active --quiet container@skein-{node}")
        radios = set(inside(node, "ls /sys/class/ieee80211").split())
        assert radios == {f"skein-{node}-mesh24", f"skein-{node}-mesh5"}, (node, radios)
        links = {link["ifname"] for link in json.loads(inside(node, "ip -j link show"))}
        assert links == ({"lo"} if eud == "none" else {"lo", "usb0"}), (node, links)
        node_toml = inside(node, "cat /persist/skein/node.toml")
        assert node_toml == f"[node]\nid = {node}\n", (node, node_toml)
        owner = inside(node, f"stat -c '%a %U' {PASSPHRASE}").strip()
        assert owner == "600 root", (node, owner)
        # The node may configure its network: CAP_NET_ADMIN (bit 12) in its bounding set, and its
        # namespace's sysctls writable.
        bounding = int(inside(node, "sed -n 's/^CapBnd:\\t//p' /proc/1/status"), 16)
        assert bounding & (1 << 12), (node, hex(bounding))
        inside(node, "cat /proc/sys/net/ipv4/ip_forward > /proc/sys/net/ipv4/ip_forward")
        passphrases.add(inside(node, f"cat {PASSPHRASE}"))
        # NixOS made the root's /var/empty immutable, which the teardown clears to remove the root.
        assert "i" in machine.succeed(f"lsattr -d /var/lib/nixos-containers/skein-{node}/var/empty").split()[0]
    (first_passphrase,) = passphrases
    assert re.fullmatch(r"[A-Za-z0-9]{32}", first_passphrase), "32 letters and digits, the same on every node"
    journal = skein_sim.read()
    assert first_passphrase not in journal, "the passphrase is never logged"

with subtest("one run at a time"):
    refused = machine.fail(f"skein-sim run {SHORT} 2>&1")
    assert "another skein-sim run is active" in refused, refused

with subtest("stopping the run removes its testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    # Its last lines can reach the journal after the stop returns (#999): wait for the line in the guest. This is the
    # script's first run, so the unit's journal is its own.
    skein_sim.wait(r"stopped; testbed removed")
    nothing_left()

with subtest("the next run starts from fresh radios, and its nodes get a new passphrase"):
    start(HELD)
    second_indexes = {index for node in NODES for _, index in radios_in(f"skein-{node}").values()}
    assert len(second_indexes) == 2 * len(NODES)
    assert first_indexes.isdisjoint(second_indexes), (first_indexes, second_indexes)
    second_passphrase = inside(min(NODES), f"cat {PASSPHRASE}")
    assert second_passphrase != first_passphrase

with subtest(
    "a killed run leaves no radios; the next run removes its containers and namespaces, and stops its wmediumd"
):
    killed(UNIT)
    # hwsim destroys a radio when the socket that made it closes.
    assert radios_anywhere() == set(), radios_anywhere()
    assert containers() != set(), "a killed run cannot stop its containers"
    assert namespaces() != set(), "a killed run cannot remove its namespaces"
    assert medium_running(), "a killed run cannot stop its wmediumd"
    out = machine.succeed(f"skein-sim run {SHORT} 2>&1")
    assert "removing a container an earlier run left" in out, out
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
    assert [line for line in out if line.startswith("removed the container")] == [
        f"removed the container of node {n}" for n in sorted(NODES)
    ], out
    removed = {line.removeprefix("removed network namespace ") for line in out if line.startswith("removed network")}
    assert removed == left, (out, left)
    nothing_left()

with subtest("a run whose wmediumd stops fails at once and removes its testbed"):
    start(HELD)
    killed("wmediumd")
    machine.wait_until_fails(f"systemctl is-active --quiet {UNIT}", timeout=timedelta(seconds=30))
    machine.succeed(f"systemctl is-failed --quiet {UNIT}")
    # Its error can reach the journal after the unit failed (#999): wait for it in this run's lines alone, as `start`
    # does (a failed unit keeps its invocation until reset-failed).
    skein_sim.wait(r"wmediumd stopped during the run", invocation=skein_sim.invocation())
    machine.succeed(f"systemctl reset-failed {UNIT}")
    nothing_left()
