# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-links (S2.08; 08 §2.3, ADR-105): skein-sim sets every link in wmediumd from the link budget before the
containers boot, and the links follow the nodes as they move.

Nodes 1 and 4 stand 100 m apart on the ground. Node 7 flies (`uas`: mesh24 alone) 100 m east of node 4 until t = 60 s,
then drives 2 km east at 150 km/h and back, out of range from t ≈ 76 s to 140 s: longer than the 30 s after which a mesh
peer that sends nothing is dropped (mesh_max_inactivity, 04 §4.1).
- Each running radio's card_max is read over nl80211 before its node boots: the IT regdb's 100 mW on mesh24, 20 dBm,
  and 500 mW on mesh5, 26.99 dBm, rounded down to 26 dBm; both above etsi's TX power formula (15 and 22 dBm), so the
  links are those of `skein-sim check --links`.
- The signal a node's station shows is the budget's SNR plus wmediumd's noise level, -91 dBm (ADR-101), on both bands.
- Node 7's link to node 4 is there, goes once node 7 is out of range, and comes back with it.
- Once mesh5 runs on nodes 1 and 4, hwsim refuses no copy wmediumd sends: wmediumd's configuration cuts every pair
  with node 7's mesh5, whose band is down and whose radio has no interface (ADR-130).

