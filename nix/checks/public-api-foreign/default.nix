# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check public-api-foreign (#976): no foreign type in a crate's public API but its allow-list's (allowed.nix), read
# from the crate's rustdoc JSON (public-api-foreign.py), for each crate there with its default features and with each
# of its feature sets. rustdoc writes JSON only with `-Z unstable-options`, which `rustdocCodes` (RUSTC_BOOTSTRAP=1 for
# rustdoc alone) allows, as for checks.cargo-doctest-codes. The fixture (fixture/: `leaky`, which names `outside`'s
# types in every construct the walk reads) must fail it with exactly the report `report` holds, so the check is seen to
# fail for its reasons, and to read every construct.
{
  pkgs,
  lib,
  craneLib,
  strictCheckArgs,
  rustdocCodes,
}:
let
  json = name: value: pkgs.writeText name (builtins.toJSON value);
  rustdocJson = "-- -Z unstable-options --output-format json";
  # One crate with one feature set (null: the default ones): its rustdoc JSON, then the check.
  run =
    crate: features: allowed:
    let
      name = crate + lib.optionalString (features != null) " (--features ${features})";
    in
    ''
      cargoWithProfile rustdoc --locked -p ${crate} --lib ${
        lib.optionalString (features != null) "--features ${features}"
      } ${rustdocJson}
      python3 ${./public-api-foreign.py} "${name}" "$CARGO_TARGET_DIR/doc/${
        lib.replaceStrings [ "-" ] [ "_" ] crate
      }.json" ${json "${crate}-allowed.json" allowed}
    '';
  runs = lib.concatStrings (
    lib.mapAttrsToList (
      crate: lists:
      run crate null lists.allowed
      + lib.concatStrings (
        lib.mapAttrsToList (features: extra: run crate features (lists.allowed ++ extra)) (
          lists.features or { }
        )
      )
    ) (import ./allowed.nix)
  );
  # The fixture's list: every construct the walk reads allowed where it names `outside`'s types, but a variant's field,
  # a re-export and a trait impl; and one entry that allows nothing (a private field is no API).
  fixtureAllowed = [
    {
      type = "outside::Allowed";
      items = [
        "allowed"
        "MADE"
      ];
      reason = "a function's result and a constant's type";
    }
    {
      type = "outside::Foreign";
      items = [
        "Alias"
        "Kept::get"
        "Open::field"
        "Shaped::shape"
        "globbed"
        "impl Shaped for Foreign"
      ];
      reason = "a type alias, an inherent method, a public field, a trait's item, a glob re-export's item, an impl for it";
    }
    {
      type = "outside::Copyable";
      items = [ "Raw::other" ];
      reason = "a union's field";
    }
    {
      type = "outside::Shape";
      items = [ "bounded" ];
      reason = "a generic bound";
    }
    {
      type = "outside::Foreign";
      items = [ "Kept" ];
      reason = "allows nothing: `Kept`'s field is private";
    }
  ];
  # The report the check must give of the fixture, line for line: after a toolchain bump, the same report and a
  # changelog that touches no field the walk reads mean the walk still reads the new format.
  report = [
    "leaky: the foreign paths its public API names"
    "  Closed: sealed::Sealed, a stripped local bound"
    "  Alias: outside::Foreign"
    "  Kept::get: outside::Foreign"
    "  Leak::Variant: outside::Foreign  NOT ALLOWED"
    "  MADE: outside::Allowed"
    "  Open::field: outside::Foreign"
    "  Raw::other: outside::Copyable"
    "  Reexported: outside::Foreign  NOT ALLOWED"
    "  Shaped::shape: outside::Foreign"
    "  allowed: outside::Allowed"
    "  bounded: outside::Shape"
    "  globbed: outside::Foreign"
    "  impl Shape for Leak: outside::Shape  NOT ALLOWED"
    "  impl Shaped for Foreign: outside::Foreign"
    "FAIL"
    "leaky: unnameable names an item rustdoc does not describe, written sealed::Unnameable"
    "leaky: Leak::Variant names outside::Foreign, which its allow-list does not allow there (allowed.nix)"
    "leaky: Reexported names outside::Foreign, which its allow-list does not allow there (allowed.nix)"
    "leaky: impl Shape for Leak names outside::Shape, which its allow-list does not allow there (allowed.nix)"
    "leaky: its allow-list allows outside::Foreign at Kept, which no public item names: drop it"
  ];
in
craneLib.mkCargoDerivation (
  strictCheckArgs
  // {
    pname = "skein-public-api-foreign";
    nativeBuildInputs = strictCheckArgs.nativeBuildInputs ++ [ pkgs.python3 ];
    RUSTDOC = lib.getExe rustdocCodes;
    buildPhaseCargoCommand = ''
      CARGO_TARGET_DIR=''${CARGO_TARGET_DIR:-target}
      ${runs}
      cp -r --no-preserve=mode ${./fixture} fixture
      cargo rustdoc --offline --manifest-path fixture/Cargo.toml --target-dir fixture/target -p leaky --lib ${rustdocJson}
      if python3 ${./public-api-foreign.py} leaky fixture/target/doc/leaky.json ${json "leaky-allowed.json" fixtureAllowed} > leaky.log; then
        cat leaky.log
        echo "FAIL: fixture/ passed the check, which must refuse its foreign types"
        exit 1
      fi
      diff -u ${pkgs.writeText "report" (lib.concatLines report)} leaky.log
    '';
  }
)
