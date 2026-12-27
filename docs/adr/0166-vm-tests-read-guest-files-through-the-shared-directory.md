# ADR-166 VM tests read growing guest files and long outputs through the driver's shared directory, until the test driver stops losing console output

- **Status:** Accepted
- **Date:** 2026-12-27
- **Amends / supersedes:** —
- **Issue / PR:** #608, #613; the upstream condition is tracked in #617

## Decision
Owner decisions on #608 and while planning #613.
1. **What goes through the helper:** a VM test reads a guest file that can grow (a CSV, a log, a capture, a
   configuration listing the nodes) or a long command output with `nix/tests/vm/guest_files.py`, never from
   `succeed`'s output. A value of one line (a sysfs file, a phy's name), `run.toml`, fixed small tables
   (`agg_status`, `/proc/net/netlink`) and short or filtered journals stay on `succeed`.
2. **How it reads:** `output(machine, command)` makes a fresh directory in the driver's shared directory
   (`machine.shared_dir` on the host, `/tmp/shared` in the guest, virtiofs), has the guest write the command's
   output there, and checks the host's copy against `sha256sum` of that copy taken in the guest; `file`, `text` and
   `rows` read a file with it. The directory is removed after the read. Tests load the helper with runpy from
   `params["guest_files"]`, as `node_state.py`.
3. **Until upstream fixes the driver:** the helper is used until the flake's nixpkgs has a test driver that cannot lose
   console output: NixOS/nixpkgs#591743 (the backdoor shell on a virtio serial port, which QEMU throttles instead of
   dropping), or an equivalent fix (the driver checking the length of what it read). Then a new ADR supersedes this
   one, and the helper and the convention go. #617 tracks it.
4. **No nixpkgs patch is carried** in the meantime.

## Why
- **The loss** (#608): the driver runs each command as `bash -c CMD | (base64 -w 0; echo)` on the backdoor shell, a
  QEMU `virtconsole` (`/dev/hvc0`), and reads until a chunk ends in a newline (nixpkgs `c11a2397`,
  `nixos/lib/test-driver/src/test_driver/machine/__init__.py`, :1203-1217, :1254-1301).
  - QEMU 11.1.2 drops console data instead of throttling when the driver's socket is full (`hw/char/virtio-console.c`,
    `flush_buf`: "silently dropping console data on EAGAIN"), and `hw/char/virtio-serial-bus.c`'s
    `do_flush_queued_data` hands the buffer back to the guest as consumed. Only non-console ports are throttled.
  - The guest's tty writes in pieces of 2048 bytes (`drivers/tty/tty_io.c`). 2048 is a multiple of 4, so the rest of
    the base64 still decodes; the closing newline is its own write and still arrives; the exit status is 0.
- **Seen and reproduced:**
  - `sim-traffic`'s `probe-delivered.svg` (119 KB) came back cut at 75 × 2048 characters of base64, which gives
    exactly its "unclosed token: line 1278, column 0" (#608, a local run on 2026-12-26);
  - a plain NixOS test whose driver reads a 1 MB output 5 s late gets 92,224 bytes with exit status 0, three runs of
    three; without the delay, all of it (nixpkgs `c11a2397`, QEMU 11.1.2, guest Linux 6.18.68, host
    `net.core.wmem_default` 212992; 2026-12-27).
- **What a missing piece does:** whatever the socket's buffer holds is safe; more can be lost whenever the driver falls
  behind. Some checks fail spuriously on a torn file (a plot, a JSON line); others pass silently: a kernel option whose
  `CONFIG_X=y` line is missing reads as unset and meets a `no` requirement, two of them regulatory; "no key refused"
  in wpa_supplicant's log; "no interfaces while off" in `sim-power`.
- **The shared directory:** virtiofs (`qemu-vm.nix`'s `shared` directory) does not go through the console, and the
  SHA-256 of the guest's copy proves on every read that the file arrived whole. The copy is hashed, not the source:
  skein-sim still appends to some files while they are read.
- **The same workaround elsewhere:** lhns/ceph-nix#112 reads through the shared directory; WitteShadovv/nails#358
  writes to a file and checks its `sha256sum`.
- **Upstream:** no nixpkgs issue reports it; nixpkgs master `997267ec` (2026-12-27) still has the `virtconsole`.
  #591743 is open with a merge conflict, and its author knew of no concrete case; the case and the reproducer go there
  (#617).

## Rejected alternatives
- **Carrying #591743 as a local patch** of the driver and `test-instrumentation.nix`: fixes every read at once, but
  changes the shell every VM test runs on and depends on a patch with a merge conflict.
- **Patching the driver to check the output's length:** turns the loss into an error, but a test then fails at random
  instead of reading whole.
- **Documenting a size limit:** the limit depends on the host's socket buffer and the driver's load.
- **`grep` in the guest instead of reading:** works for presence checks only, and moves the tests' Python patterns into
  shell strings.
- **The helper for every read, one-line values too:** the rule would be simpler to check, but a one-line value cannot
  lose a piece of 2048 bytes.

## Consequences
- **Code:** `nix/tests/vm/guest_files.py` (#608); every VM test and experiment that reads a growing file or a long
  output loads it (#608: `sim-traffic`; #613: the others).
- **Docs:** AGENTS.md (Python) and 08 §4 state the rule and cite this ADR.
- **Follow-up:** #617, until the driver is fixed upstream and our nixpkgs has it.
