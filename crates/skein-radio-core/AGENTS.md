# skein-radio-core

`skein-radiod`'s decisions (ADR-175): the desired and observed state, and the plan of actions with their reasons, a
level-triggered reconciler. The root `AGENTS.md` applies; this file adds to it.

## What it never has
- No async runtime (tokio included), sockets, files, threads, processes, environment reads or clock reads: time is
  the `now` argument. Its tests take their one instant from `testing::start()`.
- No dependency on `skein-api`, `skein-proto` or an adapter crate (`skein-netlink`): skein-api depends on the core and
  converts its plan into `/state`'s body (ADR-198), and kernel types are converted in the shell (ADR-175 item 6). No
  serde either: the body writes the core's kinds by their text forms. Its dependencies are its list in
  `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`).
- No hash map whose iteration order reaches a plan, an outcome, a command or the status.
- No secret in a reason, an outcome, the status or any `Debug` or `Display` output. The passphrase stays inside the
  validator's plans, shared through their `Arc` (ADR-115), and is compared only by `Passphrase::is_same_as`.

## Invariants
- `Desired` comes only from a node's `Assessment` and holds the validator's own plans, cloned, so their proofs stay;
  a preview's assessment cannot become one.
- The planner reads the whole desired and observed state, never what woke the core (ADR-175 item 4, ADR-183).
- Each band is planned alone: a band its verdict keeps down, or whose action fails, takes no other band with it (B16). A
  band's actions come in 05 §5.2's order (ADR-196, ADR-210): stop, regdomain, coverage class, create interface, IPv6
  off, TX power, start, and `mesh_nolearn` after the join, so a band never joins at the driver's default power and its
  level is set on an interface that exists and never came up with IPv6; one function, `plan::in_order`, sets that order
  (ADR-193, ADR-196, ADR-210), and `BandAction`'s variants, so `BandActionKind::VARIANTS`, follow it (a test pins them;
  skein-api checks a body's actions against them). The interface is created where it is read not to exist, for every
  card; an interface radiod created and has not started the band on (`Applied::InterfaceCreated`) is its own, so the
  next start uses it, and no interface is created under a unit that may run a supplicant (read running, or unread): it
  is stopped first (ADR-196 item 4). While a band's link is unread, no interface is created, nor `ipv6-off`, the TX
  power, a start or `mesh_nolearn` planned (ADR-217): unread is not absent, and a creation over an interface that
  exists fails at every trigger. A stop that is due and the card's settings still come; a band left nothing else is
  `link-unread`, a running one too. A band with an interface whose unit may run and whose formula level is below the
  level radiod knows to be in force (the one it set last on the interface, the bound of a set that did not report
  done, ADR-227, or the bound its shell kept, ADR-226, or, on a band adopted while the shell hands no bounds, the
  formula's level of its plan) is stopped while its link is unread, as the lower level cannot be set (ADR-225,
  risk:high); so is a band whose level radiod cannot know (`tx-power-unknown`): adopted while its shell keeps bounds,
  with none for the band's interface or none readable (ADR-226), or an estimated level whose set did not report done
  (`set-failed`, ADR-227).
  A record whose level is not exact (a bound, `KnownLevel::AtMost`; an estimate; an unknown level) is no level set: a
  running band whose link is read is set the formula's level once, even where its read-back shows that level, so its
  record becomes exact (ADR-226 item 4). A TX power set names the interface the band's link reading names, the one the
  start after it takes its proof on or the one the band runs on: the set's target and the key of the shell's bound.
  The TX power is set before every start, except where the formula's only term is the unread card maximum (05 §6.2,
  L5; no shipped profile reaches it). A level set before a start that did not report done is kept as the interface's
  level in force, for the TX-power stop alone: it never lets a start skip its set, as every start sets it again
  (ADR-193 item 2). A TX power and a `mesh_nolearn` reading exist only on a joined link (`MeshLink::Joined`): before
  the join mac80211 reports no level (ADR-193 item 1) and the kernel reads `mesh_nolearn`'s defaults, and a missing
  reading changes nothing.
