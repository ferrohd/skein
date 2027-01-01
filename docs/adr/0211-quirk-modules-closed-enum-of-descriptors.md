# ADR-211 Quirk modules are a closed enum of const descriptors; a TX power path the plan does not give starts no band

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-185 items 3 and 4 (the descriptors' shape; the hwsim card's checks), the S3.03
  row's "trait", ADR-192's Consequences (S3.03's reload task) and ADR-059's B2 (the hang text); 03 §5, 04 §13, 07
  §6.3, §7 and §8.1 (the hang sign)
- **Issue / PR:** #46 (S3.03)

## Decision
Owner decision of 2026-12-31 (risk:high: the TX power path, ADR-193 item 3); mt7915e's TX power path, mt7996e's
coverage class and the reload label (items 2 and 7) from the owner's follow-up answers (2026-12-31/2027-01-01).
1. **A closed enum:** `QuirkModule` is an enum (`hwsim`, `mt7915e`, `mt7996e`, `ath12k`), chosen from the card by an
   exhaustive match. Each driver's file exports a `const` descriptor: its TX power path, its coverage class, its
   reload, its hang signs and its radar. Every match on them is exhaustive, with no `_` arm. No trait, no `dyn`.
2. **`Unverified` where docs/plan give no value:** a descriptor field reads `Unverified` (a variant, never a default)
   unless docs/plan give its value, and S3.03's PR cites the source of each value it writes. An `Unverified` TX power
   path fails `SetTxPower` with the kind `tx-power-path-unverified`, so no band starts on that card until WPR measures
   its path, as V-REG-19 does for mt7915e and mt7996e: the fail-safe side. An `Unverified` coverage class is not
   planned, with its reason (ADR-210). hwsim's fields all have sources: TX power per wiphy (ADR-193 item 3), no
   coverage class (ADR-210), a reload refused with `radios-owned-by-simulator` (ADR-185 item 2), no hang sign (08 §2.2:
   firmware behaviour is the bench's), radar from the scenario (ADR-185 item 1).
   - **mt7915e's TX power path reads `Unverified` until V-REG-19** confirms one wiphy per band (WPR.2), the condition
     ADR-193 item 3 puts on its per-wiphy path. Until then no band starts on the reference card (AW7916); the
     simulator runs hwsim, per wiphy, which S3.02's VM test verifies.
   - **mt7996e's coverage class reads `Unverified`:** the driver drops a class set while its phy is not running (Linux
     7.4 `mt7996/mac.c:2139-2140`), so its place, after the join, is decided at WPR (ADR-210 item 4).
3. **The card reaches radiod as a `--card` argument** of its unit, from `skein.radios.wifi.card`, which gains `hwsim`.
   Two assertions: `platform == "sim"` ⇒ `card == "hwsim"`, and `card == "hwsim"` ⇒ `platform == "sim"` or
   `skein.hwsim.enable` (a hwsim VM test outside the simulator).
4. **A hang sign is the driver's printk format with its source line.** mt76 prints `Message %08x (seq %d) timeout`
   (Linux 7.4 `drivers/net/wireless/mediatek/mt76/mt7915/mcu.c:165`), which 03 §5, 04 §13, 07 §7 and §8.1 now quote
   in place of "message timeout".
5. **Descriptor parts without a reader yet** (the hang signs until S4.09, the radar field until the bench) stay, each
   under `#[expect(dead_code, reason = "…")]` naming its reader, which fails once the reader lands.
6. **ADR-192 item 3's reload runner comes with the first module that reloads** (deferred): in S3.03 every module
   refuses a reload at once, so nothing outlasts the bound and nothing is spawned.
7. **The stubs refuse a reload with `reload-not-implemented`,** beside hwsim's `radios-owned-by-simulator`: 07 §8.1
   names two reload methods and gives neither to a driver, so a stub's reload method reads `Unverified`.

## Why
- **The set is closed and chosen at run time:** AGENTS.md asks for enums, exhaustive matches and generics over `dyn`,
  and ADR-185 item 3 calls the descriptors pure data. A sealed trait over four zero-sized types would carry a type
  parameter through the shell and build its loop four times, for data.
- **No guessed path, not even a likely one:** a wrong path can apply late, as mt7915e applies a per-interface level
  only at the next channel-context recompute, leaving the band at the regulatory database's maximum meanwhile (ADR-193
  *Why*, 05 §2.3). mt7915e's per-wiphy path rests on one wiphy per band, which only V-REG-19 confirms. Refusing to
  start is the safe side of not knowing (AGENTS.md *Never guess values*).
- **`--card`:** the card is an image option (07 §4), not a node setting `node.toml` may change, and an argument needs
  no new file or format.
- **The assertions:** a sim node with a hardware card's module would plan that card's TX power path and reloads on
  hwsim; a hardware node with hwsim's module would skip its coverage class and refuse every reload.
- **The hang text:** "message timeout" matches no line the kernel prints; `mt7996/mcu.c:229` prints the same format,
  but nothing in docs/plan ties it to the AW7990's hangs, so mt7996e's reads `Unverified`.
- **Dead code:** skein-radiod is a binary (ADR-175 item 8), whose unread fields warn; an `expect` names the reader and
  fails once the reader exists, so it cannot outlive its reason.
- **The runner:** no module reloads before the bench (07 §8.1 names two methods, none per driver), and the trigger is
  S4.09's.

## Rejected alternatives
- **A sealed trait over zero-sized types:** the word "trait" kept, at the cost above. **`dyn Quirk`:** against
  AGENTS.md's generics.
- **Stub values from mac80211's generic behaviour** (ath12k per interface): unmeasured, on a regulatory path.
- **mt7915e per wiphy before V-REG-19,** as ADR-193 item 3 expects it: the reference card would transmit on a path no
  measurement has confirmed.
- **mt7996e takes mt76's hang sign now:** a value docs/plan do not give.
- **`Environment=SKEIN_CARD`; a hardware file `/etc/skein/hardware.toml`:** an environment variable or a new file and
  format where an argument does. **`defaults.toml`:** the card is no node setting.
- **`lib.mkDefault "hwsim"` without assertions:** nothing stops a sim node on a hardware card's module.
- **The substring "timeout":** matches unrelated lines. **Regex strings:** `regex` as a direct dependency.
- **Each descriptor part added with its reader:** ADR-185 item 3 lists them all, and S4.09a moves the module whole.
- **The reload runner now, under `#[expect(dead_code)]`:** code with no caller.

## Consequences
- S3.03 (#46): the enum and its four descriptors, `--card`, the assertions, `hwsim` in the option and its
  `nix/lib/pending.nix` row removed; risk:high. It depends on S3.01m, radiod's crate, and S3.02 on it, so S3.02 reads
  the TX power path and the coverage class from the descriptors.
- S4.09: linkd matches the kernel log against a sign's format.
- Hardware nodes on the reference card run no band until V-REG-19 closes at WPR.2 (10); the simulator and the VM
  tests, on hwsim, are not affected.
- 03 §5, 04 §13, 07 §7 (linkd's row) and §8.1: the hang sign; 07 §6.3: radiod's quirk modules include `hwsim`; 07 §7.6
  and 10's V-REG-19: mt7915e's `Unverified` path. 12 §5: S3.03 says "quirk module". ADR-185, ADR-192 and ADR-059 (B2)
  marked.
