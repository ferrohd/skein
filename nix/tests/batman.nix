# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `batman` (S1.09, ADR-082): the pinned batman-adv module is loaded at boot from updates/,
# shadowing the stock in-tree module; batctl and the module report the pinned release; the module
# has the features 04 §5 uses; two nodes in network namespaces form a B.A.T.M.A.N. V mesh over veth.
{ pkgs, modules }:
let
  pin = import ../pkgs/batman-adv/version.nix;
in
pkgs.testers.runNixOSTest {
  name = "batman";
  nodes.machine.imports = modules;

  testScript =
    { nodes, ... }:
    let
      # The kernel the machine boots, whichever module selects it.
      kernelRelease = nodes.machine.boot.kernelPackages.kernel.modDirVersion;
    in
    ''
      machine.wait_for_unit("multi-user.target")

      with subtest("loaded at boot by systemd-modules-load, before any batadv interface exists"):
          machine.succeed("systemctl is-active systemd-modules-load.service")
          machine.succeed("test -d /sys/module/batman_adv")
          assert machine.succeed("ip -o link show type batadv").strip() == ""

      with subtest("batctl -v shows the pinned version (S1.09 acceptance)"):
          version = machine.succeed("batctl -v").strip()
          assert version == "batctl ${pin.version} [batman-adv: ${pin.version}]", version

      with subtest("the loaded module is the pinned one from updates/ (S1.09 acceptance)"):
          path = machine.succeed("modinfo -n batman_adv").strip()
          assert "/lib/modules/${kernelRelease}/updates/" in path, path
          assert machine.succeed("cat /sys/module/batman_adv/version").strip() == "${pin.version}"
          loaded = machine.succeed("cat /sys/module/batman_adv/srcversion").strip()
          assert loaded == machine.succeed(f"modinfo -F srcversion {path}").strip(), loaded

      with subtest("the stock in-tree module is shadowed, not removed"):
          tree = "/run/booted-system/kernel-modules/lib/modules/${kernelRelease}/kernel/net/batman-adv"
          in_tree = machine.succeed(f"find {tree} -name 'batman-adv.ko*'").strip()
          assert in_tree, "in-tree module present"
          # The in-tree module reports the kernel release as its version.
          assert machine.succeed(f"modinfo -F version {in_tree}").strip() == "${kernelRelease}"

      with subtest("two nodes form a B.A.T.M.A.N. V mesh over veth"):
          # Test addresses from TEST-NET-1 (RFC 5737), inside private network namespaces.
          machine.succeed(
              "ip netns add a",
              "ip netns add b",
              "ip link add va type veth peer name vb",
              "ip link set va netns a",
              "ip link set vb netns b",
          )
          for ns, dev, address in (("a", "va", "192.0.2.1"), ("b", "vb", "192.0.2.2")):
              machine.succeed(
                  f"ip -n {ns} link add bat0 type batadv ra BATMAN_V",
                  f"ip -n {ns} link set {dev} master bat0",
                  f"ip -n {ns} link set {dev} up",
                  f"ip -n {ns} link set bat0 up",
                  f"ip -n {ns} address add {address}/24 dev bat0",
              )
          assert "bat0: BATMAN_V" in machine.succeed("ip netns exec a batctl ra")
          machine.wait_until_succeeds("ip netns exec a batctl meshif bat0 neighbors | grep -q va", timeout=30)
          # Bridge loop avoidance (on, as in 04 §5) drops broadcasts, ARP included, for three 10-s
          # periods after bat0 starts (#164), so the first ping takes about 30 s.
          machine.wait_until_succeeds("ip netns exec a ping -c 1 -W 1 192.0.2.2", timeout=60)

      with subtest("the module has the features 04 §5 uses"):
          # A compiled-out feature ignores the setting and is missing when read back, so each one is
          # set and read back: DAT, bridge loop avoidance, multicast, fragmentation, aggregation, no
          # bonding.
          for setting, value, shown in (
              ("dat", "1", "enabled"),
              ("bl", "1", "enabled"),
              ("mm", "1", "enabled"),
              ("f", "1", "enabled"),
              ("ag", "1", "enabled"),
              ("b", "0", "disabled"),
          ):
              machine.succeed(f"ip netns exec a batctl meshif bat0 {setting} {value}")
              read = machine.succeed(f"ip netns exec a batctl meshif bat0 {setting}").strip()
              assert read == shown, f"{setting}: {read!r}"
    '';
}
