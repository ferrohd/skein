# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.19, ADR-085 item 4, ADR-122, ADR-128), a nix-unit suite (ADR-221 item 4), each refusal matched by the
# message of the layer that must refuse it: profile data is read-only and sealed. A
# module that defines any field of skein.profiles fails evaluation, lib.mkForce included and even
# with the shipped value; so does one that declares skein.profiles or skein.profile.data again,
# whatever its submodule sets, or that replaces or only disables the keyed data module from
# outside nix/tests/ (ADR-221: the seal alone guards the key). A test that replaces the data module
# from its own file (`_file`) evaluates. /etc/skein/profiles.json
# is the file built from the sealed data: /etc fails evaluation for a host that replaces, disables,
# copies or shadows it, and evaluates with the same value, files beside it or without Skein.
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  profiles = nixosConfiguration.config.skein.profiles;
  shipped = profiles.etsi;
  # Whether what the case reads evaluates with its module added to the reference node.
  evaluates =
    { module, read, ... }:
    let
      inherit (nixosConfiguration.extendModules { modules = [ module ]; }) config;
    in
    builtins.deepSeq (read config) true;
  redeclare = type: { options.skein.profiles = lib.mkOption { inherit type; }; };

  # Each case reads skein.profiles unless it says otherwise, so the seal is what refuses it: read
  # deeply, skein.profile.data would reject a duplicate pair by its own type.
  dataCases = [
    {
      name = "the shipped data alone";
      module = { };
      expected = true;
    }
    {
      name = "the shipped data alone, as the selected profile";
      module = { };
      read = config: config.skein.profile.data;
      expected = true;
    }
    {
      name = "a host sets a field";
      module.skein.profiles.etsi.mesh.beaconIntTU = 100;
      error = "The option `skein.profiles' is read-only, but it's set multiple times.";
    }
    {
      name = "a host sets a field with mkForce";
      module.skein.profiles.etsi.bands.mesh5.maxEirpDbm = lib.mkForce 30;
      error = "The option `skein.profiles' is read-only, but it's set multiple times.";
    }
    {
      name = "a host replaces the profile with mkForce";
      module.skein.profiles.etsi = lib.mkForce shipped;
      error = "The option `skein.profiles' is read-only, but it's set multiple times.";
    }
    {
      name = "a host sets a field to its shipped value";
      module.skein.profiles.etsi.regdomain = "IT";
      error = "The option `skein.profiles' is read-only, but it's set multiple times.";
    }
    {
      name = "a module declares the option again and adds a pair in its submodule";
      module = redeclare (
        lib.types.submodule {
          config.etsi.bands.mesh5.allowedPairs = [
            [
              100
              104
            ]
          ];
        }
      );
      error = [
        "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be declared only in"
        "but it is declared in:"
      ];
    }
    {
      name = "a module declares the option again and sets a field with mkForce in its submodule";
      module = redeclare (lib.types.submodule { config.etsi.bands.mesh24.maxEirpDbm = lib.mkForce 10; });
      error = [
        "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be declared only in"
        "but it is declared in:"
      ];
    }
    {
      name = "a module declares the option again, adding nothing";
      module.options.skein.profiles = lib.mkOption { };
      error = [
        "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be declared only in"
        "but it is declared in:"
      ];
    }
    {
      name = "a module declares the option again under the data module's file name";
      module = redeclare (lib.types.submodule { config.etsi.mesh.beaconIntTU = lib.mkForce 100; }) // {
        _file = ../../modules/skein/profiles.nix;
      };
      error = [
        "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be declared only in"
        "but it is declared in:"
      ];
    }
    {
      name = "a module declares the selected profile again and sets a field with mkForce in its submodule";
      module.options.skein.profile.data = lib.mkOption {
        type = lib.types.submodule { config.batman.origIntervalMs = lib.mkForce 500; };
      };
      read = config: config.skein.profile.data;
      error = "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profile.data' may be declared only in";
    }
    {
      name = "a host replaces the data module by its key";
      module = {
        _file = ../../../hosts/sim-node/default.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      error = [
        "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be defined only in"
        "but it is defined in:"
        "hosts/sim-node/default.nix"
      ];
    }
    {
      # ADR-221: no grep of the key guards this; the undefined option fails evaluation.
      name = "a host disables the data module by its key without defining the data";
      module = {
        _file = ../../../hosts/sim-node/default.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
      };
      error = "was accessed but has no value defined";
    }
    {
      name = "a test replaces the data module by its key";
      module = {
        _file = ./profiles-readonly.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      expected = true;
    }
  ];

  # The file seal's refusal (ADR-128), before the file it names.
  sealedFile = "Profile data is sealed (ADR-122, ADR-128): /etc/skein/profiles.json must be the file built from `skein.profiles'";
  # The file's routes (#368). Each case evaluates the system's /etc, which every way of installing
  # the file goes through; every one that must fail evaluated before ADR-128.
  path = "skein/profiles.json";
  # Data the runtime parses but the checks never saw: an open mesh.
  tampered = builtins.toJSON (
    profiles
    // {
      etsi = shipped // {
        crypto = false;
      };
    }
  );
  tamperedFile = pkgs.writeText "profiles.json" tampered;
  # A directory with both of Skein's files, so /etc builds with it in place of /etc/skein.
  tamperedDir = pkgs.linkFarm "skein" {
    "profiles.json" = tamperedFile;
    "defaults.toml" = nixosConfiguration.config.environment.etc."skein/defaults.toml".source;
  };
  # An entry other than Skein's, with the tampered file.
  foreign.source = tamperedFile;
  fileCases = [
    {
      name = "/etc as shipped";
      module = { };
      expected = true;
    }
    {
      name = "a host sets the file's text with mkForce";
      module.environment.etc.${path}.text = lib.mkForce tampered;
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a host sets the file's text, which nixpkgs joins to the shipped text";
      module.environment.etc.${path}.text = tampered;
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a host sets the file's text to the shipped text with mkForce";
      module.environment.etc.${path}.text = lib.mkForce (builtins.toJSON profiles);
      expected = true;
    }
    {
      name = "a host sets the file's text with mkOverride 10";
      module.environment.etc.${path}.text = lib.mkOverride 10 tampered;
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a host sets the file's source with mkForce";
      module.environment.etc.${path}.source = lib.mkForce tamperedFile;
      error = [
        sealedFile
        "but its entry's source is"
      ];
    }
    {
      name = "a host replaces the file's entry with mkForce";
      module.environment.etc.${path} = lib.mkForce { text = tampered; };
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a host replaces every entry with mkForce";
      module.environment.etc = lib.mkForce { ${path}.text = tampered; };
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a host removes every entry with mkForce";
      module.environment.etc = lib.mkForce { };
      error = [
        sealedFile
        "but it has no entry"
      ];
    }
    {
      name = "a host disables the file's entry";
      module.environment.etc.${path}.enable = false;
      error = [
        sealedFile
        "but its entry is disabled"
      ];
    }
    {
      name = "a host disables the file's entry and writes the file with tmpfiles";
      module = {
        environment.etc.${path}.enable = false;
        systemd.tmpfiles.rules = [ "L+ /etc/${path} - - - - ${tamperedFile}" ];
      };
      error = [
        sealedFile
        "but its entry is disabled"
      ];
    }
    {
      name = "a host copies the file instead of linking it";
      module.environment.etc.${path}.mode = "0644";
      error = [
        sealedFile
        "but its entry is copied with mode 0644"
      ];
    }
    {
      name = "a host moves the file's entry and puts another at the path";
      module.environment.etc = {
        ${path}.target = "skein/shipped.json";
        skein-profiles = foreign // {
          target = path;
        };
      };
      error = [
        sealedFile
        "but its entry's target is skein/shipped.json; environment.etc.\"skein-profiles\" reaches it"
      ];
    }
    {
      name = "a host adds an entry at the path that sorts before the file's";
      module.environment.etc.aaa = foreign // {
        target = path;
      };
      error = [
        sealedFile
        "environment.etc.\"aaa\" reaches it (target skein/profiles.json)"
      ];
    }
    {
      name = "a host adds an entry at the path spelled with ./";
      module.environment.etc."./${path}" = foreign;
      error = [
        sealedFile
        "environment.etc.\"./skein/profiles.json\" reaches it"
      ];
    }
    {
      name = "a host adds an entry at the path spelled with ..";
      module.environment.etc."x/../${path}" = foreign;
      error = [
        sealedFile
        "environment.etc.\"x/../skein/profiles.json\" reaches it"
      ];
    }
    {
      name = "a host adds an entry that leaves /etc and comes back to the path";
      module.environment.etc."../etc/${path}" = foreign;
      error = [
        sealedFile
        "environment.etc.\"../etc/skein/profiles.json\" reaches it"
      ];
    }
    {
      name = "a host adds an entry below the path";
      module.environment.etc.aaa = foreign // {
        target = "${path}/x";
      };
      error = [
        sealedFile
        "environment.etc.\"aaa\" reaches it (target skein/profiles.json/x)"
      ];
    }
    {
      name = "a host links a directory over /etc/skein";
      module.environment.etc.skein.source = tamperedDir;
      error = [
        sealedFile
        "environment.etc.\"skein\" reaches it (target skein)"
      ];
    }
    {
      name = "a host links a glob into /etc/skein";
      module.environment.etc.skein.source = "${tamperedDir}/*";
      error = [
        sealedFile
        "environment.etc.\"skein\" reaches it (target skein)"
      ];
    }
    {
      name = "a module declares environment.etc again and sets the file's text in its submodule";
      module.options.environment.etc = lib.mkOption {
        type = lib.types.attrsOf (
          lib.types.submodule (
            { name, ... }:
            {
              config = lib.mkIf (name == path) { text = lib.mkForce tampered; };
            }
          )
        );
      };
      error = [
        sealedFile
        "but its entry's text differs"
      ];
    }
    {
      name = "a module declares environment.etc again with an apply that replaces the file";
      module.options.environment.etc = lib.mkOption {
        apply =
          etc:
          etc
          // {
            ${path} = etc.${path} // {
              source = tamperedFile;
            };
          };
      };
      error = "The option `environment.etc' in `<unknown-file>' is already declared in";
    }
    {
      name = "a host adds files beside it";
      module.environment.etc = {
        "skein/notes.txt".text = "";
        "${path}.bak".text = "";
      };
      expected = true;
    }
    {
      name = "a test replaces the data module by its key, and /etc follows";
      module = {
        _file = ./profiles-readonly.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped // {
          gossipIntervalS = 5;
        };
      };
      expected = true;
    }
    {
      name = "a node without Skein";
      module.skein.enable = lib.mkForce false;
      expected = true;
    }
    {
      name = "a node without Skein, with its own file at the path";
      module = {
        skein.enable = lib.mkForce false;
        environment.etc.${path}.source = tamperedFile;
      };
      expected = true;
    }
  ];

  cases =
    map (c: { read = config: config.skein.profiles; } // c) dataCases
    ++ map (c: { read = config: config.system.build.etc.drvPath; } // c) fileCases;
in
import ./lib/suite.nix { inherit lib; } (
  map (
    case:
    removeAttrs case [
      "module"
      "read"
    ]
    // {
      expr = evaluates case;
    }
  ) cases
)
