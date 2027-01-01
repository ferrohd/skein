# ADR-226 radiod's shell keeps an upper bound of each band's TX level across radiod's restarts; an adopted band takes the higher of it and radiod's own level, or is stopped where it cannot know **[Amended by ADR-227: items 4 and 6, a TX power set that does not report done leaves a bound, or an estimated level unknown]**

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-225 item 3 (the level in force of an adopted band) and ADR-191 item 1 (the TX
  power an adoption records) (risk:high: TX power)
- **Issue / PR:** #969, #979; follow-up #987

## Decision
Owner decisions of 2027-01-01 on #969 and on #979's review (risk:high).

### The core (skein-radio-core)
1. **What is kept:** for each band, a TX power level and the index of the interface it bounds, kept by radiod's
   shell in its runtime directory, `/run/skein/radiod` (ADR-209). It is **at or above the level in force** on that
   interface: an upper bound, never an estimate from below. The core's type is `LevelBound { interface, at_most }`.
2. **Where it enters:** with the observation, `Observation::with_level_bounds(PerBand<LevelBoundReading>)`, next to
   the shell's other reads. Per band, `LevelBoundReading` is `Unread` (the shell hands no bounds: it keeps none yet),
   `Failed` (it keeps bounds and could not read them) or `Read(Option<LevelBound>)` (it read them: the band's bound,
   if one is kept). `Observation::new` hands `Unread`. The core reads it only when it records an adoption (ADR-191).
3. **Staleness:** a bound counts only for the interface the band's link reading names in the adopting observation. One
   of another index bounds an interface a driver reload or a re-creation replaced, and counts as none kept. No boot
   id: `/run` is a tmpfs, so no bound survives a reboot.
4. **The record's level is typed, and one that is not exact is set once (owner decision of 2027-01-01):**
   `KnownLevel::Set(level)`, a set that reported done, exact; or `KnownLevel::AtMost(level)`, a bound. A started or
   adopted band's record is a `StartedLevel`: `Known(KnownLevel)`, `Estimated` (no level known: the plan's formula
   level estimates it, as ADR-225 item 3 has it) or `Unknown(LevelUnknown)` (item 6). The TX-power stop (ADR-225 item
   3) takes `Set` or `AtMost` as the level in force. The planner treats a record that is not exact (`AtMost` at any
   level, `Estimated`, `Unknown`) as no level set: on a running band whose link is read it plans the formula's level
   once (`set-tx-power …: not-set`), even where the bound equals it or a read-back after the join shows it. Once that
   set reports done the record is `Set`, so a read-back at the level settles the band and a later unread link stops
   it for no unknown or higher level. A read-back at another level plans `read-back-differs`, as for any band; a set
   that fails is planned again at the next trigger (ADR-189).
5. **Precedence, the higher:** an adoption records the higher of radiod's own level (the one it set on its own
   interface, ADR-225 item 3) and the band's bound on the band's interface; of two at one level, the exact one. Both
   are at or above the level in force. Within a run the bound exceeds radiod's own level only where a later, higher
   set did not report done (ADR-192's `command-timeout`), which may have applied. This holds within a run (the
   adoption of a start that timed out, ADR-191 with ADR-192) as after radiod's restart. The bound replaces the plan's
   formula estimate, above or below it.
6. **An unknown level stops the band (owner decision of 2027-01-01):** where the shell keeps bounds and none counts
   for the band's interface (`Read(None)`, or one of another index: `not-kept`), or none is readable (`Failed`:
   `unreadable`), the adopted band's level is **unknown**, whether radiod set a level on its own interface or not, as
   a higher set that did not report done may have left it above radiod's own level. While its link is unread and its
   unit may run (read running, or unread), the band is stopped: `stop: tx-power-unknown (not-kept)` or
   `(unreadable)`. Once its link is read, the formula's level is set once (item 4); a band that was stopped sets it
   before its start (ADR-193 item 2).
7. **No bounds handed:** with `Unread`, an adoption records radiod's own level, or the adopted plan's formula estimate
   (`Estimated`), as ADR-225 item 3 has it. That is every observation until the shell's part below lands.

The core's part is in #979. The shell's part comes after #840 (S3.01m), which rewrites radiod's shell; #969 tracks it.

