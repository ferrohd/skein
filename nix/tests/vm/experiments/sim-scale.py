# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-scale (S2.15a; ADR-223): the library's `typical` and `dense` at each size, one run after the other, in
a simhost of the given cores and memory, and what each run used.

Kept in $out/sim-scale/:
- runs/<scenario>-<size>/: each run's directory, with its `metrics/memory.csv` and `metrics/simhost.csv` and the boots
  in its `run.toml`;
- runs/<scenario>-<size>.log: its skein-sim journal; runs/<scenario>-<size>.consumed: what systemd logged each unit
  that stopped during the run consumed (CPU time, memory peak);
- recorded/: node 1's container's `memory.current`, `memory.peak` and `memory.stat`, and simhost's `/proc/meminfo`, at
  100 s of the first run, for skein-sim's unit tests;
- summary.md: each run's boots against the container template's start timeout, each node's memory, simhost's, the
  CPU's pressure and the asserts' verdicts; for each scenario, simhost's memory per node between two sizes, and what a
  line through them gives at 50 nodes.

Each run must end; its asserts are recorded, not required: CPU contention at a size is a finding.

params: sizes, cores, memory (the VM's MiB), names (the scenarios run), scenarios (the library's directory),
guest_files (guest_files.py, which reads a file or a long output whole).
"""

import itertools
import re
import runpy
import statistics
import tomllib
from collections import defaultdict
from collections.abc import Callable, Sequence
from datetime import timedelta
from pathlib import Path

guest_files = runpy.run_path(params["guest_files"])

OUT = "/tmp/sim-scale"
SIZES: list[int] = params["sizes"]
NAMES: list[str] = params["names"]
SCENARIOS = Path(params["scenarios"])
# skein-sim's exit statuses (ADR-127): every assert held, one did not; anything else is the run's own failure.
HELD, BROKEN = 0, 1
# The container template's start timeout, fixed for containers not declared in Nix (nixos-containers.nix, ADR-098).
START_TIMEOUT_S = 60.0
# Where simhost's systemd keeps the containers' cgroups (ADR-223).
SLICE = "/sys/fs/cgroup/machine.slice"
# When the recorded files are read: in the first run's judged window (90-210 s), its meshes formed.
RECORD_AT_S = 100
# The size 08 §2.5 runs locally, which the summary projects to.
LOCAL_SIZE = 50
MIB = 1 << 20
# systemd's time spans and sizes in its "Consumed" lines (format_timespan; format_bytes, in powers of 1024).
SPAN_UNITS = {"h": 3600.0, "min": 60.0, "s": 1.0, "ms": 1e-3, "us": 1e-6, "μs": 1e-6}
SIZE_UNITS = {"B": 1, "K": 1 << 10, "M": 1 << 20, "G": 1 << 30, "T": 1 << 40}


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def mib(value: float) -> str:
    return f"{value / MIB:.1f} MiB"


def now_s() -> float:
    """simhost's wall clock, in seconds."""
    return float(machine.succeed("date +%s.%N"))


def cpu_stalled_s() -> float:
    """How long some task waited for a CPU since boot (PSI: /proc/pressure/cpu's `some` line, its total in µs)."""
    some = machine.succeed("cat /proc/pressure/cpu").splitlines()[0]
    match = re.search(r"\btotal=(\d+)", some)
    assert some.startswith("some ") and match, some
    return int(match.group(1)) / 1e6


def used_now() -> int:
    """What simhost uses now: MemTotal less MemAvailable, in bytes (proc(5): kB are KiB)."""
    meminfo = dict(line.split(":", 1) for line in machine.succeed("cat /proc/meminfo").splitlines())
    kib = {key: int(meminfo[key].split()[0]) for key in ("MemTotal", "MemAvailable")}
    return (kib["MemTotal"] - kib["MemAvailable"]) * 1024


def span_s(text: str) -> float:
    """A systemd time span ("1min 2.345s") in seconds."""
    parts = re.findall(r"([0-9.]+)(h|min|ms|us|μs|s)", text)
    assert parts and "".join(f"{n}{u}" for n, u in parts) == text.replace(" ", ""), text
    return sum(float(n) * SPAN_UNITS[u] for n, u in parts)


