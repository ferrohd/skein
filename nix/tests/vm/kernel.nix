# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `kernel` (S1.08, ADR-082): the VM boots linux-skein, its running configuration meets the
# requirements in nix/pkgs/linux-skein/fragments, and each area works: mac80211_hwsim (the task's
# acceptance), Skein's cfg80211 from updates/ (ADR-109), the signed regulatory database, the nftables and tc features of 04 §7/§11, bridge
# multicast snooping, erofs on dm-verity, an NCM + ECM USB gadget, the VM watchdog and PPS.
# `linuxSkein` (the package scope's, nix/pkgs) is what the VM must boot; `kernelModule`, enabled, selects
# it.
# Script: kernel.py.
{
  pkgs,
  linuxSkein,
  kernelModule,
}:
pkgs.testers.runNixOSTest {
  name = "kernel";
  imports = [ ./lib/defaults.nix ];
  nodes.machine =
    { pkgs, ... }:
    {
      imports = [ kernelModule ];
      skein.kernel.enable = true;
      # QEMU's i6300ESB, the watchdog of the VM tests (fragments/watchdog.nix).
      virtualisation.qemu.options = [ "-device i6300esb" ];
      # The stock signed wireless-regdb in /lib/firmware (05 §5.1).
      hardware.wirelessRegulatoryDatabase = true;
      environment.systemPackages = with pkgs; [
        iw
        nftables
        erofs-utils
        cryptsetup
      ];
      # Kernel features of the rules in 04 §7 and §11 (illustrative there, final in WP2): bridge
      # prerouting DSCP rewrite, only IPv4 and ARP across bat0 (ADR-180), DHCP and mDNS limits, ARP
      # match, cgroup match, conntrack, the MSS clamp and NAT masquerade. The chains are named
      # `forward`, as in 04 since #160 (`fwd` is an nft keyword).
      environment.etc."kernel-test/skein.nft".text = ''
        table bridge skein {
          chain pre {
            type filter hook prerouting priority -200; policy accept;
            iifname "usb0" ip daddr 239.73.16.0/24 ip dscp set cs6 accept
            iifname "usb0" ip6 dscp != cs0 ip6 dscp set cs0
          }
          chain forward {
            type filter hook forward priority 0; policy accept;
            iifname "bat0" ether type != { ip, arp } drop
            oifname "bat0" ether type != { ip, arp } drop
            arp daddr ip 10.73.255.254 drop
            oifname "bat0" udp dport { 67, 68 } drop
            iifname "usb0" oifname "bat0" udp dport 5353 limit rate over 10/second drop
          }
        }
        table inet skein {
          chain out {
            type filter hook output priority 0; policy accept;
            socket cgroupv2 level 1 "system.slice" ip dscp set cs1
          }
        }
        table inet skein_gw {
          chain input {
            type filter hook input priority 0; policy accept;
            iifname "wan0" ct state established,related accept
          }
          chain forward {
            type filter hook forward priority 0; policy accept;
            tcp flags syn tcp option maxseg size set rt mtu
          }
          chain post {
            type nat hook postrouting priority srcnat; policy accept;
            oifname "wan0" masquerade
          }
        }
      '';
    };

  testScript = import ./lib/script.nix ./kernel.py {
    check_py = "${../../pkgs/linux-skein/check.py}";
    guest_files = "${./lib/guest_files.py}";
    inherit (linuxSkein) requirements series;
    kernel_release = linuxSkein.kernel.modDirVersion;
  };
}
