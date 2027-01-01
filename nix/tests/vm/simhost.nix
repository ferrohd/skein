# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `simhost` (S2.01; ADR-088, ADR-090): the machine the simulator runs on, as
# nixosModules.simhost builds it. The script stands in for skein-sim: hwsim makes the radios at load
# (`skein.simhost.radios`) instead of skein-sim at run time, and the script writes wmediumd's
# configuration and a container's. `linuxSkein` (the package scope's, nix/pkgs) is the kernel the VM
# must boot. Script: simhost.py.
{
  pkgs,
  linuxSkein,
  simhostModule,
}:
let
  inherit (pkgs) lib;
  # Three nodes' radios, two each (08 §2.1).
  radios = 6;
  # The MAC hwsim gives the interface of radio i it makes at load: 02:00:00:00:<i>:00.
  macs = lib.genList (
    i: "02:00:00:00:${lib.fixedWidthString 2 "0" (lib.toLower (lib.toHexString i))}:00"
  ) radios;
  # wmediumd's configuration as skein-sim writes it (ADR-090): one station per radio, SNR mode.
  wmediumdConfig = pkgs.writeText "wmediumd.cfg" ''
    ifaces : { ids = [ ${lib.concatMapStringsSep ", " (mac: ''"${mac}"'') macs} ]; };
  '';
  # A minimal container system, started from its store path as skein-sim starts the sim nodes. No
  # DHCP: its network namespace has nothing to ask, and dhcpcd would hold the boot for 30 s.
  probe =
    (pkgs.nixos {
      boot.isContainer = true;
      networking = {
        hostName = "probe";
        useDHCP = false;
      };
      system.stateVersion = "26.11";
    }).config.system.build.toplevel;
in
pkgs.testers.runNixOSTest {
  name = "simhost";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ./lib/simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      inherit radios;
      # The script stands in for skein-sim, so the test builds no crate (ADR-162).
      package = null;
    };
  };

  testScript = import ./lib/script.nix ./simhost.py {
    inherit radios;
    wmediumd_config = "${wmediumdConfig}";
    probe = "${probe}";
    kernel = "${linuxSkein.kernel}";
    kernel_release = linuxSkein.kernel.modDirVersion;
    guest_files = "${./lib/guest_files.py}";
  };
}