def size_bytes(text: str) -> float:
    """A systemd size ("180.2M") in bytes."""
    match = re.fullmatch(r"([0-9.]+)([BKMGT])", text)
    assert match, text
    return float(match.group(1)) * SIZE_UNITS[match.group(2)]


def consumed(text: str) -> dict[str, tuple[float, float | None]]:
    """Each unit's CPU time and memory peak, as systemd logs them when it stops: "<unit>: Consumed <span> CPU time
    over <span> wall clock time, <size> memory peak, …" (systemd 262)."""
    units: dict[str, tuple[float, float | None]] = {}
    for line in text.splitlines():
        match = re.search(
            r"^(\S+): Consumed (.+?) CPU time(?: over .+? wall clock time)?(?:, (\S+) memory peak)?", line
        )
        if match:
            unit, cpu, peak = match.groups()
            units[unit] = (span_s(cpu), size_bytes(peak) if peak else None)
    return units


def spread(values: Sequence[float], show: Callable[[float], str] = mib) -> str:
    """The median and the most of `values`, each shown by `show`."""
    return f"median {show(statistics.median(values))}, most {show(max(values))}"


def seconds(value: float) -> str:
    return f"{value:.1f} s"


def record_files(node: int) -> None:
    """Copies a node's container's memory files and simhost's meminfo into recorded/, for skein-sim's unit tests."""
    cgroup = f"{SLICE}/container@skein-{node}.service"
    machine.succeed(
        f"mkdir -p {OUT}/recorded && cp {cgroup}/memory.current {cgroup}/memory.peak {cgroup}/memory.stat "
        f"/proc/meminfo {OUT}/recorded/"
    )


