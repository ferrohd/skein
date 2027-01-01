# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `wmediumd` (S1.11, S2.18–S2.20, S2.02b, S2.14c; ADR-063, ADR-087–ADR-089, ADR-096, ADR-204): the
# simulator's medium. The pinned Mininet-WiFi fork of wmediumd, with Skein's patches, mediates the frames
# of the simulator's patched mac80211_hwsim radios (channels=1, 08 §2.1). Its wserver socket changes a
# link at runtime in each of its three modes: SNR_UPDATE and ONE_WAY_SNR_UPDATE, ERRPROB_UPDATE and
# POSITION_UPDATE (08 §2.3); ONE_WAY_GRAY_UPDATE makes a direction gray in any mode, losing its unicast
# data frames while broadcasts and unicast management frames pass (ADR-204). Rate control follows the
# SNR at HT and VHT rates in the 04 §4.1 configuration, keeps learning under Block Ack sessions, and
# unicast management frames follow the link. With one medium per band a busy mesh5 link no longer
# delays mesh24's frames (#211).
# Nodes A and B form an open HT 802.11s mesh on channel 11 from two network namespaces, so their frames
# cross the medium; node C is on channel 6. Nodes D and E run Skein's wpa_supplicant with the 04 §4.1
# configuration: mesh24 on 1+5 and mesh5 on the DFS pair 100+104. Script: wmediumd.py; wserver
# client: wserver.py.
{
  pkgs,
  lib,
  # linux-skein and the simulator's mac80211_hwsim.
  kernelModule,
  hwsimModule,
  wmediumd,
  wpaSupplicant,
}:
let
  # wmediumd knows a station by its interface MAC: the 04 §9 MACs of nodes 1-5.
  stations = {
    a = "02:73:00:01:00:24";
    b = "02:73:00:02:00:24";
    c = "02:73:00:03:00:24";
    d24 = "02:73:00:04:00:24";
    e24 = "02:73:00:05:00:24";
    d5 = "02:73:00:04:00:05";
    e5 = "02:73:00:05:00:05";
  };
  # Their order in wmediumd's station list.
  order = [
    "a"
    "b"
    "c"
    "d24"
    "e24"
    "d5"
    "e5"
  ];
  ids = "ids = [ ${lib.concatMapStringsSep ", " (name: ''"${stations.${name}}"'') order} ];";
  # A-B and its neighbour C at 30 dB, the 04 §4.1 meshes of D and E at 40 dB.
  links = "( (0, 1, 30), (0, 2, 30), (1, 2, 30), (3, 4, 40), (5, 6, 40) )";
  # One configuration per mode; the mode decides which updates wmediumd accepts.
  configs = {
    snr = pkgs.writeText "wmediumd-snr.cfg" ''
      ifaces : {
        ${ids}
        links = ${links};
      };
    '';
    # The same with one medium per band, as skein-sim writes it (ADR-096): 2.4 GHz a, b, c, d24, e24;
    # 5 GHz d5, e5.
    snr-bands = pkgs.writeText "wmediumd-snr-bands.cfg" ''
      ifaces : {
        ${ids}
        links = ${links};
        medium_array = ( (0, 1, 2, 3, 4), (5, 6) );
      };
    '';
    errprob = pkgs.writeText "wmediumd-errprob.cfg" ''
      ifaces : { ${ids} };
      model : {
        type = "prob";
        default_prob = 0.0;
        links = ( (0, 1, 0.0) );
      };
    '';
    # Positions in metres, x/y/z (the fork's README shows two coordinates, which do not load).
    path_loss = pkgs.writeText "wmediumd-path-loss.cfg" ''
      ifaces : { ${ids} };
      model : {
        type = "path_loss";
        positions = ( (0.0, 0.0, 0.0), (10.0, 0.0, 0.0), (0.0, 10.0, 0.0), (0.0, 0.0, 1.0),
          (10.0, 0.0, 1.0), (0.0, 0.0, 2.0), (10.0, 0.0, 2.0) );
        tx_powers = ( 20.0, 20.0, 20.0, 20.0, 20.0, 20.0, 20.0 );
        model_name = "log_distance";
        path_loss_exp = 3.0;
        xg = 0.0;
      };
    '';
  };
  meshConfig = import ./lib/mesh-config.nix { inherit pkgs; };
  meshes = {
    mesh24 = meshConfig {
      frequency = 2412;
      rssi = -80;
      extra = [ "noscan=1" ];
    };
    mesh5 = meshConfig {
      frequency = 5500;
      rssi = -82;
    };
  };
in
pkgs.testers.runNixOSTest {
  name = "wmediumd";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [
      kernelModule
      hwsimModule
    ];
    skein = {
      kernel.enable = true;
      hwsim.enable = true;
    };
    # The stock signed wireless-regdb (05 §5.1), for country IT and its DFS rules.
    hardware.wirelessRegulatoryDatabase = true;
    environment.systemPackages = [
      wmediumd
      wpaSupplicant
      pkgs.iw
      pkgs.iperf3
      pkgs.python3
      pkgs.tcpdump
    ];
  };

  testScript =
    { nodes, ... }:
    import ./lib/script.nix ./wmediumd.py {
      inherit (wmediumd.passthru.pin) version;
      inherit stations;
      configs = builtins.mapAttrs (_: config: "${config}") configs;
      meshes = builtins.mapAttrs (_: config: "${config}") meshes;
      wserver = "${./lib/wserver.py}";
      frames = "${./lib/frames.py}";
      guest_files = "${./lib/guest_files.py}";
      # The kernel the machine boots, whichever module selects it.
      kernel_release = nodes.machine.boot.kernelPackages.kernel.modDirVersion;
    };
}