### The shell's contract (skein-radiod, after #840)
1. **When the bounds are handed:** with every observation, as each may adopt a band: at radiod's start, or whenever
   the shell finds a band running that radiod has no record of (ADR-191), and from S3.04 where the core decides the
   adoption from the shell's reads (ADR-197).
2. **The index an entry names:** the one `BandAction::SetTxPower` names (`interface`), which the core takes from the
   band's link reading: the interface a start after the set takes its proof of IPv6 off on (ADR-180 item 9), or the
   one the band runs on. It is the index an adoption compares (the core's item 3). The shell sets the level on that
   interface alone: per interface, or through its wiphy on ADR-193 item 3's per-wiphy path, which that item takes only
   where the wiphy carries one band; a per-wiphy set on a wiphy with both bands would change the other band's level
   without its entry.
3. **The write order:** before each `set-tx-power`, where the file holds an entry for the band **on the interface the
   set names**, the shell writes the higher of that entry and the new level. Where it holds none for that interface
   (none for the band, or one of another index), or the band is `Failed`, it writes nothing for the band before the
   set. Once a set reports done, it writes the new level for the band on that interface: that write alone creates an
   entry. A set that fails, a timeout included, writes nothing after it: the entry written before it stays, so a
   failed set never lowers it. If the write before a set fails, the request is not sent: the action fails. If the
   write after a set that reported done fails, it is logged and changes nothing else: the entry written before the set
   is still at or above the level in force.
4. **Atomicity:** each write replaces the whole file: a temporary file in `/run/skein/radiod`, then `rename(2)` over
   the old one, so a torn file cannot be read. The write before a set has returned before the nl80211 request is sent.
   Both writes run in the one task that owns the core (ADR-175), so no other write comes between. No `fsync`: the file
   outlives radiod's process, not a power loss, and `/run` is a tmpfs.
5. **Reading:** the shell reads the file at its start and holds what it reads and writes after. A file that does not
   exist keeps no bounds (`Read(None)` for each band), as before radiod's first set in a boot. A file it cannot read,
   or whose content it cannot parse, is `Failed` for each band, never "nothing kept", until a set on the band reports
   done and its entry is written (item 3). When the shell replaces the file while a band is `Failed`, it writes no
   entry for that band, so a later read gives none kept (`Read(None)`), which the core treats as it treats unreadable
   (the core's item 6).
6. **Units and keys:** the level is the whole-dBm `TxLevel` the plan set (`set-tx-power`'s level), not the driver's
   mBm read-back. Entries are keyed by `Band`'s text form (`mesh24`, `mesh5`). The shell removes no entry and not the
   file within a boot; a band's entry changes only by that band's next write. A stop of radiod's unit removes its
   runtime directory with the file and the bands' configurations (ADR-209), and radiod's next start adopts no band
   (ADR-191).
7. **Format and acceptance:** the file's name and format are the shell part's PR's (#969). Its acceptance: a
   round-trip test of the format (what is written reads back the same), a fixture of the file, and tests with a fake
   port that:
   - the write before a set precedes its request;
   - no write comes before a set on an interface without an entry, or on a `Failed` band;
   - a failed set writes nothing after it;
   - a failed write before a set sends no request;
   - a replaced file holds no entry for a `Failed` band.

## Why
- **ADR-225's residual:** after radiod's restart, an adopted band recorded no level, so its level in force was the
  adopted plan's formula level. An antenna change or power request written while radiod was down, for example by a
  crash between `/apply`'s write and its plan, made that the new level, not the one the band transmits at. While its
  link is unread, the TX-power stop (ADR-225 item 3) then did not fire.
- **An upper bound is the safe direction:** the stop fires when the formula's level is below the level in force. A
  bound above the one in force can only make it fire too often, as ADR-225 already accepts for a lower card maximum.
  A level below it could hide a band that transmits above its limit. Writing the level only after the set would
  leave that gap in the window between the set and the write; raising an existing entry before the set closes it. The
  order follows ADR-191 item 3's: a crash leaves the state that fails safe.
- **No entry from a set that has not reported done:** a bound written from the new level alone, where no entry
  exists, would be below a higher level the interface may carry with no entry recording it (#979's second review): a
  band adopted `Unknown` after a lost file at 22 dBm, its set of 20 dBm written as the bound and timing out, and after
  the next restart `AtMost(20)` with the formula at 20 stops nothing. With no entry, the core takes the level as
  unknown and stops the band (item 6). On a new interface nothing transmits before its first set reports done, as the
  start follows the set, so the normal path loses nothing.
- **One set for a record that is not exact:** a read-back at the formula's level does not make the record exact, so
  without the set an `Unknown` or an `AtMost` above the formula would stop the band again at each unread link, one
  outage after another (#979's second review). One redundant set at the first read link costs less.
- **The set names its interface:** the set's target and the entry's key are one value by construction, as a start
  names its interface through its proof (ADR-180 item 9), so the shell correlates nothing.
- **The higher of two bounds:** both are at or above the level in force, so the higher can only over-stop. Taking
  radiod's own level over a higher bound would put the level in force below a set that timed out and may have
  applied (#979's review): own 14 dBm, a set of 15 dBm that timed out, then an `/apply` to 14 dBm stopped nothing.
- **A bound is not a level set:** read as exact, a bound equal to the formula's level would plan no set, and a band
  whose set never applied would stay below its level until a read-back showed it (ADR-193, ADR-189's retry).
- **An unknown level stops:** within a boot, radiod sets a level before every start and the shell writes the band's
  entry once that set reports done, so a running band with no entry for its interface is an anomaly: the file was lost
  or unreadable, a write after a set failed, or the band was started outside radiod. Falling back to the formula
  would reopen ADR-225's residual silently.
- **`LevelBoundReading`, not `Reading`:** an unreadable file must differ from none handed, as the first stops the band
  and the second keeps today's estimate. `Reading` has two states, and a failed kernel read is its `Unknown`; a
  third variant there would give every kernel reading a state it cannot have.
- **The interface index is the interface's identity within a boot:** Linux v7.3 allocates an index cyclically per
  network namespace and does not reuse it until the 31-bit range wraps (`net/core/dev.c:10916`,
  `dev_index_reserve`, `xa_alloc_cyclic`), unless one is requested explicitly, which radiod does not do. A bound
  kept for another index was set on an interface that is gone.
- **`/run` is a tmpfs:** ADR-209 keeps radiod's runtime directory across radiod's restarts
  (`RuntimeDirectoryPreserve=restart`) but nothing keeps it across a reboot, after which every interface is new.

## Rejected alternatives
- **A bound written before every set, from the new level where no entry exists:** see *Why*.
- **The repeated stop stated instead of one set:** a band whose read-back matches would go down at each link outage.
- **Radiod's own record always wins, a bound only filling a record with none:** it drops the bound of a later set
  that timed out (the review's case above).
- **The formula's estimate where no bound counts:** it reopens ADR-225's residual for the anomalies above, and the
  status could not show it.
- **A `Failed` variant of `Reading`:** see *Why*.
- **The last level set, written after the set reports done:** a crash between the set and the write leaves the older
  level, below the one in force where the new one was higher.
- **A boot id with the bound:** the tmpfs already discards it at a reboot, and the core would need the current boot
  id as one more input.
- **The bounds as an argument of `RadioCore::start`:** it would change #840's call, it would miss the adoptions within
  a run, and the core would have to hold them until the adoption.
- **The bound on the adoption proof (`Adopted`):** ADR-197 replaces that proof with the core's own decision over the
  shell's reads in S3.04; the bound is one of those reads.

## Consequences
- skein-radio-core (#979): `LevelBound`, `LevelBoundReading`, `KnownLevel`, `StartedLevel`, `LevelUnknown`,
  `Observation::with_level_bounds`, the adoption's rule of items 3 to 7, one `not-set` for a record that is not exact,
  the stop reason `tx-power-unknown`, and `BandAction::SetTxPower { interface }`.
- An adopted band whose read-back matches the formula's level, bounds handed or not, now gets one set after its
  adoption (item 4), where ADR-191 item 1 let the read-back settle it.
- skein-radiod (after #840): the shell's contract above. #969 tracks it.
- #987 (risk:high, before #45): a running band's set that does not report done leaves the record
  `AtMost(max(old, new))`, with the same type.
- Under L5 (05 §6.2), which no shipped profile reaches, a start sets no level and keeps no bound, so after radiod's
  restart such a band is stopped while its link is unread.
- 05 §5.4's row for an unread interface; ADR-225 and ADR-191 marked.