def run(name: str, size: int, record: bool) -> tuple[list[str], dict[str, float]]:
    """Runs a scenario at a size; returns its summary's lines and what the summary across sizes needs."""
    path = SCENARIOS / f"{name}.toml"
    duration = tomllib.loads(path.read_text())["duration_s"]
    label = f"{name}-{size}"
    out = f"{OUT}/runs/{label}"
    unit = f"scale-{label}"
    before = used_now()
    stalled, since = cpu_stalled_s(), now_s()
    # Kept once skein-sim exits, so its status and what it consumed can be read.
    machine.succeed(f"systemd-run --unit={unit} -p RemainAfterExit=yes skein-sim run {path} --nodes {size} --out {out}")
    if record:
        machine.wait_until_succeeds(f"grep -q '^start = ' {out}/run.toml", timeout=timedelta(minutes=10))
        machine.sleep(RECORD_AT_S)
        record_files(1)
    machine.wait_until_succeeds(
        f"systemctl show -p SubState --value {unit} | grep -qx -e exited -e failed",
        timeout=timedelta(seconds=duration, minutes=15),
    )
    status = int(machine.succeed(f"systemctl show -p ExecMainStatus --value {unit}"))
    machine.succeed(f"systemctl stop {unit}; systemctl reset-failed {unit} 2>/dev/null || true")
    until = now_s()
    stalled = cpu_stalled_s() - stalled
    machine.succeed(f"journalctl -u {unit} -o short-unix --no-pager > {out}.log")
    machine.succeed(f"journalctl --since=@{since} -o cat --no-pager | grep -F ': Consumed ' > {out}.consumed || true")
    assert status in (HELD, BROKEN), f"{label}: skein-sim exited {status}"
    recorded = tomllib.loads(guest_files["text"](machine, f"{out}/run.toml"))
    assert recorded.get("ending") == "elapsed", (label, recorded.get("ending"))

    setup = recorded["setup"]
    boots = {int(node): ms / 1000 for node, ms in setup["boot_ms"].items()}
    slowest = max(boots, key=boots.__getitem__)
    memory = rows(f"{out}/metrics/memory.csv")
    host = rows(f"{out}/metrics/simhost.csv")
    by_node: dict[int, list[dict[str, str]]] = defaultdict(list)
    for row in memory:
        by_node[int(row["node"])].append(row)
    assert sorted(by_node) == sorted(boots), f"{label}: every node's container has rows"

    def own(row: dict[str, str]) -> int:
        """What simhost cannot reclaim of a container (ADR-223 item 2): anon + shmem + kernel."""
        return int(row["anon_bytes"]) + int(row["shmem_bytes"]) + int(row["kernel_bytes"])

    last = [node_rows[-1] for node_rows in by_node.values()]
    total = int(host[0]["mem_total_bytes"])
    used = [total - int(row["mem_available_bytes"]) for row in host]
    units = consumed(guest_files["text"](machine, f"{out}.consumed"))
    containers = [value for unit_name, value in units.items() if unit_name.startswith("container@skein-")]
    verdicts = rows(f"{out}/report/asserts.csv")
    broken = sorted({row["assert"] for row in verdicts if row["verdict"] != "pass"})

    def at_end(column: str) -> str:
        return spread([int(row[column]) for row in last])

    own_end = spread([own(row) for row in last])
    own_most = spread([max(own(row) for row in node_rows) for node_rows in by_node.values()])
    peaks = spread([max(int(row["peak_bytes"]) for row in node_rows) for node_rows in by_node.values()])
    cache = sum(int(row["file_bytes"]) - int(row["shmem_bytes"]) for row in last)
    verdict = "held" if status == HELD else "NOT HELD: " + ", ".join(broken)
    boot_spread = f"median {statistics.median(boots.values()):.1f} s, slowest {boots[slowest]:.1f} s (node {slowest})"
    lines = [
        f"## {name} at {size} nodes: {verdict}\n",
        (
            f"- setup: {setup['took_ms'] / 1000:.1f} s; boots: {boot_spread}, "
            f"{boots[slowest] / START_TIMEOUT_S:.0%} of the template's {START_TIMEOUT_S:.0f} s"
        ),
        f"- each node, anon + shmem + kernel: at the end {own_end}; its most in the run {own_most}",
        (
            f"- each node at the end: anon {at_end('anon_bytes')}; shmem {at_end('shmem_bytes')}; kernel "
            f"{at_end('kernel_bytes')}; its memory.peak {peaks}"
        ),
        f"- page cache charged to the containers at the end (file - shmem, summed): {mib(cache)}",
        (
            f"- simhost (MemTotal {mib(total)}), MemTotal - MemAvailable: before the run {mib(before)}, at t = 0 "
            f"{mib(used[0])}, most {mib(max(used))}, at the end {mib(used[-1])}"
        ),
        f"- CPU: some task waited for one {stalled / (until - since):.0%} of the run's {until - since:.0f} s (PSI)",
    ]
    if containers:
        cpu = spread([cpu for cpu, _ in containers], seconds)
        peaks_logged = [peak for _, peak in containers if peak is not None]
        logged_peak = f", memory peak {spread(peaks_logged)}" if len(peaks_logged) == len(containers) else ""
        lines.append(f"- systemd's accounting of each container: CPU {cpu}{logged_peak}")
    for unit_name, what in (("wmediumd.service", "wmediumd"), (f"{unit}.service", "skein-sim")):
        if unit_name in units:
            cpu_s, peak = units[unit_name]
            lines.append(f"- {what}: CPU {cpu_s:.1f} s" + (f", memory peak {mib(peak)}" if peak is not None else ""))
    lines.append("")
    return lines, {"most": float(max(used)), "t0": float(used[0])}


machine.wait_for_unit("multi-user.target")
machine.succeed(f"mkdir -p {OUT}/runs")

summary = [f"# sim-scale: {params['cores']} vCPU, {params['memory']} MiB\n"]
usage: dict[tuple[str, int], dict[str, float]] = {}
for size in SIZES:
    for name in NAMES:
        with subtest(f"{name} at {size} nodes: the run ends"):
            lines, usage[(name, size)] = run(name, size, record=not usage)
            summary += lines
            machine.log("\n".join(lines))

summary.append("## simhost's memory per node\n")
for name in NAMES:
    for small, large in itertools.pairwise(SIZES):
        for key, what in (("most", "at its most"), ("t0", "at t = 0")):
            per_node = (usage[(name, large)][key] - usage[(name, small)][key]) / (large - small)
            at_local = usage[(name, large)][key] + (LOCAL_SIZE - large) * per_node
            summary.append(
                f"- {name}, {what}, {small} to {large} nodes: {mib(per_node)} a node; a line through both gives "
                f"{mib(at_local)} at {LOCAL_SIZE} nodes"
            )
summary.append("")

with subtest("the record"):
    machine.succeed(f"cat > {OUT}/summary.md << 'EOF'\n" + "\n".join(summary) + "\nEOF")
    # copy_from_machine copies through the driver's shared directory, which outlives a run of the driver: a copy left
    # there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")
