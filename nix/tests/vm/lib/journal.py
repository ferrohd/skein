# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""A unit's journal in the VM tests (#997, #999, ADR-166): a line waited for in the guest, the journal read whole.

journald reads a unit's output on its own schedule, so a line the unit wrote can reach the journal after the unit
stopped or failed. A test that reads the journal once, right after a stop, can miss the last lines: a line it needs is
missing at random, and a line it must not find is missing whether or not the unit wrote it. So a test waits in the
guest for each line it needs, with `grep -q`, whose status alone comes back (ADR-166 keeps a log that grows off
`succeed`'s output), and reads the journal whole, through guest_files.py's `output`, only once what it checks has been
written:
- `wait`: a line matching a pattern, in the unit's journal or in one invocation's lines (a unit run again keeps the
  earlier runs'), `invocation` being the unit's current one;
- `line`: the one line matching a pattern, once it is in, which `succeed` returns whole; a second match fails;
- `wait_for_end`: skein-sim's last line, `report in …` ([`END`]). skein-sim writes it at exit, after every warning of
  the run, into the same stream (systemd-run's stderr is its stdout's), so once it is in, a line missing from the
  journal was never written, unless journald's rate limit dropped it: a run with such a check starts with
  `-p LogRateLimitIntervalSec=0`;
- `read`: the journal whole as it is, once the test waited for a line written after what it reads.

Scripts load it as they load guest_files.py, from params["journal"].
"""

import shlex
from collections.abc import Callable
from datetime import timedelta
from pathlib import Path
from typing import Protocol

# skein-sim's last line of a run that ends: where its report is (`judge` in crates/skein-sim/src/main.rs).
END = r"^report in "

# How long a wait lasts before it fails: as long as a testbed may take to come up, the longest wait these scripts had
# before sharing this one (#999).
TIMEOUT = timedelta(seconds=180)


class Machine(Protocol):
    """What a journal needs of the test driver's machine, and guest_files.py's `output` with it."""

    shared_dir: Path

    def succeed(self, *commands: str, timeout: timedelta | None = None) -> str: ...

    def wait_until_succeeds(self, command: str, timeout: timedelta = ...) -> str: ...


class Journal:
    """The journal of `unit` on `machine`, read whole with `output`, guest_files.py's."""

    def __init__(self, machine: Machine, unit: str, output: Callable[[Machine, str], bytes]) -> None:
        self.machine = machine
        self.unit = unit
        self.output = output

    def invocation(self) -> str:
        """The unit's current invocation, whose lines alone `wait` can read. A stopped transient unit has none left; a
        failed one keeps it until `systemctl reset-failed`."""
        return self.machine.succeed(f"systemctl show -p InvocationID --value {shlex.quote(self.unit)}").strip()

    def wait(self, pattern: str, invocation: str | None = None, timeout: timedelta = TIMEOUT) -> None:
        """Waits until the journal, or `invocation`'s lines alone, has a line matching the extended regex `pattern`."""
        self.machine.wait_until_succeeds(
            f"{self._journalctl(invocation)} | grep -qE {shlex.quote(pattern)}", timeout=timeout
        )

    def line(self, pattern: str) -> str:
        """The one line matching the extended regex `pattern`, once it is in. A second match fails the test: a caller
        parses one line."""
        self.wait(pattern)
        lines = self.machine.succeed(f"{self._journalctl(None)} | grep -E {shlex.quote(pattern)}").splitlines()
        assert len(lines) == 1, (pattern, lines)
        return lines[0]

    def wait_for_end(self) -> None:
        """Waits until skein-sim's last line is in: every line it wrote before is in the journal."""
        self.wait(END)

    def read(self) -> str:
        """The journal, whole, as it is now."""
        return self.output(self.machine, self._journalctl(None)).decode()

    def _journalctl(self, invocation: str | None) -> str:
        """The command that writes the unit's journal, or `invocation`'s lines alone, a message per line."""
        lines = f"-u {shlex.quote(self.unit)}" if invocation is None else f"_SYSTEMD_INVOCATION_ID={invocation}"
        return f"journalctl {lines} -o cat"
