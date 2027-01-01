# ADR-223 A run's memory and boot times: each container's cgroup and simhost's memory each second, the boots in `run.toml`; the experiment `sim-scale`

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-110 (item 8) and ADR-111 (item 6): what the run's directory holds, two files in
  `metrics/` and a table in `run.toml`; 08 §2.6, §4; 12 §5 (S2.15 split into S2.15a, S2.15b and S2.15c)
- **Issue / PR:** #41 (S2.15a)

## Decision
Owner decisions while planning S2.15, 2027-01-01.
1. **S2.15 in three parts:** measuring, this ADR (S2.15a, #41); the lean sim node, each trim measured, and the
   nightly's simhost size from the measurement (S2.15b, #850); container boots at 50 nodes against the template's
   minute, batched only if the slowest takes over half of it, and the local 50-node run documented (S2.15c, #851).
2. **Each container's memory, from its cgroup,** in `metrics/memory.csv`: at t = 0 and each second, a row per node whose
   container runs, `t_s,node,current_bytes,peak_bytes,anon_bytes,file_bytes,shmem_bytes,kernel_bytes`.
   - **Where:** its unit's cgroup, `/sys/fs/cgroup/machine.slice/container@skein-<N>.service`: systemd's unified
     hierarchy, and the template's slice (`Slice=machine.slice`, `nixos-containers.nix`). It holds systemd-nspawn and
     every process of the container. The files: `cgroup.events`' `populated`, then `memory.current`, `memory.peak`, and
     `memory.stat`'s `anon`, `file`, `shmem` and `kernel`, in bytes as the kernel gives them.
   - **What each says** (the kernel's `Documentation/admin-guide/cgroup-v2.rst`): `current`, all the cgroup is
     charged; `peak`, the most since the cgroup was made, as the container started, so the boot's transient, which
     samples from t = 0 miss; `anon`, the processes' own memory; `file`, page cache, tmpfs and shared memory included;
     `shmem`, the tmpfs and shared memory within `file`; `kernel`, the kernel's memory on the cgroup's behalf (slab,
     stacks, page tables, per-CPU). The rest of `current` is socket buffers.
   - **What a node costs:** `anon + shmem + kernel`, what simhost cannot reclaim without swap, which its VM has none
     of; an upper bound, as `kernel` holds reclaimable slab too. `file − shmem` is page cache, reclaimable, and
     charged to the cgroup that first read a page ("Memory Ownership"): a store page every node reads counts once, at
     one node.
   - **A node whose container does not run** gives no row: its unit has no cgroup, or one without a live process
     (`cgroup.events`' `populated 0`, as when systemd has made it at the unit's start and runs nothing in it yet), or
     it goes away between its reads (no file, or kernfs's `ENODEV`). At t = 0 every container has booted (08 §2.3),
     so the recorder refuses to start, and the run ends, if a node's container does not run or cannot be read then.
3. **simhost's memory** in `metrics/simhost.csv`: at t = 0 and each second, `t_s,mem_total_bytes,mem_available_bytes`
   from `/proc/meminfo`'s `MemTotal` and `MemAvailable` (its `kB` are KiB, proc(5)). `MemTotal − MemAvailable` is
   what the run takes of the VM, whoever it is charged to: the containers, skein-sim, wmediumd, and the kernel's
   radios, stations and namespaces.
4. **Sampled as the metrics are** (ADR-111 items 5 and 7), by a recorder of its own:
   - every node's container, one after the other, then simhost, each row at the time its read returned;
   - on a thread of its own with a runtime of its own (ADR-157 item 3), its reads on that runtime's blocking pool,
     so a read never waits for a netlink dump and no dump for a read;
   - a read that fails is skipped, counted by kind and logged once a minute; only a cgroup that cannot be read at
     t = 0, or rows that cannot be written, end the run (`memory-failed`).
5. **The boots in `run.toml`,** written with t = 0:
   ```toml
   [setup]
   took_ms = 41234

   [setup.boot_ms]
   1 = 2345
   ```
   - `took_ms`: from the setup's start, the medium's, until the testbed was up.
   - `boot_ms`: each node's container, from the start of the boots, which start together (ADR-098 item 3), until its
     start job ended: what the template's `TimeoutStartSec` bounds (1 minute for a container not declared in Nix).
   - Whole milliseconds, those below each time, as `events.csv`'s `took_ms`, which holds a boot during the run
     (`node_up`, `reboot`; ADR-108). The `testbed up` log line says `took_ms` and `slowest_boot_ms` too.
6. **The experiment `sim-scale`:** the library's `typical` and `dense` at each of `sizes` nodes (5 and 20 by default),
   one run after the other, in a simhost of `cores` vCPUs and `memory` MiB.
   - **By default** the nightly's runner and budget: 4 vCPU (12 §3) and 11444 MiB, 12 GB (08 §1) rounded down in MiB,
     so no reading of "GB" exceeds it.
   - **Kept:** each run's directory and journal, what systemd logged that each unit stopping during the run consumed,
     and node 1's cgroup files and simhost's `meminfo` at 100 s of the first run, which the unit tests replay.
   - **Summarised** for each run: the setup and the slowest boot against the minute; each node's `anon + shmem +
     kernel` at the end and at its most, median and most, and its `peak`; the page cache charged to the containers;
     simhost's `MemTotal − MemAvailable` before the run, at t = 0 and at its most; the share of the run some task waited
     for a CPU (`/proc/pressure/cpu`'s `some total`); each container's, wmediumd's and skein-sim's CPU time and memory
     peak as systemd logs them when a unit stops (`Consumed … CPU time, … memory peak`); the asserts' verdicts.
   - **Across sizes,** for each scenario: simhost's memory per node between two sizes, and what a line through them
     gives at 50 nodes, a projection S2.15c checks.
   - **It fails only if a run does not end:** asserts that break under CPU contention at a size are a finding.

## Why
- **The cgroup:** the kernel charges a container's processes and its kernel objects to it, in counters read in
  microseconds. A process's RSS counts shared pages in every process that maps them, and misses the kernel's memory
  and tmpfs.
- **Not `memory.current` alone:** the containers share simhost's store, whose pages are charged to whichever
  container read them first. The split keeps what a node costs apart from what all share once.
- **`peak`:** the boot is the transient, and the recorders start at t = 0.
- **simhost's `MemAvailable`:** the budget is the VM's, and not everything a run makes is charged to a container.
- **Refusing to start:** at t = 0 every container is up, so a cgroup that is missing then is a wrong path, not a node
  off. Without the check, a path wrong by a character would give files with a header and no row.
- **A recorder of its own:** reads of another system, cgroupfs and procfs on simhost rather than netlink in a node's
  namespace, through a port of its own; its own thread, as every recorder (ADR-157 item 3).
- **`run.toml`:** the run's facts, once per run; one value per node needs no file of its own. Milliseconds, as the
  same measure of a boot in `events.csv`.
- **`typical` and `dense`:** K ≤ 8 and K ≈ 20 with CoT from every EUD bound the stations, originators and traffic a
  node holds (T11's two cases).
- **PSI and systemd's accounting:** the CPU's pressure says whether the vCPUs, not the memory, bound a size; both are
  read without code in skein-sim.

## Rejected alternatives
- **The experiment samples the cgroups itself** (Python in the VM test): only its runs would carry memory, not the
  nightly's artefacts (S2.16) or a local run's.
- **`memory.current` as a node's cost:** the store's page cache at the first node to read it.
- **PSS (`smem`):** it splits mapped pages fairly but misses tmpfs, the kernel's memory and unmapped cache, and costs a
  process per node per second.
- **`systemd-cgtop`, `machinectl status`:** `memory.current` again, as text.
- **The memory in the metrics' loop:** one loop for dumps in namespaces and reads on simhost; a slow dump would delay
  the memory's samples.
- **A `boots.csv`:** a row per node, once.
- **KSM or zram first:** KSM merges anonymous pages only, never page cache (the kernel's `admin-guide/mm/ksm.rst`);
  what no test sees goes first (S2.15b).

## Findings
`sim-scale` twice with its defaults (4 vCPU, 11444 MiB; Linux 7.4.0, systemd 262.2; 2027-01-01), the untrimmed sim
node. The host (32 threads) ran no other VM, but another session's Rust builds ran beside both runs (load average
6–11). Every assert held in all eight runs.
- **Each node's `anon + shmem + kernel`:** a median of 17.2–17.4 MiB at the end at 5 nodes and 17.3–18.1 MiB at 20,
  at most 22.9 MiB in a run: anon 11.5–11.6 MiB, kernel 4.7–5.6 MiB (dense's peers at 20 nodes add 0.7 MiB), shmem
  0.9 MiB. It does not grow with the size; only `kernel` follows the peers.
- **`memory.peak`,** the boot included: a median of 31–34 MiB. systemd's "memory peak" when a container stops,
  its shutdown included: a median of 37–45 MiB.
- **Page cache charged to the containers:** 42–53 MiB in all at 5 nodes, 168–173 MiB at 20.
- **simhost's `MemTotal − MemAvailable`** at its most: 551–569 MiB at 5 nodes, 898–966 MiB at 20, of 11123 MiB: 22–28
  MiB a node all told, and a line through both sizes gives 1554–1793 MiB at 50 nodes. 20 nodes use under 1 GiB of
  the 12-GB budget. skein-sim's memory peak is 8.5–38 MiB, wmediumd's 4.5–18 MiB.
- **What a run leaves:** before each of the four runs in one VM simhost used 403, 500, 529 and 722 MiB (427, 519,
  530 and 708 in the second), so about 300 MiB that `MemAvailable` does not count as free stayed after three runs.
  The nightly runs the library's 14 scenarios in a row (S2.16): where it goes is S2.15b's to find.
- **Boots:** at 5 nodes the slowest took 3.6–3.9 s, the setup 3.7–4.0 s. At 20 nodes the median was 11.4–13.2 s and
  the boots came in two groups: most within about 2 s of the median, the rest together much later, the slowest at 16.5
  and 17.1 s in the first run, 25.4 and 34.2 s (57 % of the minute) in the second, when the host was busier. In the
  second run the late group finished within 0.25 s of each other, after 12 s in which the console showed nothing but
  one container's start-job status. That container spent 16.8 s in `sshd-keygen` (NixOS makes a 4096-bit RSA host key
  at a fresh root's first boot) and 13.3 s in `systemd-user-sessions`. In a VM test journald forwards every line to
  the serial console (`test-instrumentation.nix`), which can hold writers back. Both are S2.15c's to settle, and the
  host key is a trim for S2.15b.
- **A started unit's empty cgroup:** in CI, `vm-sim-power` found a row of zeros for node 7 as its `node_up` began:
  systemd makes a unit's cgroup before it runs anything in it. So a container runs while its cgroup holds a live
  process (`populated`, item 2), not while the cgroup exists.
- **CPU:** some task waited for a CPU 2 % of each run at 5 nodes and 12–18 % at 20. At 20 nodes wmediumd took
  30–66 s of CPU in 231–251 s, skein-sim 15–31 s, each container 2.1–3.0 s.

## Consequences
- **Code:** `skein_sim::testbed::memory`: the recorder, its port (`Accounts`), the cgroup adapter (`Cgroups`) and its
  files, its errors' kinds enums with text forms (ADR-216); `lifecycle::up` times the setup and each boot,
  `output::RunDir::record_start` writes them; `PlayError::Memory`; `session::Paths` gains the slice and `meminfo`.
- **Crates:** none new.
- **Nix:** the experiment `sim-scale` (`nix/tests/vm/experiments/sim-scale.{nix,py}`, one file of the experiments' directory, ADR-221).
- **Tests:**
  - **unit:** the recorded files read, a missing key or a value that is no amount or flag refused, a cgroup missing,
    without a live process or gone between reads read as no row, one missing at t = 0 refused before any file is made, a read that fails skipped and
    logged by kind, the rows' text; the setup's time and each boot on a paused clock, and in `run.toml`, the nodes in
    order, kept as the ending is added and refused for a key that is no node.
  - **VM `sim-power`:** every node's rows from t = 0, none for node 7 while it is off; `simhost.csv` each second with
    the VM's `MemTotal`; `run.toml`'s setup and boots as the `testbed up` line gives them.
- **Plan text:** 08 §2.6, §4; 12 §5 (S2.15a–c; S2.16 and S2.17's dependencies).
- **Costs:** a thread, and four reads of cgroupfs per node each second.
- **Risks:** a kernel before 5.19 has no `memory.peak`; simhost runs `linuxPackages_latest`.

## Follow-up
- S2.15b (#850): each trim measured with `sim-scale`; the nightly's simhost size from the measured peak.
- S2.15c (#851): `sim-scale` at 50 nodes in the plan's local simhost; batched boots if the slowest takes over 30 s.
- #665 (S3.02f) moves the recorders onto skein-runtime's supervision: this one too.
