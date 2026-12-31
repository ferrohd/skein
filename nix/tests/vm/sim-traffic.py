# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-traffic (S2.10a, S2.13a, S2.13b; 08 §2.4, §2.6, §4, ADR-110, ADR-127, ADR-135): skein-sim runs a
scenario's flows
between the EUDs of nodes 1 and 4, in skein-sim itself, and writes what each measured into the run's directory:
- the run's record says what it ran on: simhost's NixOS version, kernel and batman-adv, as they say themselves, and
  why the flake revision (a VM test's system sets none) and batman-adv's fast_repair (none before S5) are not known;
- each EUD has the first address of its node's pool, 10.73.N.100/16 (04 §9), until DHCP (S3.11);
- the run's directory holds the scenario as run, its record and a CSV file per measured flow; the video flow is a
  placeholder until A3, logged and without a file;
- reroute, a probe from 1 to 4 from 40 s to 100 s: 50 datagrams a second, each with a row; the cut of the link from
  75 s to 85 s shows as a gap of at least the cut in its arrivals, which resume after the restore;
- each EUD announces itself, and its node's translation table holds it before the flows (ADR-132);
- the run's loss counters from t = 0 to the flows' end, and each flow's datagrams lost per second, are logged (#381),
  with the frames hwsim freed while they waited for their tx status (#408): none, as hwsim takes frames from
  mac80211's queues as they complete, and the tx status reports it refused: none, as it queues each frame before it
  sends it (ADR-139);
- nothing is lost before the medium (ADR-129): wmediumd's netlink socket drops no message, and hwsim hands it every
  frame of every radio (d_tx_failed); no datagram waits for ARP until it is dropped (ADR-132);
- download, TCP bulk from 4 to 1 from 40 s to 70 s: it connects, carries bytes each second, and closes with its window;
- upload, UDP bulk from 1 to 4 from 40 s to 60 s: 2 Mb/s in 1200-B datagrams, most received while the download fills
  the link the other way;
- beacons, while the download fills the link: each node's mesh24 beacons once each 200-TU interval (04 §4.1), each
  TBTT once although mesh synchronisation keeps setting the TSF back, where hwsim beaconed up to twice an interval
  under load (#287, ADR-174);
- the run ends by itself at 110 s and judges its asserts into its report/asserts.csv, each value as this script works
  it out from the flows' files on its own (delivered, the 95th percentile of the delay, the reroute,
  the longest gap, and the longest delay of the datagrams sent from the restore on, which no backlog of the cut holds:
  #408, ADR-136); the one built to fail makes skein-sim exit 1;
- its report.md says each verdict of asserts.csv and what the run ran on, with a well-formed SVG plot of each assert:
  the probe's delay bucketed, its delivered as shares, the reroute's samples with the cut it follows bold; the
  report is copied into the test's output (result/report/);
- `skein-sim assess` judges the run again, as it did, into the same report, or with the asserts of a scenario without
  the failing one, which all hold.

The run's CSV files, report.md, the plots and wmediumd's journal are read whole through the driver's shared directory
(guest_files.py): the console can return a long output shortened without an error (#608).

params: scenario (the run, which ends by itself), holding (the same without the assert built to fail), guest_files
(guest_files.py, which reads a file or a long output whole), beacons (beacons.py, each radio's beacons in a window and
the counts its interval allows).
"""

import itertools
import json
import math
import re
import runpy
import shlex
import statistics
import tomllib
from collections import Counter
from datetime import timedelta
from xml.etree import ElementTree

guest_files = runpy.run_path(params["guest_files"])
beacons = runpy.run_path(params["beacons"])

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-traffic"
# The probe's rate (T3) and window, and the cut (sim-traffic.nix).
PROBE_PER_SECOND = 50
PROBE_START, PROBE_END = 40.0, 100.0
CUT, RESTORE = 75.0, 85.0
# The download's window, the TCP bulk flow that fills the link (sim-traffic.nix).
DOWNLOAD_START, DOWNLOAD_END = 40.0, 70.0
# Exit statuses (ADR-127): an assert did not hold, the command failed.
BROKEN, FAILED = 1, 2
# NETLINK_GENERIC (include/uapi/linux/netlink.h): the protocol of wmediumd's socket to hwsim, /proc/net/netlink's Eth.
NETLINK_GENERIC = "16"
# wmediumd's report of a tx status that hwsim refused (HWSIM_CMD_TX_INFO_FRAME, 3), as medium-backlog reads it: a
# frame hwsim no longer holds, or one it holds for good, once its tx status came before it was queued (ADR-139).
REFUSED = re.compile(r"nl: cmd 3, seq -?\d+: Invalid argument$", re.MULTILINE)
# The run's namespaces: the nodes' and their EUDs'.
NAMESPACES = ("skein-1", "skein-4", "skein-1-eud", "skein-4-eud")


def logged(pattern: str) -> None:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=180)
    )


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def times(table: list[dict[str, str]], event: str) -> list[float]:
    return [float(row["t_s"]) for row in table if row["event"] == event]


def nearest_rank(values: list[float], percent: int) -> float:
    """The nearest-rank percentile: the ceil(N·n/100)-th smallest of n values."""
    ordered = sorted(values)
    return ordered[max(1, -(-percent * len(ordered) // 100)) - 1]


def judged(path: str) -> dict[tuple[str, str], dict[str, str]]:
    """asserts.csv's rows by assert and threshold."""
    return {(r["assert"], r["threshold"]): r for r in rows(path)}


def close(reported: str, worked_out: float) -> bool:
    """Whether a value of the report is the one worked out here: the same sums in another order of rounding."""
    return math.isclose(float(reported), worked_out, rel_tol=0, abs_tol=1e-9)


def verdicts_table(markdown: str) -> list[list[str]]:
    """report.md's verdicts table: each row's cells, after its header and its separator."""
    section = markdown.split("\n## Verdicts\n", 1)[1].split("\n## ", 1)[0]
    lines = [line for line in section.splitlines() if line.startswith("|")]
    return [[cell.strip() for cell in line.strip("|").split(" | ")] for line in lines[2:]]


def freed_waiting() -> dict[str, int]:
    """Each radio's frames hwsim freed while they waited for their tx status (ethtool's d_tx_dropped, #408), once 200
    waited: wmediumd still puts them on the air. hwsim takes frames from mac80211's queues as they complete (ADR-139),
    so it frees none."""
    freed = {}
    for node in (1, 4):
        radios = machine.succeed(
            f"ip netns exec skein-{node} sh -c 'for d in /sys/class/net/*/phy80211; do basename ${{d%/phy80211}}; done'"
        ).split()
        for radio in radios:
            stats = machine.succeed(f"ip netns exec skein-{node} ethtool -S {radio}")
            (dropped,) = re.findall(r"^\s*d_tx_dropped: (\d+)$", stats, re.MULTILINE)
            freed[f"{node}/{radio}"] = int(dropped)
    return freed


def lost_before_the_medium() -> dict[str, int]:
    """What never reached the medium (ADR-129): the messages wmediumd's socket to hwsim dropped (/proc/net/netlink's
    Drops), and each radio's frames hwsim could not hand wmediumd (ethtool's d_tx_failed), by node and interface."""
    pid = machine.succeed("systemctl show -p MainPID --value wmediumd").strip()
    sockets = set(re.findall(r"socket:\[(\d+)\]", machine.succeed(f"ls -l /proc/{pid}/fd")))
    # sk Eth Pid Groups Rmem Wmem Dump Locks Drops Inode
    table = [line.split() for line in machine.succeed("cat /proc/net/netlink").splitlines()[1:]]
    (drops,) = [int(c[8]) for c in table if c[1] == NETLINK_GENERIC and c[9] in sockets]
    lost = {"wmediumd": drops}
    for node in (1, 4):
        radios = machine.succeed(
            f"ip netns exec skein-{node} sh -c 'for d in /sys/class/net/*/phy80211; do basename ${{d%/phy80211}}; done'"
        ).split()
        for radio in radios:
            stats = machine.succeed(f"ip netns exec skein-{node} ethtool -S {radio}")
            (failed,) = re.findall(r"^\s*d_tx_failed: (\d+)$", stats, re.MULTILINE)
            lost[f"{node}/{radio}"] = int(failed)
    return lost


def per_cpu(text: str, column: str) -> int:
    """The sum over the CPUs of `column` of a kernel statistics table in hex, one CPU a row under its header."""
    header, *cpus = text.splitlines()
    at = header.split().index(column)
    return sum(int(cpu.split()[at], 16) for cpu in cpus if cpu.strip())


def counters() -> dict[str, int]:
    """The run's loss counters (#381), by name: what never reached the medium (lost_before_the_medium), what hwsim freed
    while it waited for its tx status (freed_waiting), the tx status reports hwsim refused (wmediumd's journal), the
    packets the kernel's backlogs dropped (/proc/net/softnet_stat), each interface's drops in every namespace of the
    run (bat0 among them), the EUDs' UDP datagrams dropped for a full receive buffer, and the packets ARP dropped while
    their neighbour was unresolved (/proc/net/stat/arp_cache, every namespace's)."""
    found = {f"{where} lost before the medium": n for where, n in lost_before_the_medium().items()}
    found |= {f"{radio} freed waiting for its tx status": n for radio, n in freed_waiting().items()}
    # Read whole (guest_files.py): a piece the console dropped would lower the count.
    wmediumd = guest_files["output"](machine, "journalctl -u wmediumd -o cat").decode()
    found["wmediumd tx status refused"] = len(REFUSED.findall(wmediumd))
    # One row a CPU, the second column dropped (softnet_seq_show); no header.
    softnet = machine.succeed("cat /proc/net/softnet_stat").splitlines()
    found["softnet dropped"] = sum(int(cpu.split()[1], 16) for cpu in softnet)
    for netns in NAMESPACES:
        for link in json.loads(machine.succeed(f"ip -n {netns} -j -s link show")):
            for way in ("rx", "tx"):
                found[f"{netns} {link['ifname']} {way}_dropped"] = link["stats64"][way]["dropped"]
    for node in (1, 4):
        snmp = machine.succeed(f"ip netns exec skein-{node}-eud cat /proc/net/snmp").splitlines()
        names, values = [line.split()[1:] for line in snmp if line.startswith("Udp:")]
        udp = dict(zip(names, values, strict=True))
        found[f"EUD {node} Udp RcvbufErrors"] = int(udp["RcvbufErrors"])
    arp = machine.succeed("cat /proc/net/stat/arp_cache")
    found["arp_cache unresolved_discards"] = per_cpu(arp, "unresolved_discards")
    return found


def lost_per_second(table: list[dict[str, str]]) -> dict[int, int]:
    """A datagram flow's datagrams never received, by the second they were sent in."""
    got = {r["seq"] for r in table if r["event"] == "received"}
    lost = Counter(int(float(r["t_s"])) for r in table if r["event"] == "sent" and r["seq"] not in got)
    return dict(sorted(lost.items()))


machine.wait_for_unit("multi-user.target")

with subtest("a run with flows starts, and each EUD has the first address of its node's pool"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    # At t = 0.
    at_start = counters()
    for node in (1, 4):
        addresses = machine.succeed(f"ip -n skein-{node}-eud -4 -o address show dev eth0")
        assert f"inet 10.73.{node}.100/16" in addresses, addresses

with subtest("the run's directory holds the scenario, the run's record and a file per measured flow"):
    (run,) = machine.succeed(f"ls {RUNS}").split()
    assert re.fullmatch(r"\d{8}T\d{6}\.\d{3}Z", run), run
    run = f"{RUNS}/{run}"
    machine.succeed(f"cmp {params['scenario']} {run}/scenario.toml")
    record = machine.succeed(f"cat {run}/run.toml")
    assert 'scenario = "sim-traffic"' in record and "nodes = 2" in record, record
    assert re.search(r'^start = "\d{4}-\d\d-\d\dT[\d:.]+Z"$', record, re.MULTILINE), record
    assert "ending" not in record, record
    flows = sorted(machine.succeed(f"ls {run}/flows").split())
    assert flows == ["download.csv", "reroute.csv", "upload.csv"], flows

with subtest("the video flow is a placeholder until A3"):
    logged(r"traffic placeholder.*flow=video-source-4.*until=A3")

with subtest("each EUD announces itself, and its node's translation table holds it before the flows"):
    # batman-adv's bridge loop avoidance drops the announcements for about 30 s after bat0 starts (#164).
    for node in (1, 4):
        logged(rf"EUD heard: .* node={node} ")
        (line,) = [
            line
            for line in machine.succeed(f"journalctl -u {UNIT} -o cat").splitlines()
            if "EUD heard" in line and f" node={node} " in line
        ]
        found = re.search(r" t_s=([\d.]+)", line)
        assert found, line
        heard = float(found.group(1))
        assert heard < PROBE_START, (node, line)
        machine.log(f"EUD {node} heard at {heard:.3f} s: {line}")

with subtest("the run's loss counters from t = 0 to the flows' end, and each flow's losses by second, are logged"):
    logged(r"window closed flow=reroute")
    # While the testbed is up (until 110 s), after every flow. Each counter that starts at 0 with the run's wmediumd
    # and radios (ADR-096) holds what the run lost so far.
    at_end = counters()
    changed = {name: n - at_start.get(name, 0) for name, n in at_end.items() if n != at_start.get(name, 0)}
    machine.log(f"loss counters at the flows' end: {at_end}")
    machine.log(f"loss counters changed since t = 0: {changed}")
    # The rows are written out each second.
    machine.sleep(2)
    for flow in ("reroute", "upload"):
        machine.log(f"{flow}: datagrams lost by second sent: {lost_per_second(rows(f'{run}/flows/{flow}.csv'))}")

with subtest("reroute: 50 datagrams a second, and the cut from 75 s to 85 s is a gap in their arrivals"):
    probe = rows(f"{run}/flows/reroute.csv")
    sent = times(probe, "sent")
    assert len(sent) == (PROBE_END - PROBE_START) * PROBE_PER_SECOND, len(sent)
    assert PROBE_START <= sent[0] < PROBE_START + 0.1 and sent[-1] < PROBE_END, (sent[0], sent[-1])
    arrivals = times(probe, "received")
    before = [t for t in arrivals if t < CUT]
    assert len(before) >= 0.95 * (CUT - PROBE_START) * PROBE_PER_SECOND, len(before)
    gap, at = max((b - a, a) for a, b in itertools.pairwise(arrivals))
    assert CUT - 1 <= at <= CUT + 1 and RESTORE - CUT <= gap <= RESTORE - CUT + 15, (gap, at)
    assert arrivals[-1] > RESTORE + 5, arrivals[-1]
    delays = [float(r["t_s"]) - float(r["sent_s"]) for r in probe if r["event"] == "received"]
    assert 0 <= statistics.median(delays) < 0.1, statistics.median(delays)
    machine.log(f"reroute: {len(sent)} sent, {len(arrivals)} received, longest gap {gap:.3f} s from {at:.3f} s")

with subtest("nothing is lost before the medium: wmediumd's socket drops nothing, and hwsim hands it every frame"):
    lost = {name: n for name, n in at_end.items() if name.endswith(" lost before the medium")}
    radios = [f"{node}/{band} lost before the medium" for node in (1, 4) for band in ("mesh24", "mesh5")]
    assert sorted(lost) == sorted(["wmediumd lost before the medium", *radios]), lost
    assert set(lost.values()) == {0}, lost

with subtest("hwsim frees no frame waiting for its tx status: it takes frames as they complete (ADR-139)"):
    freed = {name: n for name, n in at_end.items() if name.endswith(" freed waiting for its tx status")}
    radios = [f"{node}/{band} freed waiting for its tx status" for node in (1, 4) for band in ("mesh24", "mesh5")]
    assert sorted(freed) == sorted(radios), freed
    assert set(freed.values()) == {0}, freed

with subtest("hwsim takes every tx status wmediumd reports: each frame is queued before it is sent (ADR-139)"):
    refused = at_end["wmediumd tx status refused"] - at_start["wmediumd tx status refused"]
    assert refused == 0, (refused, changed)

with subtest("no datagram waits for ARP until it is dropped: the mesh knew both EUDs before the flows"):
    unresolved = at_end["arp_cache unresolved_discards"] - at_start["arp_cache unresolved_discards"]
    assert unresolved == 0, (unresolved, changed)

with subtest("download: TCP from 4 to 1 connects, carries bytes each second, and closes with its window"):
    stream = rows(f"{run}/flows/download.csv")
    connected = times(stream, "connected")
    assert connected and 40 <= connected[0] <= 50, connected
    seconds = [(float(r["t_s"]), int(r["bytes"])) for r in stream if r["event"] == "received"]
    carrying = [t for t, b in seconds if b > 0 and t <= 70.5]
    assert len(carrying) >= 15, seconds
    closed = [(float(r["t_s"]), r["reason"]) for r in stream if r["event"] == "closed"]
    assert closed[-1][1] == "flow-ended" and 69.9 <= closed[-1][0] <= 70.5, closed
    machine.log(f"download: {sum(b for _, b in seconds)} B in {len(carrying)} s")

with subtest("upload: UDP from 1 to 4 at 2 Mb/s in 1200-B datagrams, most received"):
    datagrams = rows(f"{run}/flows/upload.csv")
    sent = [r for r in datagrams if r["event"] == "sent"]
    # 2 Mb/s in 9600-bit datagrams for 20 s: 4166.7.
    assert abs(len(sent) - 4167) <= 2, len(sent)
    assert {r["bytes"] for r in sent} == {"1200"}
    received = [r for r in datagrams if r["event"] == "received"]
    # The download fills the same link the other way from 40 s to 60 s, but nothing is lost before the medium
    # (ADR-129) nor to the EUDs' first ARP (ADR-132): runs on 2026-12-24 received every datagram, alone and with
    # simhost's vCPUs loaded. The bar stays at 80 % until CI's runs re-derive it (#381).
    assert len(received) >= 0.8 * len(sent), (len(received), len(sent))
    machine.log(f"upload: {len(sent)} sent, {len(received)} received")

with subtest("beacons under load: each node's mesh24 beacons once each 200-TU interval while the download runs"):
    # mesh5 joins after its CAC, during the download: mesh24 runs throughout.
    window = (DOWNLOAD_START, DOWNLOAD_END)
    sent, allowed = beacons["counts"](rows(f"{run}/metrics/airtime.csv"), window), beacons["allowed"](window)
    for node in (1, 4):
        assert sent[(str(node), "mesh24")] in allowed, (node, sent, allowed)
    machine.log(f"beacons from {DOWNLOAD_START} s to {DOWNLOAD_END} s: {dict(sent)}, allowed {allowed}")


with subtest(
    "the run ends by itself, removes its testbed, records its ending and judges its asserts; no receiver left out a "
    "datagram it should not have got"
):
    machine.wait_until_succeeds(
        f"systemctl show -p ActiveState --value {UNIT} | grep -qx failed", timeout=timedelta(seconds=120)
    )
    status = machine.succeed(f"systemctl show -p ExecMainStatus --value {UNIT}").strip()
    assert status == str(BROKEN), status
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert f"the scenario's duration elapsed; testbed removed; measured in {run}" in journal, journal
    assert "7 of 8 asserts held" in journal, journal
    assert "flow datagrams left out" not in journal, journal
    assert 'ending = "elapsed"' in machine.succeed(f"cat {run}/run.toml")
    report = judged(f"{run}/report/asserts.csv")
    verdicts = {key: r["verdict"] for key, r in report.items()}
    assert verdicts == {
        ("probe-delivered", "rate >= 0.9"): "pass",
        ("probe-delay", "med < 0.1"): "pass",
        ("probe-delay", "p(95) < 1"): "pass",
        ("probe-delay", "count >= 2000"): "pass",
        ("cut-heals", "max < 30"): "pass",
        ("cut-heals", "count == 1"): "pass",
        ("download-carries", "count >= 25"): "pass",
        ("download-carries", "med > 0"): "pass",
        ("upload-delivered", "rate >= 0.5"): "pass",
        ("control-airtime", "count >= 100"): "pass",
        ("control-airtime", "max < 50"): "pass",
        ("restore-drains", "max < 0.5"): "pass",
        ("no-gap", "max < 1"): "fail",
    }, verdicts
    machine.log(f"report: {report}")

with subtest("the run's record says what it ran on, as simhost says it itself, and why the rest is unknown"):
    provenance = tomllib.loads(machine.succeed(f"cat {run}/run.toml"))["provenance"]
    known, unknown = provenance["known"], provenance["unknown"]
    nixos = json.loads(machine.succeed("nixos-version --json"))
    assert known["nixos"] == nixos["nixosVersion"], (known, nixos)
    assert known["kernel"] == machine.succeed("uname -r").strip(), known
    assert known["batman_adv"] == machine.succeed("cat /sys/module/batman_adv/version").strip(), known
    # A VM test's system sets no flake revision, so its checks stay cached across commits; batman-adv has no
    # fast_repair before S5.
    assert "configurationRevision" not in nixos and "no configurationRevision" in unknown["revision"], unknown
    machine.fail("test -e /sys/module/batman_adv/parameters/fast_repair")
    assert unknown["fast_repair"].endswith("fast_repair: No such file or directory (os error 2)"), unknown
    assert sorted([*known, *unknown]) == ["batman_adv", "fast_repair", "kernel", "nixos", "revision"], provenance
    machine.log(f"provenance: {provenance}")

with subtest("report.md says each verdict of asserts.csv, what the run ran on, and each assert's plot"):
    markdown = guest_files["text"](machine, f"{run}/report/report.md")
    assert markdown.startswith("# sim-traffic: 7 of 8 asserts held\n"), markdown
    shown = {"pass": "pass", "fail": "**FAIL**", "no-data": "**NO DATA**"}
    csv_rows = rows(f"{run}/report/asserts.csv")
    expected = [
        [f"`{r['metric']}`", f"`{r['threshold']}`", r["value"] or "–", r["samples"], shown[r["verdict"]]]
        for r in csv_rows
    ]
    table = verdicts_table(markdown)
    assert [row[1:] for row in table] == expected, (table, expected)
    for fact, label in (("nixos", "NixOS"), ("kernel", "Kernel"), ("batman_adv", "batman-adv")):
        assert f"| {label} | `{known[fact]}` |" in markdown, (label, markdown)
    assert f"| Flake revision | not recorded: {unknown['revision']} |" in markdown, markdown
    names = sorted({r["assert"] for r in csv_rows if r["samples"] != "0"})
    plots = sorted(machine.succeed(f"ls {run}/report/plots").split())
    assert plots == [f"{name}.svg" for name in names], (plots, names)
    svgs = {name: guest_files["text"](machine, f"{run}/report/plots/{name}.svg") for name in names}
    for name, svg in svgs.items():
        try:
            root = ElementTree.fromstring(svg)
        except ElementTree.ParseError as error:
            raise AssertionError(f"plot {name}, {len(svg)} characters, is not well-formed: {error}") from error
        assert root.tag == "{http://www.w3.org/2000/svg}svg", name
        assert f"![The plot of {name}](plots/{name}.svg)" in markdown, name
    # The probe's delays are more than a plot's points: bucketed. Its delivered is a rate: shares.
    assert "bucket&apos;s median" in svgs["probe-delay"], svgs["probe-delay"]
    assert "bucket&apos;s share of yes" in svgs["probe-delivered"], svgs["probe-delivered"]
    # The reroute follows the cut, bold, beside the restore, with its bound.
    cut_heals = svgs["cut-heals"]
    assert "link_cut (followed)" in cut_heals and "other events" in cut_heals, cut_heals
    assert "bound: max &lt; 30" in cut_heals and "bound: count" not in cut_heals, cut_heals
    # Into the test's output, for anyone to read: result/report/.
    machine.copy_from_machine(f"{run}/report", "")

with subtest("each value of the report is the one worked out from the flows' files"):
    probe = rows(f"{run}/flows/reroute.csv")
    # delivered from 40 s to 75 s: each datagram sent in the window, received whenever.
    got = {r["seq"] for r in probe if r["event"] == "received"}
    window = [r["seq"] for r in probe if r["event"] == "sent" and PROBE_START <= float(r["t_s"]) < CUT]
    rate = sum(seq in got for seq in window) / len(window)
    # Both divide two whole numbers, rounded once.
    assert float(report[("probe-delivered", "rate >= 0.9")]["value"]) == rate, (report, rate)
    # The delay of every datagram received.
    delays = [float(r["t_s"]) - float(r["sent_s"]) for r in probe if r["event"] == "received"]
    delay = report[("probe-delay", "p(95) < 1")]
    assert close(delay["value"], nearest_rank(delays, 95)), (delay, nearest_rank(delays, 95))
    assert delay["samples"] == str(len(delays)), (delay, len(delays))
    # The median is p(50), a sample: not the mean of the middle two.
    median = report[("probe-delay", "med < 0.1")]
    assert close(median["value"], nearest_rank(delays, 50)), (median, nearest_rank(delays, 50))
    # The reroute: from the last arrival before the cut as played (its time, late by late_ms), the longest silence
    # until the probe's window ends.
    (cut,) = [float(r["t_s"]) + int(r["late_ms"]) / 1000 for r in rows(f"{run}/events.csv") if r["kind"] == "link_cut"]
    arrivals = sorted(times(probe, "received"))
    last = max(t for t in arrivals if t <= cut)
    after = [t for t in arrivals if last <= t <= PROBE_END]
    reroute = max(b - a for a, b in itertools.pairwise(after))
    heals = report[("cut-heals", "max < 30")]
    assert close(heals["value"], reroute), (heals, reroute)
    longest = max(b - a for a, b in itertools.pairwise(arrivals))
    gap = report[("no-gap", "max < 1")]
    assert close(gap["value"], longest) and longest >= RESTORE - CUT, (gap, longest)
    assert gap["reason"] == f"max = {gap['value']}, not < 1", gap
    # The datagrams sent from the restore on: the longest delay of those received.
    restored = [
        float(r["t_s"]) - float(r["sent_s"])
        for r in probe
        if r["event"] == "received" and float(r["sent_s"]) >= RESTORE
    ]
    drains = report[("restore-drains", "max < 0.5")]
    assert close(drains["value"], max(restored)) and drains["samples"] == str(len(restored)), (drains, max(restored))
    machine.log(
        f"delivered {rate}, p(95) delay {nearest_rank(delays, 95)} s, reroute {reroute} s, gap {longest} s, "
        f"after the restore {max(restored)} s"
    )

with subtest("assess judges the run again as it did, and by another scenario's asserts that all hold"):
    status, out = machine.execute(f"skein-sim assess {run} 2>&1")
    assert status == FAILED and "exists and is not empty" in out, (status, out)
    status, out = machine.execute(f"skein-sim assess {run} --out /tmp/again")
    assert status == BROKEN and "7 of 8 asserts held" in out, (status, out)
    # The same verdicts, report.md and plots: the run's own record says what it ran on, wherever it is assessed.
    machine.succeed(f"diff -r {run}/report /tmp/again")
    out = machine.succeed(f"skein-sim assess {run} --out /tmp/holding --scenario {params['holding']}")
    assert "7 of 7 asserts held" in out, out
