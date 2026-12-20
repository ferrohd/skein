# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.20a, S1.20b, S1.21; ADR-085, ADR-086): which settings of the skein module evaluate and which fail. Each case
# is a module added to the reference node; "evaluates" means the system (toplevel derivation) and
# every skein.* value evaluate. NixOS checks an option's type only when its value is read, and some
# options have no reader yet (S1.21's warnings read those on every build), so the test reads them
# all. Later tasks add their cases to the table.
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  # A package option evaluates to its derivation's path: forcing a derivation deeply would walk all
  # of nixpkgs.
  values = lib.mapAttrsRecursiveCond (value: !lib.isDerivation value) (
    _: value: if lib.isDerivation value then value.drvPath else value
  );
  evaluates =
    module:
    let
      inherit (nixosConfiguration.extendModules { modules = [ module ]; })
        config
        ;
    in
    (builtins.tryEval (builtins.deepSeq (values config.skein) config.system.build.toplevel.drvPath))
    .success;

  cases = [
    {
      name = "the reference node as it is";
      module = { };
      want = true;
    }
    {
      name = "a known settings key";
      module.skein.settings.node.id = 7;
      want = true;
    }
    {
      # The schema is closed (ADR-085 item 1), as node.toml's strict parser (ADR-076).
      name = "an unknown settings key";
      module.skein.settings.cot.formt = "xml";
      want = false;
    }
    {
      # No build-time mesh (ADR-076): [mesh] is node.toml only.
      name = "a node.toml section that defaults.toml does not have";
      module.skein.settings.mesh.name = "alpha";
      want = false;
    }
    {
      name = "a node ID outside 1-254";
      module.skein.settings.node.id = 255;
      want = false;
    }
    {
      name = "a profile that v1 does not ship";
      module.skein.settings.node.profile = "fcc";
      want = false;
    }
    {
      # Renamed to skein.settings.node.id (ADR-085 item 1); no shim.
      name = "the old option name node.idDefault";
      module.skein.node.idDefault = 7;
      want = false;
    }
    {
      # eth0 is never bridged (ADR-085 item 2).
      name = "the removed option network.bridgeEth0";
      module.skein.network.bridgeEth0 = false;
      want = false;
    }
    {
      name = "a WAN interface name the kernel accepts";
      module.skein.gateway.uplink.interface = "wan0";
      want = true;
    }
    {
      name = "a 15-byte WAN interface name";
      module.skein.gateway.uplink.interface = "abcdefghijklmno";
      want = true;
    }
  ]
  # Names the kernel refuses (dev_valid_name, net/core/dev.c).
  ++
    map
      (interface: {
        name = "the WAN interface name ${builtins.toJSON interface}";
        module.skein.gateway.uplink.interface = interface;
        want = false;
      })
      [
        ""
        "abcdefghijklmnop"
        "."
        ".."
        "wan/0"
        "wan:0"
        "wan 0"
        "wan\t0"
      ]
  ++ [
    {
      # ADR-086: the hostname is skein-<N> (skein-common), the address plan a skein-common constant.
      name = "the removed option node.hostnamePrefix";
      module.skein.node.hostnamePrefix = "alpha";
      want = false;
    }
    {
      name = "the removed option network.subnet";
      module.skein.network.subnet = "10.73.0.0/16";
      want = false;
    }
    {
      name = "the removed option network.serviceIp";
      module.skein.network.serviceIp = "10.73.255.254";
      want = false;
    }
    {
      name = "an SSH key on one line";
      module.skein.ssh.authorizedKeys = [ "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAbc test@skein" ];
      want = true;
    }
    {
      name = "an SSH key with a line break";
      module.skein.ssh.authorizedKeys = [ "ssh-ed25519 AAAA\nssh-ed25519 BBBB" ];
      want = false;
    }
  ];

  results = map (c: c // { got = evaluates c.module; }) cases;
  verdict = b: if b then "evaluates" else "fails evaluation";
  report = lib.concatMapStrings (
    r:
    "${
      if r.got == r.want then "ok  " else "FAIL"
    } ${r.name}: ${verdict r.got}, want ${verdict r.want}\n"
  ) results;
  failed = builtins.any (r: r.got != r.want) results;
in
pkgs.runCommand "eval-options"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
