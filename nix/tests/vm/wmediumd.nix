# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `wmediumd` (S1.11, ADR-063, ADR-087): the pinned Mininet-WiFi fork of wmediumd, with Skein's
# patches, is the medium of mac80211_hwsim radios (channels=1, as in the simulator, 08 §2.1), and its
# wserver socket changes a link at runtime in each of its three modes: SNR_UPDATE and
# ONE_WAY_SNR_UPDATE (S2.18), ERRPROB_UPDATE and POSITION_UPDATE (08 §2.3).
# Nodes A and B form an open 802.11s mesh on channel 1 from two network namespaces, so their frames
# cross the medium; node C is on channel 6. Script: wmediumd.py; wserver client: wserver.py.
{
  pkgs,
  kernelModule,
  wmediumd,
}:
let
  # wmediumd knows a station by its interface MAC: the 04 §9 MACs of mesh24 on nodes 1, 2 and 3.
  stations = {
    a = "02:73:00:01:00:24";
    b = "02:73:00:02:00:24";
    c = "02:73:00:03:00:24";
  };
  ids = ''ids = [ "${stations.a}", "${stations.b}", "${stations.c}" ];'';
  # One configuration per mode; the mode decides which updates wmediumd accepts.
  configs = {
    snr = pkgs.writeText "wmediumd-snr.cfg" ''
      ifaces : {
        ${ids}
        links = ( (0, 1, 30), (0, 2, 30), (1, 2, 30) );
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
        positions = ( (0.0, 0.0, 0.0), (10.0, 0.0, 0.0), (0.0, 10.0, 0.0) );
        tx_powers = ( 20.0, 20.0, 20.0 );
        model_name = "log_distance";
        path_loss_exp = 3.0;
        xg = 0.0;
      };
    '';
  };
in
pkgs.testers.runNixOSTest {
  name = "wmediumd";
  nodes.machine = {
    imports = [ kernelModule ];
    skein.kernel.enable = true;
    environment.systemPackages = [
      wmediumd
      pkgs.iw
      pkgs.python3
    ];
  };

  testScript = import ./script.nix ./wmediumd.py {
    inherit (wmediumd.passthru.pin) version;
    inherit stations;
    configs = builtins.mapAttrs (_: config: "${config}") configs;
    wserver = "${./wserver.py}";
  };
}
