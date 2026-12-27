# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test simhost (S2.01; ADR-088, ADR-090): the machine the simulator runs on. It boots linux-skein with the pinned
batman-adv and the patched mac80211_hwsim (channels=1) in country IT, and gives skein-sim what it uses per scenario:
the wmediumd unit, which runs the configuration skein-sim writes, and NixOS containers started from a system path. The
script stands in for skein-sim.

params: radios (hwsim makes them at load), wmediumd_config (a configuration for those radios), probe (a container
system), kernel and kernel_release (linux-skein's store path and release), guest_files (guest_files.py, which reads a
file or a long output whole).
"""

import runpy
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

RADIOS = params["radios"]
CONFIG = "/run/wmediumd/wmediumd.cfg"
SOCKET = "/var/run/wmediumd.sock"
# What mac80211_hwsim logs when the registered wmediumd's socket closes; without a registration it logs nothing.
FALLBACK = "switching to perfect channel medium"
# A marker in the kernel log, so the fallback check reads only what came after it.
MARKER = "skein-simhost-wmediumd"


def start_wmediumd() -> None:
    # The start job ends only once wmediumd listens (ADR-096): the socket is there at once.
    machine.succeed("systemctl start wmediumd", f"test -S {SOCKET}")


def kernel_log_since_marker() -> str:
    return machine.succeed(f"dmesg | sed -n '/{MARKER}/,$p'")


machine.wait_for_unit("multi-user.target")

with subtest(
    "simhost boots linux-skein with the pinned batman-adv, Skein's cfg80211 and the patched hwsim, from updates/"
):
    release = machine.succeed("uname -r").strip()
    assert release == params["kernel_release"], release
    booted = machine.succeed("readlink -f /run/booted-system/kernel").strip()
    assert booted.startswith(params["kernel"] + "/"), f"booted {booted}, not linux-skein"
    for module in ("batman_adv", "cfg80211", "mac80211_hwsim"):
        path = machine.succeed(f"modinfo -n {module}").strip()
        assert f"/lib/modules/{release}/updates/" in path, (module, path)
        # The kernel taints a module built out of tree with O; the in-tree modules never carry it.
        taint = machine.succeed(f"cat /sys/module/{module}/taint").strip()
        assert "O" in taint, f"{module} is not the out-of-tree module (taint {taint!r})"

with subtest(f"hwsim made {RADIOS} radios at load, without channel contexts (channels=1, 08 §2.2)"):
    for name, expected in (("radios", RADIOS), ("channels", 1)):
        value = machine.succeed(f"cat /sys/module/mac80211_hwsim/parameters/{name}").strip()
        assert value == str(expected), f"{name}={value}, expected {expected}"
    phys = [
        line for line in guest_files["output"](machine, "iw phy").decode().splitlines() if line.startswith("Wiphy ")
    ]
    assert len(phys) == RADIOS, phys

with subtest("the regulatory domain is IT, from the stock regdb (08 §2.1)"):
    machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=timedelta(seconds=30))

with subtest("wmediumd waits for skein-sim: not started at boot, and no start without a configuration"):
    machine.fail("systemctl is-active --quiet wmediumd")
    machine.fail("systemctl start wmediumd")
    assert machine.succeed("systemctl show -p AssertResult --value wmediumd").strip() == "no"

with subtest("a configuration wmediumd refuses fails the start instead of a unit that dies after it (ADR-096)"):
    machine.succeed(f"echo 'ifaces : {{' > {CONFIG}", f"chmod 0600 {CONFIG}")
    machine.fail("systemctl start wmediumd")
    machine.succeed("systemctl reset-failed wmediumd", f"rm {CONFIG}")

with subtest("with its configuration written, wmediumd takes over the medium; its socket is root's alone"):
    machine.succeed(f"install -m 0600 {params['wmediumd_config']} {CONFIG}")
    machine.succeed(f"echo {MARKER} > /dev/kmsg")
    start_wmediumd()
    owner, mode = machine.succeed(f"stat -L -c '%U %a' {SOCKET}").split()
    assert owner == "root" and int(mode, 8) & 0o077 == 0, (owner, mode)
    journal = machine.succeed("journalctl -o cat -u wmediumd")
    assert f"#_if = {RADIOS}" in journal, journal
    for station in range(RADIOS):
        assert f"Added station {station}:" in journal, journal

with subtest("stopping wmediumd removes its socket and hands the radios back to the perfect medium"):
    assert FALLBACK not in kernel_log_since_marker(), "the medium fell back while wmediumd ran"
    machine.succeed("systemctl stop wmediumd")
    machine.succeed(f"test ! -e {SOCKET}")
    # The fallback shows that wmediumd had registered with hwsim.
    machine.wait_until_succeeds(
        f"dmesg | sed -n '/{MARKER}/,$p' | grep -qF '{FALLBACK}'", timeout=timedelta(seconds=30)
    )

with subtest("a wmediumd that dies stays down: no restart behind skein-sim's back"):
    start_wmediumd()
    machine.succeed("systemctl kill --signal=KILL wmediumd")
    machine.wait_until_succeeds("systemctl is-failed --quiet wmediumd", timeout=timedelta(seconds=30))
    machine.sleep(duration=timedelta(seconds=3))
    assert machine.succeed("systemctl show -p NRestarts --value wmediumd").strip() == "0"
    machine.succeed("systemctl is-failed --quiet wmediumd", "systemctl reset-failed wmediumd")

with subtest("a container starts from a system path, with a network namespace of its own (ADR-090)"):
    machine.succeed(
        "mkdir -p /etc/nixos-containers",
        f"printf 'PRIVATE_NETWORK=1\\nSYSTEM_PATH=%s\\n' {params['probe']} > /etc/nixos-containers/probe.conf",
    )
    machine.succeed("systemctl start container@probe")
    links = machine.succeed("nixos-container run probe -- /run/current-system/sw/bin/ip -o link show")
    names = {line.split(": ")[1].split("@")[0] for line in links.splitlines()}
    assert names == {"lo"}, links
