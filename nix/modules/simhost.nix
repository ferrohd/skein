# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# simhost (08 §2.1, ADR-090): the machine the simulator runs on, where `skein.simhost.enable` is set.
# It boots linux-skein with the pinned batman-adv and the simulator's patched mac80211_hwsim, sets the
# regulatory domain, and provides the wmediumd unit and container support. It knows nothing of a
# scenario: skein-sim creates each scenario's radios, writes wmediumd's configuration and starts the
# unit, and starts the node containers from the node system linked at /etc/skein-sim/node-system
# (ADR-098). Importing the module alone changes nothing (ADR-085). Packages come from Skein's package scope
# (`skeinPkgs`, nix/modules/packages.nix).
{
  config,
  lib,
  pkgs,
  skeinPkgs,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.skein.simhost;
  # skein-sim writes the scenario's configuration here before it starts wmediumd (ADR-090).
  wmediumdConfig = "/run/wmediumd/wmediumd.cfg";
  # The wserver socket, fixed when the fork is built (08 §2.3).
  wmediumdSocket = "/var/run/wmediumd.sock";
  # wmediumd sends a record of each frame here (`-f`, ADR-112); skein-sim binds it for a run.
  wmediumdFrames = "/run/wmediumd/frames.sock";
  # The start job ends once wmediumd listens on its socket (ADR-096). It opens the socket only after
  # it registered with hwsim (wmediumd.c, main), so radios made afterwards go through it. A
  # wmediumd that exits first, e.g. on a configuration it refuses, fails the start.
  wmediumdReady = pkgs.writeShellScript "wmediumd-ready" ''
    while [ ! -S ${wmediumdSocket} ]; do
      kill -0 "$MAINPID" 2>/dev/null || exit 1
      sleep 0.1
    done
  '';
in
{
  imports = [
    ./linux-skein.nix
    ./batman-adv.nix
    ./mac80211-hwsim.nix
  ];

  options.skein.simhost = {
    enable = lib.mkEnableOption "simhost, the machine the simulator runs on (08 §2.1)";

    radios = mkOption {
      type = types.ints.unsigned;
      default = 0;
      description = ''
        Radios mac80211_hwsim creates when it loads. skein-sim creates each scenario's radios at run
        time (ADR-090), so simhost needs none; VM tests that run without skein-sim set it.
      '';
    };

    wmediumd.package = lib.mkPackageOption skeinPkgs "wmediumd" { pkgsText = "skeinPkgs"; };

    # skein-sim, on simhost's PATH (ADR-221 item 1: from the scope, as every Skein package). null
    # for a simhost without the simulator: the VM test `simhost` stands in for it, and so depends on
    # no crate (ADR-162).
    package = lib.mkPackageOption skeinPkgs.rust.packages "skein-sim" {
      nullable = true;
      pkgsText = "skeinPkgs.rust.packages";
    };

    nodeSystem = mkOption {
      type = types.nullOr types.package;
      default = null;
      description = ''
        The NixOS system every node container boots (ADR-090, ADR-098): the `sim-node` system's
        `config.system.build.toplevel`. Linked at /etc/skein-sim/node-system, where `skein-sim run`
        reads it, and kept in simhost's closure so no garbage collection removes it during a run.
        `skein-sim run` refuses to start without it.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    skein = {
      kernel.enable = true;
      batman.enable = true;
      hwsim.enable = true;
    };

    boot.kernelModules = [ "mac80211_hwsim" ];
    # channels=1: no channel contexts, which hwsim's radar simulation needs (08 §2.2). It is also the
    # default of the radios skein-sim creates. Country IT, as on hardware (08 §2.1).
    boot.extraModprobeConfig = ''
      options mac80211_hwsim radios=${toString cfg.radios} channels=1
      options cfg80211 ieee80211_regdom=IT
    '';
    # The stock signed wireless-regdb (05 §5.1).
    hardware.wirelessRegulatoryDatabase = true;

    # Its default is "only if `containers` is set", and skein-sim's containers are not declared here.
    boot.enableContainers = true;

    environment.systemPackages = [
      pkgs.iw
      cfg.wmediumd.package
    ]
    ++ lib.optional (cfg.package != null) cfg.package;

    environment.etc = lib.mkIf (cfg.nodeSystem != null) {
      "skein-sim/node-system".source = cfg.nodeSystem;
    };

    systemd.tmpfiles.rules = [ "d ${dirOf wmediumdConfig} 0700 root root -" ];

    # The records waiting for skein-sim (ADR-112): wmediumd never waits for it, so a full queue loses
    # records. 512 by default, some 50 ms of frames of a busy run; 16384 matches the send buffer
    # wmediumd sets (`FRAMES_SNDBUF`).
    boot.kernel.sysctl."net.unix.max_dgram_qlen" = 16384;

    # Started by skein-sim, never at boot: the configuration lists the scenario's stations (ADR-090).
    systemd.services.wmediumd = {
      description = "wmediumd, the simulator's wireless medium (08 §2.3)";
      after = [ "systemd-modules-load.service" ];
      # Starting without a configuration fails at once, instead of a unit that dies after starting.
      unitConfig.AssertPathExists = wmediumdConfig;
      serviceConfig = {
        # Log level 5 (notice): the fork's default, 6, logs every dropped multicast frame.
        ExecStart = "${lib.getExe cfg.wmediumd.package} -s -l 5 -f ${wmediumdFrames} -c ${wmediumdConfig}";
        ExecStartPost = wmediumdReady;
        # SIGINT is the fork's clean shutdown: it removes the socket (08 §2.3).
        KillSignal = "SIGINT";
        # A restart would leave the radios on hwsim's perfect medium in between: a run where wmediumd
        # fails must fail, not go on with links the scenario didn't set.
        Restart = "no";
        UMask = "0077";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        # The wserver socket (wmediumdSocket).
        ReadWritePaths = [ "/run" ];
        ProtectHome = true;
        PrivateTmp = true;
        # hwsim's generic netlink commands need CAP_NET_ADMIN.
        CapabilityBoundingSet = [ "CAP_NET_ADMIN" ];
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_NETLINK"
        ];
      };
    };
  };
}
