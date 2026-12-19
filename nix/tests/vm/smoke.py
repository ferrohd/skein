# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test smoke (S0.07): the guest boots, and reports whether KVM accelerates it (execution plan risk E-1).

params: require_kvm (fail unless the guest runs on KVM).
"""

machine.wait_for_unit("multi-user.target")
virt = machine.succeed("systemd-detect-virt || true").strip()
print(f"guest virtualisation: {virt}")
if params["require_kvm"]:
    assert virt == "kvm", f"expected KVM acceleration, got {virt!r}"
