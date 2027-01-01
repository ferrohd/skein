# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval tests for the build-time regulatory checks (S1.03; T8, T28), a nix-unit suite (ADR-221 item 4). Every case in
# cases.nix runs
#   1. through the pure functions of nix/lib/regulatory.nix (exact set of failed check IDs),
#   2. through the profile type alone, under the case's profile name: it must reject exactly the typeRejected cases,
#      with the type's message (the only layer that sees the types of a profile v1 does not ship), and
#   3. for etsi cases, through a full NixOS evaluation of the reference node with the case applied: valid cases must
#      evaluate with no failed assertion, invalid ones must fail with exactly the expected [Ax] assertions, and
#      typeRejected ones with the option type's message.
# The definitions table runs layers 2 and 3 over allowedPairs split across definitions (ADR-123).
{
  lib,
  nixosConfiguration,
}:
let
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
  inherit (import ../../lib/profile-types.nix { inherit lib; }) profileType;
  suite = import ../eval/lib/suite.nix { inherit lib; };
  cases = import ./cases.nix;
  shipped = nixosConfiguration.config.skein;
  radio = { inherit (shipped.settings.radio) mesh24 mesh5; };

  profileOf = c: c.profile or "etsi";
  dataOf = c: lib.recursiveUpdate shipped.profiles.etsi (c.set or { });
  radioOf = c: lib.recursiveUpdate radio (c.radio or { });
  sorted = lib.sort lib.lessThan;

  unit =
    c:
    regulatory.failedIds (
      regulatory.checkProfile (profileOf c) (dataOf c)
      ++ regulatory.checkRadioDefaults { ${profileOf c} = dataOf c; } (radioOf c)
    );

  # Every shipped profile has profileType (profile-types.nix), whatever its name.
  typesEvaluate =
    modules:
    let
      inherit
        (lib.evalModules {
          modules = [
            { options.profiles = lib.mkOption { type = lib.types.attrsOf profileType; }; }
          ]
          ++ modules;
        })
        config
        ;
    in
    builtins.deepSeq config.profiles true;
  typesAccept = c: typesEvaluate [ { config.profiles.${profileOf c} = dataOf c; } ];

  # Messages of passing NixOS assertions may not evaluate, so only failed ones are read.
  skeinFailedIds =
    cfg:
    sorted (
      lib.unique (
        lib.concatMap (
          a:
          let
            m = builtins.match "\\[(A[0-9]+)].*" a.message;
          in
          if m == null then [ ] else m
        ) (builtins.filter (a: !a.assertion) cfg.assertions)
      )
    );

  # Profile data is read-only (ADR-085 item 4): a test replaces the shipped data module.
  nodeWith =
    modules:
    (nixosConfiguration.extendModules {
      modules = [
        {
          # From this file, as the seal requires (ADR-122): imported modules take their parent's file.
          _file = ./default.nix;
          disabledModules = [ { key = "skein/profiles-data"; } ];
          imports = modules;
        }
      ];
    }).config;
  caseNode =
    c:
    nodeWith [
      {
        skein.profiles.etsi = dataOf c;
        skein.settings.radio = lib.mapAttrs (_: lib.mapAttrs (_: lib.mkForce)) (c.radio or { });
      }
    ];
  toplevel = config: config.system.build.toplevel.drvPath != "";

  # The option type's refusal of a value, in the profile type alone and on the node.
  typeError = "is not of type";
  # The system's refusal when an assertion fails.
  assertionsFail = "Failed assertions:";

  caseTests =
    c:
    let
      name = "${c.name} (${profileOf c})";
      want = sorted c.expect;
      typeRejected = c.typeRejected or false;
    in
    [
      {
        name = "${name}: the checks fail ${toString want}";
        expr = sorted (unit c);
        expected = want;
      }
      (
        {
          name = "${name}: the profile type ${if typeRejected then "rejects" else "accepts"} it";
          expr = typesAccept c;
        }
        // (if typeRejected then { error = typeError; } else { expected = true; })
      )
    ]
    ++ lib.optionals (profileOf c == "etsi") (
      if typeRejected then
        # A value the types reject may pass every check (expect [ ]): then only the system's evaluation fails.
        [
          {
            name = "${name}: the node's option types reject it";
            expr = toplevel (caseNode c);
            error = typeError;
          }
        ]
      else if want == [ ] then
        [
          {
            name = "${name}: the node evaluates, no assertion failing";
            expr = {
              evaluates = toplevel (caseNode c);
              failed = skeinFailedIds (caseNode c);
            };
            expected = {
              evaluates = true;
              failed = [ ];
            };
          }
        ]
      else
        [
          {
            name = "${name}: the node's assertions fail ${toString want}";
            expr = skeinFailedIds (caseNode c);
            expected = want;
          }
          {
            name = "${name}: the node fails evaluation on its assertions";
            expr = toplevel (caseNode c);
            error = assertionsFail;
          }
        ]
    );

  # allowedPairs has one definition (types.unique; ADR-085 item 4, ADR-123): definitions merged
  # from two modules, a mkMerge or a declaration merge could repeat a pair that none of them
  # repeats. Each row runs through the profile type under each profile name and, for etsi, through
  # the reference node's read-only skein.profiles. Only the list in one definition evaluates.
  definitions =
    let
      inherit (lib) mkMerge mkOption types;
      # The refusal of types.unique, the message profile-types.nix gives it. On the node, the
      # read-only option and the seal (ADR-085 item 4, ADR-122) refuse a second definition or
      # declaration of skein.profiles before the type sees its list: `node` names that layer.
      oneDefinition = "A profile's allowedPairs is one list in one definition";
      readOnly = "The option `skein.profiles' is read-only, but it's set multiple times.";
      sealed = "Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles' may be declared only in";
      # pairs: the profile's list; split: two pairs or more, divided between two definitions.
      lists = {
        # As shipped (05 §3.2).
        etsi = rec {
          pairs = shipped.profiles.etsi.bands.mesh5.allowedPairs;
          split = pairs;
        };
        # Its pair (05 §6.1), and 157+161, the next pair on the raster, as test data to split.
        fcc = rec {
          pairs = [
            [
              149
              153
            ]
          ];
          split = pairs ++ [
            [
              157
              161
            ]
          ];
        };
      };
      withPairs = pairs: lib.recursiveUpdate shipped.profiles.etsi { bands.mesh5.allowedPairs = pairs; };
      pairsOnly = pairs: { bands.mesh5.allowedPairs = pairs; };

      # define: a module that defines the profile; declare: a second declaration of the option,
      # whose type adds a module to the profile's.
      rows =
        { pairs, split }:
        let
          again = [ (builtins.head pairs) ];
        in
        [
          {
            name = "the list in one definition";
            modules = { define, ... }: [ (define (withPairs pairs)) ];
            evaluates = true;
          }
          {
            name = "a split without a duplicate";
            modules =
              { define, ... }:
              [
                (define (withPairs (lib.take 1 split)))
                (define (pairsOnly (lib.drop 1 split)))
              ];
            evaluates = false;
            node = readOnly;
          }
          {
            name = "a duplicate split across two modules";
            modules =
              { define, ... }:
              [
                (define (withPairs pairs))
                (define (pairsOnly again))
              ];
            evaluates = false;
            node = readOnly;
          }
          {
            name = "a duplicate split by mkMerge in one definition";
            modules =
              { define, ... }:
              [
                (define (
                  withPairs (mkMerge [
                    pairs
                    again
                  ])
                ))
              ];
            evaluates = false;
          }
          {
            name = "a duplicate split by a declaration merge";
            modules =
              { define, declare }:
              [
                (define (withPairs pairs))
                (declare (pairsOnly again))
              ];
            evaluates = false;
            node = sealed;
          }
        ];

      onType = profile: {
        define = value: { config.profiles.${profile} = value; };
        declare = m: { options.profiles = mkOption { type = types.attrsOf (types.submodule m); }; };
      };
      onNode = profile: {
        define = value: { skein.profiles.${profile} = value; };
        declare = m: {
          options.skein.profiles = mkOption { type = types.submodule { config.${profile} = m; }; };
        };
      };
      nodeEvaluates =
        modules:
        let
          config = nodeWith modules;
        in
        builtins.deepSeq config.skein.profiles (toplevel config);
      test =
        name: expr: evaluates: error:
        { inherit name expr; } // (if evaluates then { expected = true; } else { inherit error; });
    in
    lib.concatLists (
      lib.mapAttrsToList (
        profile: list:
        lib.concatMap (
          r:
          [
            (test "${profile}, ${r.name}: the profile type" (typesEvaluate (
              r.modules (onType profile)
            )) r.evaluates oneDefinition)
          ]
          ++ lib.optional (profile == "etsi") (
            test "${profile}, ${r.name}: the node" (nodeEvaluates (r.modules (onNode profile))) r.evaluates (
              r.node or oneDefinition
            )
          )
        ) (rows list)
      ) lists
    );

  # Frequency maths against the MHz values written in 05 §3.2 and §3.4.
  helpers = [
    {
      name = "mesh24 channel 1 (05 §3.2)";
      expr = regulatory.block24 1;
      expected = {
        lo = 2402;
        hi = 2442;
      };
    }
    {
      name = "mesh5 100+104 (05 §3.2)";
      expr = regulatory.block5 [
        100
        104
      ];
      expected = {
        lo = 5490;
        hi = 5530;
      };
    }
    {
      name = "mesh5 108+112 (05 §3.2)";
      expr = regulatory.block5 [
        108
        112
      ];
      expected = {
        lo = 5530;
        hi = 5570;
      };
    }
    {
      name = "mesh5 132+136 (05 §3.2)";
      expr = regulatory.block5 [
        132
        136
      ];
      expected = {
        lo = 5650;
        hi = 5690;
      };
    }
    {
      name = "weather radar 116+120 (05 §3.4)";
      expr = regulatory.block5 [
        116
        120
      ];
      expected = {
        lo = 5570;
        hi = 5610;
      };
    }
    {
      name = "weather radar 124+128 (05 §3.4)";
      expr = regulatory.block5 [
        124
        128
      ];
      expected = {
        lo = 5610;
        hi = 5650;
      };
    }
  ];
in
suite (lib.concatMap caseTests cases ++ definitions ++ helpers)
