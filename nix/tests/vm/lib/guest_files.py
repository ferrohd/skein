# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""A guest's files and long command outputs, read whole through the test driver's shared directory (#608, ADR-166).

The VM tests load it with runpy from params["guest_files"], as they load node_state.py, for a guest file that can grow
(a CSV, a log, a capture, a configuration listing the nodes) or a long command output; a value of one line stays on
`succeed`. They use it until the flake's nixpkgs has a test driver that cannot lose console output (ADR-166, #617).

`succeed`'s output can come back shortened with exit status 0: the driver runs each command as
`bash -c CMD | (base64 -w 0; echo)` on the guest's backdoor shell, a QEMU virtconsole (/dev/hvc0), and reads until a
chunk ends in a newline. QEMU drops console data
instead of holding it back when the driver's socket is full (hw/char/virtio-console.c, flush_buf) and hands the buffer
back to the guest as consumed (hw/char/virtio-serial-bus.c, do_flush_queued_data); the guest's tty writes in pieces of
2048 bytes (drivers/tty/tty_io.c). Whole pieces of the base64 vanish and the rest still decodes. What the socket's
buffer holds is safe, and more can be lost whenever the driver falls behind:
- sim-traffic's probe-delivered.svg, 119 KB, came back cut at 75 × 2048 characters of base64 (#608, a local run on
  2026-12-26);
- a driver whose first read of a 1 MB output started 5 s late got its first 60 pieces and the last, 92,224 bytes, with
  exit status 0, three runs of three (nixpkgs c11a2397, QEMU 11.1.2, net.core.wmem_default 212992; 2026-12-27).
`output` has the guest write a command's output into the shared directory instead (virtiofs, which does not go through
the console) and checks the host's copy against the guest's by its SHA-256; `file`, `text` and `rows` read a file
with it. nixpkgs PR #591743 would move the shell to a virtio serial port, which QEMU holds back instead.
"""

import csv
import hashlib
import shlex
import tempfile
from datetime import timedelta
from pathlib import Path
from typing import Protocol

# Where the guest mounts the driver's shared directory, the machine's shared_dir on the host: the `shared` directory of
# nixpkgs' nixos/modules/virtualisation/qemu-vm.nix.
GUEST_SHARED = "/tmp/shared"


class Machine(Protocol):
    """What `output` needs of the test driver's machine."""

    shared_dir: Path

    def succeed(self, *commands: str, timeout: timedelta | None = None) -> str: ...


def output(machine: Machine, command: str) -> bytes:
    """What a shell command writes to its standard output, whole. A command that fails fails the test, as with
    `succeed`, which runs it under `set -euo pipefail`."""
    # A fresh directory, removed on return: a driver run by hand keeps the shared directory between runs
    # (nix/flake/experiments.nix), so a fixed name could read an earlier run's copy, and the copies would pile up.
    with tempfile.TemporaryDirectory(dir=machine.shared_dir) as shared:
        copy = shlex.quote(f"{GUEST_SHARED}/{Path(shared).name}/out")
        # The copy's digest, not the source's: skein-sim still appends to some of its files while they are read.
        digest = machine.succeed(f"( {command} ) > {copy}; sha256sum {copy}").split()[0]
        data = (Path(shared) / "out").read_bytes()
    assert hashlib.sha256(data).hexdigest() == digest, (
        f"`{command}`: the host's copy, {len(data)} B, is not the guest's"
    )
    return data


def file(machine: Machine, path: str) -> bytes:
    """The guest's file at `path`, whole."""
    return output(machine, f"cat {shlex.quote(path)}")


def text(machine: Machine, path: str) -> str:
    """The guest's file at `path`, whole, as UTF-8 text."""
    return file(machine, path).decode()


def rows(machine: Machine, path: str) -> list[dict[str, str]]:
    """The rows of the guest's CSV file at `path`, whole, by its header's names."""
    return list(csv.DictReader(text(machine, path).splitlines()))
