# ADR-099 Node modules build Skein's crates from their own nixpkgs, with the flake inputs passed by `importApply` **[Amended by ADR-221: items 1–2, one keyed provider gives every exported module the scope]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-085 item 7 (how the package scope gets the crates in a module); 07 §3
- **Issue / PR:** #29 (S2.03)

## Decision
Owner decision while planning S2.03, the first node image with a Skein binary.
1. **The flake passes the inputs the crates need to `nixosModules.skein`** with nixpkgs' `lib.modules.importApply`:
   crane and rust-overlay's `lib.mkRustBin` (`rustInputs`). `nix/modules/skein` is a function of them.
2. **The module builds Skein's package scope from the configuration's own nixpkgs,** crates included, and gives it to
   the modules below as the module argument `skeinPkgs`. Each module takes its package through a `package` option that
   defaults to the scope, as ADR-085 item 7 says (first: `skein.wpaSupplicant.package`,
   `skein.staticMesh.package`).
3. **The Rust toolchain comes from `mkRustBin`,** for the flake's own scope too: nixpkgs needs no overlay, and
   `rust-toolchain.toml` still pins the release (ADR-074).
4. **One derivation per binary:** the check `node-rust-packages` fails if a node's binary is not the very derivation of
   the flake's `packages.<system>`, which CI builds and pushes to the cache.

## Why
- **State of the art:** `importApply` is nixpkgs' answer for "a module in a file that refers to values from a different
  scope, such as that in a flake" (`lib/modules.nix`), without `specialArgs` that every user of the module would have
  to pass.
- **ADR-085 item 7 as written:** modules take their packages from the scope, built from their own nixpkgs. A node on
  another nixpkgs, or a cross-compiled image (`rust.nix` makes the toolchain a function for that), gets crates built
  for it.
- **Nothing rebuilt:** moving the toolchain from the overlay to `mkRustBin` left every derivation as it was (`skein-sim`,
  the checks, the dev shell), and a node's crates are the flake's.

## Rejected alternatives
- **flake-parts `moduleWithSystem`/`withSystem`:** the module would get the flake's `packages.<system>`, built from the
  flake's nixpkgs rather than the configuration's, and no cross builds: an aarch64 image would need an aarch64 builder.
- **A `package` option per binary that each host and VM test sets,** as `skein.simhost.package`: every daemon would
  repeat the wiring in every host and test.
- **An overlay:** ADR-085 item 7 rejected it for the scope (it replaces nixpkgs' packages of the same name).

## Consequences
- **Nix:** `nix/modules/skein` takes `{ rustInputs }`; `nix/pkgs` takes `rustInputs` instead of `crane`;
  `nix/rust.nix` takes `crane` and `mkRustBin`; `nix/flake/per-system.nix` passes them and uses nixpkgs without an
  overlay.
- **Tests:** the check `node-rust-packages`.
- **S3+:** each daemon's module adds its `package` option from `skeinPkgs.rust.packages`.
- **Docs:** 07 §3; ADR-085 marked.
