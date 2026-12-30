# ADR-082 `linux-skein`: stock latest-stable kernel with checked config fragments **[Amended by ADR-109: items 1 and 2, an out-of-tree cfg80211; ADR-131: item 2, the re-checks look for its IGTK fix upstream; ADR-170: item 2, the series is 7.4]**

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** details ADR-062 (how the latest stable kernel is taken and bumped); amends 07 §5.1 (in-tree
  `BATMAN_ADV` shadowed, not disabled) and the S1.09 task; adds regulatory kernel guards to 05 §5.1. risk:high
- **Issue / PR:** #21 (S1.08)

## Decision
Owner decisions taken while planning `linux-skein` (S1.08).
1. **The stock kernel, with its config checked against our fragments.**
   - `linux-skein` is nixpkgs' `linuxPackages_latest`, prebuilt by Hydra and served from the binary cache.
   - The config fragments in `nix/pkgs/linux-skein/fragments` (one file per area, GPL-2.0-only) are requirements,
     written as nixpkgs structured-config values. `module` is met by m or y, `yes` only by y, `no` by n or an unset
     option.
   - `checks.kernel-config` verifies the stock config against them, per system: x86_64 in `nix flake check`, aarch64 in
     the arm CI job. Every required option must also be defined in the kernel's Kconfig, so a misspelt option fails.
   - The VM test `kernel` repeats the check on the running kernel's `/proc/config.gz` and exercises each area.
   - **When we would build our own:** the day a fragment must differ from the stock config (SoM patches at G1, a
     missing option). It becomes `linux_latest.override { structuredExtraConfig = …; }`, with a separate CI build job
     and Cachix.
2. **The series is pinned (7.3).**
   - Point releases (7.3.x) arrive with `flake.lock` updates.
   - A nixpkgs update that moves `linuxPackages_latest` to a new series fails `checks.kernel-config` until the series is
     bumped in `nix/pkgs/linux-skein`. The N17 re-checks go with that bump: out-of-tree batman-adv + fast-repair patch,
     wpa_supplicant patches, Wave5 firmware.
3. **Regulatory guards** (05 §5.1):
   - `CFG80211_REQUIRE_SIGNED_REGDB=y`
   - `CFG80211_USE_KERNEL_REGDB_KEYS=y`: the stock wireless-regdb is verified with the keys built into the kernel
   - `CFG80211_REG_RELAX_NO_IR=n`
   - `CFG80211_REG_CELLULAR_HINTS=n`

   All four match the stock config today. The Skein key directory (`CFG80211_EXTRA_REGDB_KEYDIR`) follows with the
   custom `skein-ham` regdb (L5).
4. **In-tree batman-adv is shadowed, not disabled.** The stock kernel builds `BATMAN_ADV` as a module. kmod's depmod
   searches `updates/` first (`tools/depmod.c`), and the pinned batman-adv installs there, so only the pinned module can
   load. S1.09's VM test proves it: the loaded module is the pinned version, from `updates/`.

## Why
- **The stock config already meets every requirement** of 07 §5.1 and of the rules in 04 §7/§11, on both architectures
  (checked against `linuxPackages_latest` 7.3.9). The planned config change, `BATMAN_ADV` disabled, is met by module
  precedence.
- **Our own build costs far more than it gains while the config is identical.** Hydra builds this kernel in 26 min on
  large builders. A 4-vCPU GitHub runner would need hours per kernel update per architecture, past the 90-min
  `flake-check` limit, with the runner's disk cleared first. It would also cost about 0.9 GiB per kernel per
  architecture in Cachix, and a local rebuild after every update.
- **A deliberate series bump makes the N17 re-checks happen.** A silent jump to a new series could break the
  out-of-tree module, the patches or the firmware between releases. Point releases carry fixes and flow freely.
- **The guards turn an unnoticed nixpkgs config change into a failed check.** Such a change could, for example,
  accept an unsigned regdb or relax the no-initiate-radiation rules.

## Rejected alternatives
- **Building our own kernel now with in-tree batman-adv disabled** (the plan so far): CI and cache cost for a config
  identical to stock.
- **Stock in S1.08, our own build from S1.09:** the same cost one task later, for module precedence that already gives
  the result.
- **Following `linuxPackages_latest` without a series pin:** a flake update could move the series unnoticed.
- **Pinning the exact version:** every point release, security fixes included, would need a manual bump.
- **Kconfig fragment files with `merge_config.sh`:** nixpkgs' structured values are checked by its own config
  generator when they are applied, and need no second format.

## Consequences
- **Nix:**
  - New: `nix/pkgs/linux-skein` (fragments, checker), `nixosModules.linux-skein`, `packages.<system>.linux-skein`,
    `checks.<system>.kernel-config`, and the VM test `vm-kernel`.
  - The `skein` module and every VM test boot `linux-skein`. `vm-smoke` ran the LTS kernel (6.18) before.
  - `nix/kernel.nix` is gone; batman-adv builds against `linux-skein`'s package set.
- **Licence:** `LICENSES/GPL-2.0-only.txt` is added with the first GPL-2.0-only files (the fragments).
- **Docs:** 07 §5.1, 08 §4, 10 N17 and the S1.09 row in 12 updated.
- **Follow-ups found by the VM test:**
  - The stock regdb stores IT's 5470–5725 MHz limit (500 mW) as 2698 mBm, and the kernel reports 26 dBm. 05 §5.1's
    "≥ 27 dBm" for A11 cannot hold (S3.05; #159, needs a decision).
  - The illustrative nftables rules of 04 §7/§11 name a chain `fwd`, which is an nft keyword (#160).
