# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Simulator scenarios (08 §2.5, ADR-091) as Nix values, rendered to TOML by `pkgs.formats.toml` (ADR-221 item 5): a
# value is data, so no string splice can make a scenario that reads as other TOML than it says. `callTest` gives this
# set as `scenarioLib` (nix/flake/tests.nix). `assert` is a Nix keyword: a scenario writes its key `"assert"`.
{ pkgs }:
let
  toml = pkgs.formats.toml { };
in
rec {
  # The scenario file, `name`.toml.
  file = name: value: toml.generate "${name}.toml" value;
  # A scenario with files beside it, which the paths it names resolve against (a route's GeoJSON): a directory
  # `name` of scenario.toml and `files`, each { name, path }.
  dir =
    name: value: files:
    pkgs.linkFarm name (
      [
        {
          name = "scenario.toml";
          path = file "scenario" value;
        }
      ]
      ++ files
    );
  # The node settings of most VM tests' scenarios: every node etsi and ground, in the mesh "a".
  settings = {
    node = {
      profile = "etsi";
      mounting = "ground";
    };
    mesh.name = "a";
  };
  # A node that stands at (x, y) m, 1.5 m above the ground.
  static = id: x: y: {
    inherit id;
    trajectory = {
      kind = "static";
      pos = [
        x
        y
      ];
      height_m = 1.5;
    };
  };
  # The same with its EUD plugged in.
  withEud =
    id: x: y:
    static id x y // { eud.attached = true; };
  # An event at `at` s of the run.
  event =
    at: kind: fields:
    {
      at_s = at;
      inherit kind;
    }
    // fields;
}