- IPv6 is turned off on every new interface, on one a band starts on that is not read with it off, and on a band that
  runs whenever it is read on (ADR-180 item 3, ADR-210). A start takes an `Ipv6Off`, which only `observed` mints, from
  IPv6 read off on the interface the link reading names by its index (ADR-180 item 9; a reading of another index, as
  from before a driver reload, mints none): so a start and the `ipv6-off` before it are never in one plan, and a new
  interface starts a trigger later, its TX power right before the start in that plan. The node's coverage class (04
  §4.2: one value for the card, the longer of the profile's two distances, as `iw phy set distance` computes it; A18
  refuses a longer distance than class 255 covers at build time) is set only on a card read with another, never on one
  its quirk module rules out (`Coverage::Unsupported`, hwsim; `Coverage::Unverified`, ADR-211) or unread. `mesh_nolearn`
  is set only on a band that runs and is read joined with it off, never in a plan that starts the band: the kernel
  refuses it before the join. None of the three leaves a record: their read-backs decide.
- Verifying a run runs nothing: a band whose action failed is planned again at the next wake-up, at the latest the
  periodic observe, with no backoff and no state kept for it (ADR-189).
- A run's report (`Ran`) is built only from the plan that ran (`Plan::ran`, which consumes it; a `Plan` is not
  `Clone`): the shell says of each band `Done` or `Failed { at, error }`, and the core records that band's own actions
  before the failed one, and never the failed one as done. A failed TX power set may have applied, whatever its error
  (ADR-192), so it leaves the record a bound at the highest of its level, the one before and the level read back
  before it, or an estimated level unknown (ADR-227). Only the planner builds a `BandAction` (its variants are
  `#[non_exhaustive]`), and a band has one action of each kind at most (`plan::in_order`).
- A `Step` has at most one command, the one its outcome asks for; only the core's constructors make one.
- The core acts on each band's unit (ADR-196 item 5): a band that should run never settles with its unit read
  `inactive` or `failed` but while its link is unread (it is started again, `unit-stopped`, retried per trigger,
  ADR-189; the restart waits for the link, ADR-225 item 4), and a band whose verdict is down never ends a plan with
  its unit possibly running (read running, or unread): it is stopped, an unread one at every trigger. A failed unit of
  a down band runs nothing and is not stopped.
- A band radiod has no record of starting is recorded as started only when the shell adopted it (`Adopted`, ADR-191):
  with the plan the shell's check passed for and no exact TX power, so the TX power reconciles. Its level for the
  TX-power stop is the higher of the level radiod set on its own interface (ADR-225) and the bound its shell kept for
  the band's interface (`LevelBound`, ADR-226); unknown where the shell keeps bounds and none counts for that
  interface, or none is readable; with no bounds handed, radiod's own level or the plan's estimate. Otherwise an
  interface it did not create is `unrecorded` and starts again. An adoption replaces no record of a start, and one
  whose own readings do not show its interface and its unit running is refused (ADR-191 item 1); the status says what
  each adoption came to. The core never makes an `Adopted` from its own state; from S3.04 its only constructor is the
  core's adoption decision over the shell's reads (ADR-197).
- A mounting change touches `mesh5` only, an antenna change only that band's TX power, and a changed passphrase
  starts every running band again (05 §5.3, ADR-115's follow-up).
- Readings are compared exactly, in their units' own rounding (ADR-183 item 5).
- Every action's reason, a settled band's reason and every outcome has a `kind()` whose text form round-trips in a
  test. Every label enum (each with a `TextForm` impl: the reasons' and the actions' kinds, `PlanChange`,
  `OutcomeKind`, the wake-ups, the unit readings, `Adoption`, `LevelUnknown`) meets skein-common's `Kind` contract,
  pinned beside its impl with `const _: () = is_kind::<…>();` (ADR-216): none is an error's kind, so no `HasKind`
  names it. The crate's one error, `NoSuchAction`, keeps its string `kind()` until #1002 moves it to `HasKind`.
- The periodic full observe (`PERIODIC_OBSERVE`, ADR-183 item 4) is the core's one deadline until DFS (S3.06).