params: scenario (the run, held until the test stops it), nodeConfig (the node system's /etc/skein, for check),
guest_files (guest_files.py, which reads a file or a long output whole), journal (journal.py, skein-sim's journal: a
line waited for in the guest, the journal read whole).
"""

import re
import runpy
import shlex
from collections.abc import Callable
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
# skein-sim's journal: each line the script needs waited for in the guest, the journal read whole (#999).
skein_sim = runpy.run_path(params["journal"])["Journal"](machine, UNIT, guest_files["output"])
NODES = (1, 4, 7)
# wmediumd's NOISE_LEVEL (wmediumd.h): a frame's signal is its link's SNR plus it.
NOISE_LEVEL_DBM = -91
# What wmediumd logs when hwsim refuses a copy of a frame (HWSIM_CMD_FRAME, 2): EINVAL from
# hwsim_cloned_frame_received_nl, for a radio on another channel or with no interface on one.
REFUSED_COPY = "nl: cmd 2, .*: Invalid argument"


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


def associated_at_ms(node: int, band: str, other: int) -> int:
    """When `node`'s station for `other` on a band became associated, in milliseconds since the epoch (iw's
    `associated at`, the station's `assoc_at`; in a mesh, ASSOCIATED follows AUTHENTICATED): after `node` first heard
    `other`, so both radios had joined the band's mesh by then."""
    suffix = "24" if band == "mesh24" else "05"
    out = maybe_inside(node, f"iw dev {band} station get {mac(other, suffix)}")
    # Not `associated at [boottime]`: the same time on the boot clock, which the journal's `--since` does not take.
    associated = re.search(r"associated at:\s+(\d+) ms", out)
    assert associated, out
    return int(associated.group(1))


def budget_snr(band: str, sender: int, receiver: int) -> int:
    """The SNR of `sender` -> `receiver` at t = 0, as `skein-sim check --links` gives it."""
    out = machine.succeed(f"skein-sim check {params['scenario']} --node-config {params['nodeConfig']} --links")
    line = re.search(rf"^\s*{band}\s+{sender} -> {receiver}\s+.*\s(-?\d+) dB$", out, re.MULTILINE)
    assert line, out
    return int(line.group(1))


def state() -> str:
    """What every node's mesh looks like, for a wait that times out."""
    commands = (
        "iw dev mesh24 station dump | grep -E 'Station|plink|signal:|inactive'",
        "iw dev mesh5 station dump | grep -E 'Station|plink|signal:|inactive'",
    )
    return "\n".join(
        f"--- node {node}: {command}\n{maybe_inside(node, command)}" for node in NODES for command in commands
    )


def wait_for(condition: Callable[[], bool], timeout: timedelta) -> None:
    """Waits until `condition()` holds; on a timeout, logs every node's mesh before failing."""
    try:
        retry(lambda _: condition(), timeout=timeout)
    except Exception:
        machine.log(state())
        raise


machine.wait_for_unit("multi-user.target")

with subtest("a run reads each running radio's card_max, sets every link, then boots the nodes"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    skein_sim.wait(r"testbed up")
    # What it logged before `testbed up`, whose line is in, is in too: one stream.
    journal = skein_sim.read()
    cards = {
        match.group(1): match.group(2)
        for match in re.finditer(r"card_max radio=(skein-\d+-mesh\d+) .*card_max=(\d+) dBm", journal)
    }
    # Node 7 flies: its mesh5 is down, so its radio has no channel and no card_max.
    assert cards == {
        "skein-1-mesh24": "20",
        "skein-1-mesh5": "26",
        "skein-4-mesh24": "20",
        "skein-4-mesh5": "26",
        "skein-7-mesh24": "20",
    }, journal
    # 2 directions between each pair on mesh24, 2 on mesh5 between the two ground nodes.
    assert re.search(r"links set links=8\b", journal), journal
    assert journal.index("links set") < journal.index("testbed up"), journal

with subtest("the run's directory holds the scenario as it was loaded and its route file"):
    (run,) = machine.succeed("ls /var/lib/skein-sim/runs/sim-links").split()
    run = f"/var/lib/skein-sim/runs/sim-links/{run}"
    directory = params["scenario"].removesuffix("/scenario.toml")
    machine.succeed(f"cmp {params['scenario']} {run}/scenario.toml")
    machine.succeed(f"cmp {directory}/route.geojson {run}/route.geojson")

with subtest("nodes 1 and 4 hear each other on mesh24 at the budget's signal"):
    for sender, receiver in ((4, 1), (1, 4)):
        expected = budget_snr("mesh24", sender, receiver) + NOISE_LEVEL_DBM
        wait_for(
            lambda s=sender, r=receiver, e=expected: peer_signal(r, "mesh24", s) == e,
            timeout=timedelta(seconds=60),
        )

with subtest("node 7 peers with node 4 at the budget's signal while it waits"):
    expected = budget_snr("mesh24", 7, 4) + NOISE_LEVEL_DBM
    wait_for(lambda: peer_signal(4, "mesh24", 7) == expected, timeout=timedelta(seconds=55))

with subtest("node 7 drives out of range: its link goes"):
    wait_for(lambda: mac(7, "24") not in stations(4, "mesh24"), timeout=timedelta(seconds=150))

with subtest("node 7 comes back: its link comes back, at the signal of t = 0"):
    expected = budget_snr("mesh24", 7, 4) + NOISE_LEVEL_DBM
    wait_for(lambda: peer_signal(4, "mesh24", 7) == expected, timeout=timedelta(seconds=150))

with subtest("after the CAC, nodes 1 and 4 hear each other on mesh5 at the budget's signal"):
    for sender, receiver in ((4, 1), (1, 4)):
        expected = budget_snr("mesh5", sender, receiver) + NOISE_LEVEL_DBM
        wait_for(
            lambda s=sender, r=receiver, e=expected: peer_signal(r, "mesh5", s) == e,
            timeout=timedelta(seconds=120),
        )

with subtest("once mesh5 runs, hwsim refuses no copy wmediumd sends: none to node 7's mesh5, which is down (ADR-130)"):
    # From when node 1's station for node 4 on mesh5 became associated, to the millisecond (#751): both radios had
    # joined their mesh by then, so the copies hwsim refuses to a radio on no channel between its CAC's end and its
    # join, as at the boot (ADR-130 item 4), are before it.
    since_ms = associated_at_ms(1, "mesh5", 4)
    now_ms = int(machine.succeed("date +%s%3N"))
    refused = f"journalctl -u wmediumd -o cat {{}} | grep -cE {shlex.quote(REFUSED_COPY)} || true"
    machine.log(f"copies refused in the whole run: {machine.succeed(refused.format('')).strip()}")
    # journalctl's `--since=@` takes a fraction of a second.
    count = machine.succeed(refused.format(f"--since=@{since_ms // 1000}.{since_ms % 1000:03d}")).strip()
    assert count == "0", f"{count} copies refused in the {(now_ms - since_ms) / 1000:.3f} s since mesh5 runs"

with subtest("stopping the run removes the testbed"):
    machine.succeed(f"systemctl stop {UNIT}")
    # Its last lines can reach the journal after the stop returns (#999): wait for the line in the guest.
    skein_sim.wait(r"stopped; testbed removed")
