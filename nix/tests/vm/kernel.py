# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test kernel (S1.08, ADR-082): the VM boots linux-skein, its running configuration meets the requirements in
nix/pkgs/linux-skein/fragments, and each area works. Its cfg80211 is Skein's (ADR-109), from updates/, so the regulatory
checks run on it.

params: check_py (nix/pkgs/linux-skein/check.py), requirements (the fragments, as check.py reads them), kernel_release
and series (of the linux-skein the VM must boot), guest_files (guest_files.py, which reads a file or a long output
whole).
"""

import runpy
from datetime import timedelta

# The checker of checks.kernel-config (its functions; its main does not run).
kernel_check = runpy.run_path(params["check_py"])
guest_files = runpy.run_path(params["guest_files"])

machine.wait_for_unit("multi-user.target")
# Each wait below takes well under a second on a working kernel; a broken one fails in 30 s.

with subtest("the VM boots linux-skein and its configuration meets the requirements"):
    release = machine.succeed("uname -r").strip()
    assert release == params["kernel_release"], f"booted {release}"
    assert kernel_check["in_series"](release, params["series"]), release
    # Read whole (guest_files.py): an option the console dropped would read as unset and meet an "n" requirement.
    running = kernel_check["parse_config"](guest_files["output"](machine, "zcat /proc/config.gz").decode())
    failures = kernel_check["check"](params["requirements"], running)
    assert not failures, failures

with subtest("mac80211_hwsim (S1.08 acceptance)"):
    print(machine.succeed("modinfo mac80211_hwsim"))
    machine.succeed("modprobe mac80211_hwsim radios=2")
    phys = machine.succeed("ls /sys/class/ieee80211").split()
    assert len(phys) == 2, phys

with subtest("the loaded cfg80211 is Skein's, from updates/, out of tree (ADR-109)"):
    path = machine.succeed("modinfo -n cfg80211").strip()
    assert f"/lib/modules/{params['kernel_release']}/updates/" in path, path
    # The kernel taints a module built out of tree with O; the in-tree modules never carry it.
    taint = machine.succeed("cat /sys/module/cfg80211/taint").strip()
    assert "O" in taint, f"cfg80211 is not the out-of-tree module (taint {taint!r})"

with subtest("the signed regulatory database loads (05 §5.1)"):
    machine.succeed("iw reg set IT")
    machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=timedelta(seconds=30))
    regdb = machine.succeed("iw reg get")
    print(regdb)
    rule = [line for line in regdb.splitlines() if "(5470 - 5725" in line]
    assert len(rule) >= 1 and "DFS" in rule[0], rule
    machine.fail("dmesg | grep -q 'signature is missing/invalid'")

with subtest("nftables features of 04 §7 and §11"):
    machine.succeed("nft -f /etc/kernel-test/skein.nft")
    ruleset = machine.succeed("nft list ruleset")
    needles = (
        "table bridge skein",
        "ether type != { ip, arp }",
        "masquerade",
        "maxseg size set rt mtu",
        "socket cgroupv2",
    )
    for needle in needles:
        assert needle in ruleset, needle

with subtest("tc rate cap on egress (04 §7) and fq_codel"):
    # Any burst: the real one is tuned in T13.
    machine.succeed(
        "ip link add capped0 type dummy",
        "ip link set capped0 up",
        "tc qdisc add dev capped0 clsact",
        "tc filter add dev capped0 egress protocol ip flower ip_tos 0x60/0xfc action police rate 5mbit burst 64k drop",
        "tc qdisc replace dev capped0 root fq_codel",
    )
    filters = machine.succeed("tc filter show dev capped0 egress")
    assert "police" in filters and "5Mbit" in filters, filters
    assert "fq_codel" in machine.succeed("tc qdisc show dev capped0")

with subtest("bridge with multicast snooping and a permanent mdb entry (04 §8)"):
    machine.succeed(
        "ip link add br-test type bridge mcast_snooping 1",
        "ip link add port0 type dummy",
        "ip link set port0 master br-test",
        "ip link set br-test up",
        "ip link set port0 up",
        "bridge mdb add dev br-test port port0 grp 239.2.3.1 permanent",
    )
    assert "239.2.3.1" in machine.succeed("bridge mdb show dev br-test")

with subtest("network namespace with a veth pair (sim EUD, 08 §2)"):
    machine.succeed(
        "ip netns add eud",
        "ip link add eud0 type veth peer name eud1",
        "ip link set eud1 netns eud",
    )

with subtest("erofs on dm-verity (07 §5)"):
    machine.succeed(
        "mkdir -p /tmp/rootfs",
        "echo skein > /tmp/rootfs/hello",
        "mkfs.erofs /tmp/root.erofs /tmp/rootfs",
    )
    formatted = machine.succeed("veritysetup format /tmp/root.erofs /tmp/root.verity")
    root_hash = next(line.split()[-1] for line in formatted.splitlines() if line.startswith("Root hash:"))
    machine.succeed(
        f"veritysetup open /tmp/root.erofs root /tmp/root.verity {root_hash}",
        "mkdir -p /mnt/root",
        "mount -t erofs -o ro /dev/mapper/root /mnt/root",
    )
    assert machine.succeed("cat /mnt/root/hello").strip() == "skein"

with subtest("USB gadget: NCM in configuration 1, ECM fallback (07 §7.4), on dummy_hcd"):
    gadget = "/sys/kernel/config/usb_gadget/skein"
    machine.succeed(
        "modprobe dummy_hcd",
        "modprobe libcomposite",
        "mountpoint -q /sys/kernel/config || mount -t configfs none /sys/kernel/config",
        f"mkdir {gadget}",
        # Linux Foundation multifunction composite gadget: test IDs, not Skein's.
        f"echo 0x1d6b > {gadget}/idVendor",
        f"echo 0x0104 > {gadget}/idProduct",
        f"mkdir {gadget}/functions/ncm.usb0 {gadget}/functions/ecm.usb1",
        f"mkdir {gadget}/configs/c.1 {gadget}/configs/c.2",
        f"ln -s {gadget}/functions/ncm.usb0 {gadget}/configs/c.1/",
        f"ln -s {gadget}/functions/ecm.usb1 {gadget}/configs/c.2/",
        f"ls /sys/class/udc | head -n 1 > {gadget}/UDC",
    )
    assert machine.succeed(f"cat {gadget}/functions/ncm.usb0/ifname").strip() == "usb0"
    machine.succeed("ip link show usb0")
    # The host side of dummy_hcd enumerates the gadget in configuration 1 and binds cdc_ncm.
    machine.wait_until_succeeds("ls /sys/bus/usb/drivers/cdc_ncm | grep -q ':'", timeout=timedelta(seconds=30))

with subtest("watchdog: QEMU's i6300ESB (T27-VM)"):
    machine.wait_until_succeeds("test -e /sys/class/watchdog/watchdog0/identity", timeout=timedelta(seconds=30))
    identity = machine.succeed("cat /sys/class/watchdog/watchdog0/identity").strip()
    assert identity == "i6300ESB timer", identity

with subtest("PPS: a kernel-timer source stands in for the GNSS PPS"):
    machine.succeed("modprobe pps_ktimer")
    assert machine.succeed("cat /sys/class/pps/pps0/name").strip() == "ktimer"

with subtest("modules of the other areas load"):
    for module in ("mt7915e", "mt7996e", "ath12k", "pps_gpio", "at24", "i2c_dev", "snd_usb_audio", "usbhid", "evdev"):
        machine.succeed(f"modprobe {module}")
