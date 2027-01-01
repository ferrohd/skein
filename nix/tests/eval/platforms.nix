# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.12, ADR-085), a nix-unit suite (ADR-221 item 4): a platform module applies to its own platform only. The sim host is a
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
  base = import ./lib/base.nix flakeNixpkgs;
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
  # The system's derivation: a failed assertion fails its evaluation.
  evaluates = config: config.system.build.toplevel.drvPath != "";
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
      expr = traits simNode.config;
      expected = sim;
    }
    {
      name = "a sim node may still run the dashboard";
      expr =
        traits
          (simNode.extendModules { modules = [ { skein.services.dashboard.enable = true; } ]; }).config;
      expected = sim // {
        dashboard = true;
      };
    }
    {
      name = "a node on platform x86-bench";
      expr = traits (node {
        skein = {
          enable = true;
          platform = "x86-bench";
        };
      });
      expected = notSim;
    }
    {
      name = "platform sim with the skein module disabled";
      expr = traits (node {
        skein = {
          enable = false;
          platform = "sim";
        };
      });
      expected = notSim;
    }
    {
      # The reference node is a container itself, so the evaluation needs no bootloader.
      name = "the reference node (platform modules disabled)";
      expr = traits referenceNode.config;
      expected = notSim // {
        container = true;
      };
    }
    {
      # The static mesh's wpa_supplicant debug log (#278) is a simulator's tool.
      name = "the static mesh's debug log evaluates on a sim node";
      expr =
        evaluates
          (simNode.extendModules { modules = [ { skein.staticMesh.debug = true; } ]; }).config;
      expected = true;
    }
    {
      name = "the static mesh's debug log fails on an x86-bench node";
      expr = evaluates (node {
        skein = {
          enable = true;
          platform = "x86-bench";
          staticMesh.debug = true;
        };
      });
      error = "skein.staticMesh.debug is for sim nodes only (#278).";
    }
    {
      # ADR-221: a NixOS module in another module system fails with the class it expects.
      name = "nixosModules.skein in a module system of another class";
      expr =
        (lib.evalModules {
          class = "flake";
          modules = [ skeinModule ];
        }).config;
      error = [
        "(class: \"nixos\") cannot be imported into a module evaluation that expects class \"flake\""
      ];
    }
    {
      # ADR-221 item 1: the kernel modules Skein builds are options a host can replace, the
      # fast-repair patch's route (S5.03, ADR-085 item 7).
      name = "a node boots the batman-adv and cfg80211 its package options name";
      expr =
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
      expected = [
        "stand-in-batman-adv"
        "stand-in-cfg80211"
      ];
    }
  ];

in
import ./lib/suite.nix { inherit lib; } cases
