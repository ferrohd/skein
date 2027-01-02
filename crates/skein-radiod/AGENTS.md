# skein-radiod

radiod's shell around skein-radio-core (ADR-175): it loads the node's configuration, runs the core's loop, reads what
it observes through its ports and publishes one snapshot per step. The root `AGENTS.md` applies; this file adds to it.

## What it never has
- No decision of its own: the core plans, the shell runs and reports. No conversion of the core's or the validator's
  types into API bodies but skein-api's own (ADR-198).
- No clock read but tokio's, in the loop alone (`tokio::time::Instant::now`), so `start_paused` tests hold; the core
  gets it as its `now`.
- No ping from any task but the loop that owns the core, and only through skein-runtime's `Daemon::ping` (ADR-192
  item 1); none while a supervised task has ended. Every port call goes through `shell::call`, which pings first.
- No command raced or cancelled: each port call is awaited, bounded by its connection (`Bound::Within(COMMAND_BOUND)`,
  ADR-208). No command starts once the stop is requested.
- No adoption yet (`Adopted::checked` is never called): ADR-191 item 1's reads come with S3.02 and S3.04.
- No TX level bounds yet: every observation is `Observation::new`'s, whose bounds are `Unread` (ADR-226 item 7). The
  shell's part of ADR-226, the file in `/run/skein/radiod` and its writes around each `set-tx-power`, is #969.
- No secret in a snapshot, a log or a metric: snapshots are skein-api bodies, and the core's `Display` names none.
- No error kind as text: each of radiod's errors has a `…Kind` enum with strum text forms, which its `kind()` gives
  and its logs take (ADR-216). `Failure` holds the leaf causes, each its own label, and implements skein-common's
  `HasKind`, which skein-runtime's `run` logs.

## Invariants
- The lifecycle is typestate: `Started` once the first plan is made, `Ready` once `READY=1` is sent, and only
  `Ready::run` runs the loop. A stop requested before `READY=1` sends none (#1006) and is `Readiness::Stopping`:
  radiod then runs no command. radiod observes and plans before `READY=1`, so `/state` always has a plan: its `watch`
  exists only from the first plan's `LastPlan` (#659, 2027-01-01). `main`'s `life` is the one sequence; tests run it.
- One task owns the core and is its only writer: the loop. A step's command runs before any other input (ADR-175
  item 5).
- One snapshot per configuration load and per step (`Shell::step` publishes once). Every plan is logged with its
  reasons, at info, or at debug when it is a `nothing-to-do` the same as the last plan (#840's review); an action that
  fails is logged once, with its error's chain.
- An action no port runs yet fails with `ActionError::NoPort`, reported as the band's first action with its kind's
  label (ADR-189; #659, 2027-01-01): a run is never reported done that did not happen, and each trigger runs a band's
  plan once.
- The bands' units are the ones `radios.nix` names (`skein.radios.supplicantUnits`, internal and read-only), held to
  them by the fixture `tests/fixtures/supplicant-units.json` (`nix/checks/rust-fixtures/fixtures.nix`,
  `checks.rust-fixtures`).
