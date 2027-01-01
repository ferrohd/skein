# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.20a, S1.20b, S1.21; ADR-085, ADR-086), a nix-unit suite (ADR-221 item 4): which settings of the skein
# module evaluate and which fail, each with the error that refuses it. Each case is a module added to the reference
# node; "evaluates" means the system (toplevel derivation) and every skein.* value evaluate. NixOS checks an option's
# type only when its value is read, and some options have no reader yet (S1.21's warnings read those on every build),
# so the test reads them all. Later tasks add their cases to the table.
{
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
    builtins.deepSeq (values config.skein) config.system.build.toplevel.drvPath != "";

  cases = [
    {
      name = "the reference node as it is";
      module = { };
      expected = true;
    }
    {
      name = "a known settings key";
      module.skein.settings.node.id = 7;
      expected = true;
    }
    {
      # The schema is closed (ADR-085 item 1), as node.toml's strict parser (ADR-076).
      name = "an unknown settings key";
      module.skein.settings.cot.formt = "xml";
      error = "The option `skein.settings.cot.formt' does not exist.";
    }
    {
      # No build-time mesh (ADR-076): [mesh] is node.toml only.
      name = "a node.toml section that defaults.toml does not have";
      module.skein.settings.mesh.name = "alpha";
      error = "The option `skein.settings.mesh' does not exist.";
    }
    {
      name = "a node ID outside 1-254";
      module.skein.settings.node.id = 255;
      error = "A definition for option `skein.settings.node.id' is not of type `null or integer between 1 and 254";
    }
    {
      name = "a profile that v1 does not ship";
      module.skein.settings.node.profile = "fcc";
      error = "A definition for option `skein.settings.node.profile' is not of type `value \"etsi\" (singular enum)'";
    }
    {
      # Renamed to skein.settings.node.id (ADR-085 item 1); no shim.
      name = "the old option name node.idDefault";
      module.skein.node.idDefault = 7;
      error = "The option `skein.node' does not exist.";
    }
    {
      # eth0 is never bridged (ADR-085 item 2).
      name = "the removed option network.bridgeEth0";
      module.skein.network.bridgeEth0 = false;
      error = "The option `skein.network' does not exist.";
    }
    {
      name = "a WAN interface name the kernel accepts";
      module.skein.gateway.uplink.interface = "wan0";
      expected = true;
    }
    {
      name = "a 15-byte WAN interface name";
      module.skein.gateway.uplink.interface = "abcdefghijklmno";
      expected = true;
    }
  ]
  # Names the kernel refuses (dev_valid_name, net/core/dev.c).
  ++
    map
      (interface: {
        name = "the WAN interface name ${builtins.toJSON interface}";
        module.skein.gateway.uplink.interface = interface;
        error = "A definition for option `skein.gateway.uplink.interface' is not of type `Linux network interface name";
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
      error = "The option `skein.node' does not exist.";
    }
    {
      name = "the removed option network.subnet";
      module.skein.network.subnet = "10.73.0.0/16";
      error = "The option `skein.network' does not exist.";
    }
    {
      name = "the removed option network.serviceIp";
      module.skein.network.serviceIp = "10.73.255.254";
      error = "The option `skein.network' does not exist.";
    }
    {
      name = "an SSH key on one line";
      module.skein.ssh.authorizedKeys = [ "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAbc test@skein" ];
      expected = true;
    }
    {
      name = "an SSH key with a line break";
      module.skein.ssh.authorizedKeys = [ "ssh-ed25519 AAAA\nssh-ed25519 BBBB" ];
      error = "is not of type `(optionally newline-terminated) single-line string'";
    }
  ];

in
import ./lib/suite.nix { inherit lib; } (
  map (case: removeAttrs case [ "module" ] // { expr = evaluates case.module; }) cases
)
