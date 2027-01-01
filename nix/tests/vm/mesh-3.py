# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test mesh-3 (S2.03; 08 §4, ADR-100): skein-sim runs a 3-node scenario, and each node's static mesh forms both
bands from its node.toml.

Each node runs mesh24 and mesh5 as mesh points on its own radios with its 04 §9 MACs and MTU 1560, both in bat0 with
mesh24 first, and br0 = bat0 + usb0 with 10.73.N.1/16 (04 §7, §9); mesh_nolearn is set once each band has joined.
mesh24 peers at once; mesh5 after the 60-s CAC on 132+136, the first pair of the mesh "a" (not the lowest one). The
nodes stand 150 m apart in a line, and skein-sim sets every link from the link budget (ADR-101, ADR-105): node 1 hears
node 4 on both bands but not node 7, so it reaches node 7 through node 4, and EUD 1 pings EUD 7. No node sends IPv6:
each interface of its own had IPv6 off before it came up (ADR-180, S2.24), node 4's again after its reboot.

params: scenario (the run, held until the test stops it), nodes (the node IDs, in line), node_state (node_state.py, the
dump of a wait that times out), guest_files (guest_files.py, which reads a file or a long output whole), journal
(journal.py, skein-sim's journal: a line waited for in the guest, the journal read whole).
"""

import itertools
import re
import runpy
import shlex
import tomllib
from collections.abc import Callable
from datetime import datetime, timedelta

node_state = runpy.run_path(params["node_state"])
guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
# skein-sim's journal: each line the script needs waited for in the guest, the journal read whole (#999).
skein_sim = runpy.run_path(params["journal"])["Journal"](machine, UNIT, guest_files["output"])
RUNS = "/var/lib/skein-sim/runs/mesh-3"
NODES: list[int] = params["nodes"]
FIRST, MIDDLE, LAST = NODES
# The neighbours in line: each node's next ones (seed 1, 150 m apart: 1–4 and 4–7 above both bands' peering thresholds,
# 1–7 below them; `skein-sim check --links`).
LINED_UP = {FIRST: {MIDDLE}, MIDDLE: {FIRST, LAST}, LAST: {MIDDLE}}
# mesh5's CAC (60 s, 04 §4.4) and the join after it.
CAC = timedelta(seconds=180)


def mac(node: int, suffix: str) -> str:
    """The 04 §9 MAC of node N: 02:73:00:NN:00:XX."""
    return f"02:73:00:{node:02x}:00:{suffix}"


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def inside(node: int, command: str) -> str:
    """Runs a shell command in a node's container, with its own tools; it must succeed."""
    return machine.succeed(in_container(node, command))


def maybe_inside(node: int, command: str) -> str:
    """The output of a command in a node's container, or nothing if it fails."""
    status, out = machine.execute(in_container(node, command))
    return out if status == 0 else ""


MAC = r"[0-9a-f]{2}(?::[0-9a-f]{2}){5}"


def own_interfaces(node: int) -> tuple[str, ...]:
    """The interfaces of the node's own that the static mesh brings up; the middle node has no EUD, so no usb0."""
    return ("mesh24", "mesh5", "bat0", "br0", *(("usb0",) if node != MIDDLE else ()))


def ipv6_off_since_creation(node: int) -> None:
    """Each of the node's own interfaces has IPv6 disabled and no IPv6 address, and has tried to send no IPv6 packet
    since it was created (ADR-180 item 3), so the write came before it came up: Ip6OutRequests counts every MLD and
    neighbour discovery send, also one that ip6_output then drops because IPv6 is disabled (Linux 7.4, mcast.c:1870,
    ndisc.c:511, ip6_output.c:241-246)."""
    for interface in own_interfaces(node):
        values = inside(
            node,
            f"echo $(cat /proc/sys/net/ipv6/conf/{interface}/disable_ipv6)"
            f" $(ip -6 -o address show dev {interface} | wc -l)"
            f" $(awk '$1 == \"Ip6OutRequests\" {{print $2}}' /proc/net/dev_snmp6/{interface})",
        ).split()
        assert values == ["1", "0", "0"], (node, interface, "disable_ipv6, IPv6 addresses, Ip6OutRequests", values)


def originators(node: int) -> dict[str, str]:
    """batman's originator table on a node: originator -> next hop of its best route."""
    table: dict[str, str] = {}
    for line in maybe_inside(node, "batctl meshif bat0 originators -H").splitlines():
        # " * 02:73:00:04:00:24    0.420s (   300.0) 02:73:00:04:00:24 [    mesh24]"
        if line.lstrip().startswith("*"):
            originator, *_, next_hop = re.findall(MAC, line)
            table[originator] = next_hop
    return table


def neighbours(node: int, band: str) -> set[str]:
    """batman's neighbours of a node over one band."""
    found = set()
    for line in maybe_inside(node, "batctl meshif bat0 neighbors -H").splitlines():
        # B.A.T.M.A.N. V: "02:73:00:04:00:05    0.120s (     300.0) [     mesh5]" (batctl, neighbors.c).
        match = re.match(rf"\s*({MAC})\s.*\[\s*(\S+)\]\s*$", line)
        if match and match.group(2) == band:
            found.add(match.group(1))
    return found


def nolearn(node: int, band: str) -> bool:
    return maybe_inside(node, f"iw dev {band} get mesh_param mesh_nolearn").strip().startswith("1")


def state() -> str:
    """What every node's mesh looks like, for a wait that times out: its boots, its setup's journal, and its
    supplicants, stations and batman tables (node_state.py)."""
    parts = []
    for node in NODES:
        command = "journalctl --list-boots; journalctl -o short-monotonic -u skein-static-mesh --no-pager"
        parts.append(f"--- node {node}: {command}\n{maybe_inside(node, command)}")
        parts.append(node_state["dump"](machine, node))
    return "\n".join(parts)


def wait_for(condition: Callable[[], bool], timeout: timedelta) -> None:
    """Waits until `condition()` holds; on a timeout, logs every node's mesh before failing."""
    try:
        retry(lambda _: condition(), timeout=timeout)
    except Exception:
        machine.log(state())
        raise


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def run_time(run: str) -> float:
    """The run's time now, in seconds from its t = 0 as its run.toml records it (UTC)."""
    start = datetime.fromisoformat(tomllib.loads(machine.succeed(f"cat {run}/run.toml"))["start"])
    return float(machine.succeed("date +%s.%N")) - start.timestamp()


# iw's name of each channel width (iw 6.17, `channel_width_name`) -> interfaces.csv's (ADR-111 item 6). iw names none
# of S1G's ("unknown"), so a width not here fails the test.
IW_WIDTHS = {
    "20 MHz (no HT)": "20-noht",
    "20 MHz": "20",
    "40 MHz": "40",
    "80 MHz": "80",
    "80+80 MHz": "80+80",
    "160 MHz": "160",
    "5 MHz": "5",
    "10 MHz": "10",
    "320 MHz": "320",
}


def iw_channel(info: str) -> tuple[str, str, str]:
    """The channel in `iw dev <if> info` as interfaces.csv writes it: frequency, width, center1 (empty if iw has none).
    A channel without a width fails the test."""
    # iw 6.17, `print_channel`: "channel 132 (5660 MHz), width: 40 MHz, center1: 5670 MHz", then center2 and punctured.
    match = re.search(r"^\s*channel \d+ \((\d+) MHz\), width: ([^,\n]+)(?:, center1: (\d+) MHz)?", info, re.MULTILINE)
    assert match, info
    frequency, width, center1 = match.groups(default="")
    return frequency, IW_WIDTHS[width], center1


def eud_reaches(source: int, target: int) -> bool:
    status, _ = machine.execute(f"ip netns exec skein-{source}-eud ping -c 1 -W 1 10.73.{target}.100")
    return status == 0


machine.wait_for_unit("multi-user.target")

with subtest("a run boots three nodes, each with its static mesh up"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    skein_sim.wait(r"testbed up")
    for node in NODES:
        inside(node, "systemctl is-active --quiet skein-static-mesh skein-static-wpa-mesh24 skein-static-wpa-mesh5")

with subtest("each band is a mesh point on its own radio, with its 04 §9 MAC and MTU 1560, in bat0 with mesh24 first"):
    for node in NODES:
        for band, suffix in (("mesh24", "24"), ("mesh5", "05")):
            info = inside(node, f"iw dev {band} info")
            assert "type mesh point" in info, info
            assert f"addr {mac(node, suffix)}" in info, info
            assert "mtu 1560" in inside(node, f"ip link show {band}"), band
            # The radio the simulator made for that band (ADR-093).
            phy = inside(node, f"cat /sys/class/net/{band}/phy80211/name").strip()
            assert phy == f"skein-{node}-{band}", phy
        interfaces = [line.split(":")[0] for line in inside(node, "batctl meshif bat0 interface").splitlines()]
        assert interfaces == ["mesh24", "mesh5"], interfaces
        # mesh24 is primary: the node's originator address is its mesh24 MAC (04 §5).
        header = inside(node, "batctl meshif bat0 originators").splitlines()[0]
        assert f"MainIF/MAC: mesh24/{mac(node, '24')}" in header, header
        # The wpa_supplicant configurations hold the passphrase: root's alone.
        for band in ("mesh24", "mesh5"):
            assert inside(node, f"stat -c %a /run/skein/wpa_supplicant-{band}.conf").strip() == "600"

with subtest("br0 bridges bat0 and the EUD port, with the node's 04 §9 address and MAC"):
    for node in NODES:
        bridge = inside(node, "ip -o -4 address show dev br0")
        assert f"inet 10.73.{node}.1/16" in bridge, bridge
        assert f"link/ether {mac(node, '01')}" in inside(node, "ip link show br0")
        ports = set(inside(node, "ls /sys/class/net/br0/brif").split())
        assert ports == ({"bat0", "usb0"} if node != MIDDLE else {"bat0"}), (node, ports)

with subtest("the node sends no IPv6: each interface of its own had IPv6 off before it came up (ADR-180)"):
    for node in NODES:
        ipv6_off_since_creation(node)

with subtest("mesh24 forms: every node has the other two as originators, and mesh_nolearn is set"):
    for node in NODES:
        others = {mac(other, "24") for other in NODES if other != node}
        wait_for(lambda node=node, others=others: set(originators(node)) == others, timeout=timedelta(seconds=60))
        wait_for(lambda node=node: nolearn(node, "mesh24"), timeout=timedelta(seconds=30))

with subtest("mesh5 forms on 132+136, the mesh's first pair, after its CAC, and mesh_nolearn is set there too"):
    for node in NODES:
        others = {mac(other, "05") for other in LINED_UP[node]}
        wait_for(lambda node=node, others=others: neighbours(node, "mesh5") == others, timeout=CAC)
        info = inside(node, "iw dev mesh5 info")
        assert "channel 132 (5660 MHz), width: 40 MHz" in info, info
        wait_for(lambda node=node: nolearn(node, "mesh5"), timeout=timedelta(seconds=30))

with subtest("in line, the ends hear only the middle, so node 1 reaches node 7 through node 4"):
    for node in NODES:
        others = {mac(other, "24") for other in LINED_UP[node]}
        wait_for(lambda node=node, others=others: neighbours(node, "mesh24") == others, timeout=timedelta(seconds=60))
    through_middle = {mac(MIDDLE, "24"), mac(MIDDLE, "05")}
    wait_for(lambda: originators(FIRST).get(mac(LAST, "24")) in through_middle, timeout=timedelta(seconds=120))
    route = inside(FIRST, f"batctl meshif bat0 traceroute {mac(LAST, '24')}")
    hops = re.findall(r"^\s*(\d+): ([0-9a-f:]{17})", route, re.MULTILINE)
    assert hops == [("1", mac(MIDDLE, "24")), ("2", mac(LAST, "24"))], route

with subtest("the run's metrics say the same: node 1's route to node 7 through node 4, and iw's channels (ADR-111)"):
    (run,) = machine.succeed(f"ls {RUNS}").split()
    metrics = f"{RUNS}/{run}/metrics"
    assert sorted(machine.succeed(f"ls {metrics}").split()) == [
        "airtime.csv",
        "channel.csv",
        "interfaces.csv",
        "memory.csv",
        "neighbours.csv",
        "originators.csv",
        "simhost.csv",
        "stations.csv",
    ]

    def latest_route() -> dict[str, str]:
        """Node 1's latest best route to node 7 in originators.csv, if it has one."""
        routes = [r for r in rows(f"{metrics}/originators.csv") if (r["node"], r["originator_node"]) == ("1", "7")]
        return routes[-1] if routes else {}

    # Written out each second.
    wait_for(lambda: latest_route().get("next_hop_node") == str(MIDDLE), timeout=timedelta(seconds=5))
    route = latest_route()
    assert route["originator"] == mac(LAST, "24") and route["next_hop"] in through_middle, route
    # Every node is sampled each second, on both bands.
    interfaces = rows(f"{metrics}/interfaces.csv")
    latest = interfaces[-12:]
    assert {(r["node"], r["band"]) for r in latest} == {(str(n), b) for n in NODES for b in ("mesh24", "mesh5")}, latest
    sampled = [float(r["t_s"]) for r in interfaces if (r["node"], r["band"]) == (str(LAST), "mesh5")][-10:]
    gaps = [b - a for a, b in itertools.pairwise(sampled)]
    assert len(gaps) == 9 and all(0.9 <= gap <= 1.1 for gap in gaps), sampled
    # Each interface's channel is the one iw gives (ADR-111 item 6), in its first row sampled after iw read them all.
    channels = {(n, b): iw_channel(inside(n, f"iw dev {b} info")) for n in NODES for b in ("mesh24", "mesh5")}
    read_at = run_time(f"{RUNS}/{run}")

    def sampled_after() -> dict[tuple[int, str], dict[str, str]]:
        """Each interface's first row in interfaces.csv sampled after `read_at`."""
        first: dict[tuple[int, str], dict[str, str]] = {}
        for r in rows(f"{metrics}/interfaces.csv"):
            if float(r["t_s"]) > read_at:
                first.setdefault((int(r["node"]), r["band"]), r)
        return first

    wait_for(lambda: sampled_after().keys() == channels.keys(), timeout=timedelta(seconds=5))
    for (node, band), row in sampled_after().items():
        assert row["width"], (node, band, row)
        channel = (row["frequency_mhz"], row["width"], row["center1_mhz"])
        assert channel == channels[node, band], (node, band, row, channels[node, band])
    machine.log(f"interfaces.csv after {read_at:.3f} s gives iw's channels: {channels}")

with subtest("EUD 1 pings EUD 7 across the two hops"):
    # skein-sim gives each EUD the first address of its node's pool (04 §9) until DHCP (S3.11, ADR-110).
    for node in (FIRST, LAST):
        addresses = machine.succeed(f"ip -n skein-{node}-eud -4 -o address show dev eth0")
        assert f"inet 10.73.{node}.100/16" in addresses, addresses
    # Bridge loop avoidance holds back broadcasts, ARP included, for about 30 s after bat0 starts (#164).
    wait_for(lambda: eud_reaches(FIRST, LAST), timeout=timedelta(seconds=90))
    machine.succeed(f"ip netns exec skein-{FIRST}-eud ping -c 5 -i 0.2 -W 1 10.73.{LAST}.100")
    # And each EUD reaches the far node's management address.
    machine.succeed(f"ip netns exec skein-{LAST}-eud ping -c 1 -W 1 10.73.{FIRST}.1")

with subtest("node 4 reboots: its namespace kept the last boot's interfaces, and the mesh comes back through it"):

    def invocation() -> str:
        return machine.succeed(f"systemctl show -p InvocationID --value container@skein-{MIDDLE}").strip()

    # A reboot ends nspawn with 133, and the container template starts it again.
    before = invocation()
    machine.succeed(f"machinectl reboot skein-{MIDDLE}")
    retry(lambda _: invocation() not in ("", before), timeout=timedelta(seconds=60))
    machine.wait_until_succeeds(
        in_container(MIDDLE, "systemctl is-active --quiet skein-static-mesh skein-static-wpa-mesh24"),
        timeout=timedelta(seconds=60),
    )
    wait_for(lambda: originators(FIRST).get(mac(LAST, "24")) in through_middle, timeout=timedelta(seconds=120))
    wait_for(lambda: eud_reaches(FIRST, LAST), timeout=timedelta(seconds=90))
    # The setup made node 4's interfaces again, each new with the namespace's default, and wrote each first again.
    ipv6_off_since_creation(MIDDLE)

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    # Its last lines can reach the journal after the stop returns (#999): wait for the line in the guest.
    skein_sim.wait(r"stopped; testbed removed")
    assert machine.succeed("ls /run/netns 2>/dev/null || true").split() == []
    assert machine.succeed("machinectl list --no-legend").strip() == ""
