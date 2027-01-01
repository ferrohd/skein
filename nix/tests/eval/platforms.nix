# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.12, ADR-085): a platform module applies to its own platform only. The sim host is a
# container without Nix daemon and with the dashboard off by default; a node on another platform,
# a disabled skein module and the reference node get none of that. The static mesh's debug log is
# for sim nodes only (#278). A node boots the kernel modules its package options name (ADR-221).
{
  pkgs,
  lib,
  nixosSystem,
  skeinModule,
  simNode,
  referenceNode,
  flakeNixpkgs,
}:
let
  # A minimal system that boots (not a container), for the cases that are not sim nodes.
  base = {
    imports = [ flakeNixpkgs ];
    nixpkgs.hostPlatform = "x86_64-linux";
    boot.loader.grub.enable = false;
    fileSystems."/" = {
      device = "none";
      fsType = "tmpfs";
    };
    system.stateVersion = "26.11";
  };
  node =
    module:
    (nixosSystem {
      modules = [
        base
        skeinModule
        module
      ];
    }).config;
  traits = config: {
    container = config.boot.isContainer;
    nixDaemon = config.nix.enable;
    dashboard = config.skein.services.dashboard.enable;
  };
  # Whether the system builds: a failed assertion fails its evaluation.
  evaluates = config: (builtins.tryEval config.system.build.toplevel.drvPath).success;
  sim = {
    container = true;
    nixDaemon = false;
    dashboard = false;
  };
  notSim = {
    container = false;
    nixDaemon = true;
    dashboard = true;
  };

  cases = [
    {
      name = "the sim-node host";
      got = traits simNode.config;
      want = sim;
    }
    {
      name = "a sim node may still run the dashboard";
      got =
        traits
          (simNode.extendModules { modules = [ { skein.services.dashboard.enable = true; } ]; }).config;
      want = sim // {
        dashboard = true;
      };
    }
    {
      name = "a node on platform x86-bench";
      got = traits (node {
        skein = {
          enable = true;
          platform = "x86-bench";
        };
      });
      want = notSim;
    }
    {
      name = "platform sim with the skein module disabled";
      got = traits (node {
        skein = {
          enable = false;
          platform = "sim";
        };
      });
      want = notSim;
    }
    {
      # The reference node is a container itself, so the evaluation needs no bootloader.
      name = "the reference node (platform modules disabled)";
      got = traits referenceNode.config;
      want = notSim // {
        container = true;
      };
    }
    {
      # The static mesh's wpa_supplicant debug log (#278) is a simulator's tool.
      name = "the static mesh's debug log evaluates on a sim node, not on an x86-bench node";
      got = {
        sim =
          evaluates
            (simNode.extendModules { modules = [ { skein.staticMesh.debug = true; } ]; }).config;
        x86Bench = evaluates (node {
          skein = {
            enable = true;
            platform = "x86-bench";
            staticMesh.debug = true;
          };
        });
      };
      want = {
        sim = true;
        x86Bench = false;
      };
    }
    {
      # ADR-221 item 1: the kernel modules Skein builds are options a host can replace, the
      # fast-repair patch's route (S5.03, ADR-085 item 7).
      name = "a node boots the batman-adv and cfg80211 its package options name";
      got =
        let
          standIn = name: pkgs.runCommand "stand-in-${name}" { } "mkdir $out";
        in
        lib.sort lib.lessThan (
          map (package: package.name)
            (node {
              skein = {
                enable = true;
                platform = "x86-bench";
                batman.modulePackage = standIn "batman-adv";
                kernel.cfg80211Package = standIn "cfg80211";
              };
            }).boot.extraModulePackages
        );
      want = [
        "stand-in-batman-adv"
        "stand-in-cfg80211"
      ];
    }
  ];

  report = lib.concatMapStrings (
    c:
    if c.got == c.want then
      "ok   ${c.name}\n"
    else
      "FAIL ${c.name}: ${builtins.toJSON c.got}, want ${builtins.toJSON c.want}\n"
  ) cases;
  failed = builtins.any (c: c.got != c.want) cases;
in
pkgs.runCommand "eval-platforms"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
