# Contributing to Skein

Thanks for your interest. Skein is currently developed by one maintainer with the help of AI coding agents; outside
contributions are welcome but the process is lightweight for now.

## How work is organised
- The plan lives in [`docs/plan/`](docs/plan/README.md); the ordered backlog is
  [`docs/plan/12-execution.md`](docs/plan/12-execution.md) and is mirrored as GitHub Issues and Milestones.
- One issue = one pull request. Pick issues whose dependencies are closed.
- Design decisions are recorded as ADRs (see `docs/plan/02-decisions.md` and `docs/adr/`). Changing a decision means
  adding a new ADR, not editing an old one.
- Agents and humans follow the same rules: see [`AGENTS.md`](AGENTS.md).

## Development environment
`nix develop` provides every tool (see `AGENTS.md` for the commands). CI pushes build results to the public binary
cache `https://skein.cachix.org`; the flake declares it in `nixConfig`, so Nix asks once whether to use it (answer
yes, or add the substituter and key from `flake.nix` to your `nix.conf`). Builds work without it, only slower.
`git config blame.ignoreRevsFile .git-blame-ignore-revs` has `git blame` skip the commits that only moved code between
crates (GitHub reads the file by itself).

## Pull requests
- Branch from `main`, keep the change small, and link the issue (`Closes #N`).
- Commits follow [Conventional Commits](https://www.conventionalcommits.org) and carry a
  [DCO](https://developercertificate.org) sign-off (`git commit -s`).
- CI must be green (format, lint, tests, licence check). The maintainer reviews every PR and squash-merges it.

## Licensing
By contributing you agree that your contribution is licensed under the licence of the files you change:
AGPL-3.0-or-later (software), GPL-2.0-only (kernel-related code), CERN-OHL-S-2.0 (hardware), CC-BY-SA-4.0
(documentation). The repository follows the [REUSE](https://reuse.software) specification.

## Regulatory note
Skein transmits radio signals. Changes to channels, power limits or regulatory profiles are high-risk and need an
explicit maintainer decision. Operating a Skein node legally is the operator's responsibility.
