# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.19, ADR-085 item 4, ADR-122, ADR-128): profile data is read-only and sealed. A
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
  evaluates =
    { module, read, ... }:
    let
      inherit (nixosConfiguration.extendModules { modules = [ module ]; }) config;
    in
    (builtins.tryEval (builtins.deepSeq (read config) true)).success;
  redeclare = type: { options.skein.profiles = lib.mkOption { inherit type; }; };

  # Each case reads skein.profiles unless it says otherwise, so the seal is what refuses it: read
  # deeply, skein.profile.data would reject a duplicate pair by its own type.
  dataCases = [
    {
      name = "the shipped data alone";
      module = { };
      want = true;
    }
    {
      name = "the shipped data alone, as the selected profile";
      module = { };
      read = config: config.skein.profile.data;
      want = true;
    }
    {
      name = "a host sets a field";
      module.skein.profiles.etsi.mesh.beaconIntTU = 100;
      want = false;
    }
    {
      name = "a host sets a field with mkForce";
      module.skein.profiles.etsi.bands.mesh5.maxEirpDbm = lib.mkForce 30;
      want = false;
    }
    {
      name = "a host replaces the profile with mkForce";
      module.skein.profiles.etsi = lib.mkForce shipped;
      want = false;
    }
    {
      name = "a host sets a field to its shipped value";
      module.skein.profiles.etsi.regdomain = "IT";
      want = false;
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
      want = false;
    }
    {
      name = "a module declares the option again and sets a field with mkForce in its submodule";
      module = redeclare (lib.types.submodule { config.etsi.bands.mesh24.maxEirpDbm = lib.mkForce 10; });
      want = false;
    }
    {
      name = "a module declares the option again, adding nothing";
      module.options.skein.profiles = lib.mkOption { };
      want = false;
    }
    {
      name = "a module declares the option again under the data module's file name";
      module = redeclare (lib.types.submodule { config.etsi.mesh.beaconIntTU = lib.mkForce 100; }) // {
        _file = ../modules/skein/profiles.nix;
      };
      want = false;
    }
    {
      name = "a module declares the selected profile again and sets a field with mkForce in its submodule";
      module.options.skein.profile.data = lib.mkOption {
        type = lib.types.submodule { config.batman.origIntervalMs = lib.mkForce 500; };
      };
      read = config: config.skein.profile.data;
      want = false;
    }
    {
      name = "a host replaces the data module by its key";
      module = {
        _file = ../../hosts/sim-node/default.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      want = false;
    }
    {
      # ADR-221: no grep of the key guards this; the undefined option fails evaluation.
      name = "a host disables the data module by its key without defining the data";
      module = {
        _file = ../../hosts/sim-node/default.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
      };
      want = false;
    }
    {
      name = "a test replaces the data module by its key";
      module = {
        _file = ./eval-profiles-readonly.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      want = true;
    }
  ];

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
      want = true;
    }
    {
      name = "a host sets the file's text with mkForce";
      module.environment.etc.${path}.text = lib.mkForce tampered;
      want = false;
    }
    {
      name = "a host sets the file's text, which nixpkgs joins to the shipped text";
      module.environment.etc.${path}.text = tampered;
      want = false;
    }
    {
      name = "a host sets the file's text to the shipped text with mkForce";
      module.environment.etc.${path}.text = lib.mkForce (builtins.toJSON profiles);
      want = true;
    }
    {
      name = "a host sets the file's text with mkOverride 10";
      module.environment.etc.${path}.text = lib.mkOverride 10 tampered;
      want = false;
    }
    {
      name = "a host sets the file's source with mkForce";
      module.environment.etc.${path}.source = lib.mkForce tamperedFile;
      want = false;
    }
    {
      name = "a host replaces the file's entry with mkForce";
      module.environment.etc.${path} = lib.mkForce { text = tampered; };
      want = false;
    }
    {
      name = "a host replaces every entry with mkForce";
      module.environment.etc = lib.mkForce { ${path}.text = tampered; };
      want = false;
    }
    {
      name = "a host removes every entry with mkForce";
      module.environment.etc = lib.mkForce { };
      want = false;
    }
    {
      name = "a host disables the file's entry";
      module.environment.etc.${path}.enable = false;
      want = false;
    }
    {
      name = "a host disables the file's entry and writes the file with tmpfiles";
      module = {
        environment.etc.${path}.enable = false;
        systemd.tmpfiles.rules = [ "L+ /etc/${path} - - - - ${tamperedFile}" ];
      };
      want = false;
    }
    {
      name = "a host copies the file instead of linking it";
      module.environment.etc.${path}.mode = "0644";
      want = false;
    }
    {
      name = "a host moves the file's entry and puts another at the path";
      module.environment.etc = {
        ${path}.target = "skein/shipped.json";
        skein-profiles = foreign // {
          target = path;
        };
      };
      want = false;
    }
    {
      name = "a host adds an entry at the path that sorts before the file's";
      module.environment.etc.aaa = foreign // {
        target = path;
      };
      want = false;
    }
    {
      name = "a host adds an entry at the path spelled with ./";
      module.environment.etc."./${path}" = foreign;
      want = false;
    }
    {
      name = "a host adds an entry at the path spelled with ..";
      module.environment.etc."x/../${path}" = foreign;
      want = false;
    }
    {
      name = "a host adds an entry that leaves /etc and comes back to the path";
      module.environment.etc."../etc/${path}" = foreign;
      want = false;
    }
    {
      name = "a host adds an entry below the path";
      module.environment.etc.aaa = foreign // {
        target = "${path}/x";
      };
      want = false;
    }
    {
      name = "a host links a directory over /etc/skein";
      module.environment.etc.skein.source = tamperedDir;
      want = false;
    }
    {
      name = "a host links a glob into /etc/skein";
      module.environment.etc.skein.source = "${tamperedDir}/*";
      want = false;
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
      want = false;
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
      want = false;
    }
    {
      name = "a host adds files beside it";
      module.environment.etc = {
        "skein/notes.txt".text = "";
        "${path}.bak".text = "";
      };
      want = true;
    }
    {
      name = "a test replaces the data module by its key, and /etc follows";
      module = {
        _file = ./eval-profiles-readonly.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped // {
          gossipIntervalS = 5;
        };
      };
      want = true;
    }
    {
      name = "a node without Skein";
      module.skein.enable = lib.mkForce false;
      want = true;
    }
    {
      name = "a node without Skein, with its own file at the path";
      module = {
        skein.enable = lib.mkForce false;
        environment.etc.${path}.source = tamperedFile;
      };
      want = true;
    }
  ];

  cases =
    map (c: { read = config: config.skein.profiles; } // c) dataCases
    ++ map (c: { read = config: config.system.build.etc.drvPath; } // c) fileCases;
  results = map (c: c // { got = evaluates c; }) cases;
  verdict = b: if b then "evaluates" else "fails evaluation";
  report = lib.concatMapStrings (
    r:
    "${
      if r.got == r.want then "ok  " else "FAIL"
    } ${r.name}: ${verdict r.got}, want ${verdict r.want}\n"
  ) results;
  failed = builtins.any (r: r.got != r.want) results;
in
pkgs.runCommand "eval-profiles-readonly"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
