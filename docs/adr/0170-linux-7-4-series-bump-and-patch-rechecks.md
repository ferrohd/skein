# ADR-170 Linux 7.4: the series bump, with Skein's kernel patches re-checked for it

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** ADR-082 item 2 (the pinned series is 7.4); ADR-084 item 2 (nixpkgs' patches apply as
  nixpkgs applies them); ADR-109 item 1 (*Locking*: `cfg80211_mutex` or the RTNL); ADR-139 item 1 (frames taken under
  the RCU read lock); 07 §5.1, §5.2; 10 N17. risk:high
- **Issue / PR:** #628

## Decision
Owner decisions on #628 (2026-12-30): every dependency to its latest release, the flake inputs among them. The latest
`nixos-26.11` moves `linuxPackages_latest` to Linux 7.4, so the series moves to 7.4 and Skein's kernel patches are
rebased onto it.
1. **The series is 7.4** (`nix/pkgs/linux-skein`), with nixpkgs `nixos-26.11` at `2b3e32f383b8`.
   - The stock 7.4 configuration meets all 54 requirements of the fragments, the regulatory guards among them
     (`checks.kernel-config`, x86_64; aarch64 in CI's arm job).
2. **The N17 re-checks.** Each patch is still needed. Each applies to 7.4 with `-p1 -F0`, alone or on the patches
   before it, and `checkpatch.pl --strict` reports nothing but the `Fixes:` commits a tree without history cannot find:

   | Patch | Still needed on 7.4 because | Change |
   |---|---|---|
   | cfg80211 0001 (ADR-109) | `reg_dfs_domain_same()` compares only the DFS regions, never the namespaces | wording only: its callers hold `cfg80211_mutex` (item 3) |
   | cfg80211 0002 (ADR-131) | `cfg80211_valid_key_idx()` still allows a mesh point key indexes 0–3 only, so wpa_supplicant cannot install its IGTKs (4, 5) | none |
   | cfg80211 0003 (ADR-160) | `nl80211_netlink_notify()` still matches a released socket's port ID on every wiphy of every namespace, and the indoor setting's owner by its port ID alone | context: the loop is `for_each_rdev(rdev)` (17789024e059) |
   | hwsim 0001 (ADR-088, ADR-164) | no tx status of stock hwsim sets `IEEE80211_TX_STAT_AMPDU` or `_AMPDU_NO_BACK` | context: `mac80211_hwsim_monitor_ack(freq, …)` (abc142dab56c) |
   | hwsim 0002 (ADR-139, ADR-164) | stock hwsim still drains a TXQ as it wakes, without AQL; mac80211 still charges a management TXQ frame's airtime to the TXQ's access category and refunds its queue mapping | context: the `no_monitor` and `freq` declarations (41416127e37e, abc142dab56c); frames taken under the RCU read lock (item 4) |
   | hwsim 0003 (ADR-164) | frames from userspace still need 24 bytes (`fba360a047d5`), so wmediumd's BARs are dropped | none |

   - **Upstream:** none of these fixes is in 7.4, mainline after it, wireless.git or wireless-next.git (2026-12-30),
     but 0002's. That one is in wireless.git `main` as `68b6fc8c8d31` (2026-12-28), without `Cc: stable`; it is not in
     mainline or 7.4.y yet.
   - **The rest of N17:**
     - batman-adv 2026.4 builds against 7.4; it carries no fast-repair patch yet;
     - `checks.header-numbers` holds against 7.4's uapi headers;
     - the wpa_supplicant patches do not depend on the kernel;
     - no Wave5 firmware is used before hardware.
3. **Locking of 0001:** 7.4 moved the regulatory code off the RTNL (8ccf97e5f67b). The three callers of
   `reg_dfs_domain_same()` now assert `cfg80211_mutex`: `regulatory_propagate_dfs_state()`,
   `wiphy_all_share_dfs_chan_state()` and `cfg80211_any_wiphy_oper_chan()`. A wiphy changes namespace only with
   `cfg80211_mutex` and the RTNL both held (`__cfg80211_switch_netns()`, 9a8407984ab4; `NL80211_FLAG_NEED_RTNL`,
   `cfg80211_pernet_exit()`). So the comparison holds under either lock, which the doc comment and the commit
   message now say. No lockdep assertion is added:
   - every caller already asserts `cfg80211_mutex`;
   - asserting it here would refuse a caller that holds only the RTNL, which is enough.
4. **0002 takes frames under the RCU read lock.** `ieee80211_tx_dequeue()` must run in an `rcu_read_lock()` section
   that lasts until its frame is handled (`include/net/mac80211.h`). mac80211 holds that lock only around
   `wake_tx_queue`. 0002 also takes frames from a tx status from userspace and from the work that runs after the medium
   is gone, which ran with softirqs disabled alone. That is an RCU reader in today's kernels, so nothing failed, but it
   is outside the function's contract. `hwsim_tx_pull()` now holds the lock.
5. **wpa_supplicant: nixpkgs' patches apply as nixpkgs applies them, Skein's without fuzz.**
   - **What changed:** the same nixpkgs update brings two backports of hostap fixes to wpa_supplicant 2.12.2
     (`CVE-2026-151535-1.patch` and `-2.patch`). The first carries hostap master's context
     (`wpa_mic_len(…, pasn_group)`), so it applies to 2.12.2 only with fuzz, as nixpkgs' own build applies it.
   - **The old rule:** Skein's `patchFlags = -p1 -F0` covered nixpkgs' patches too, and refused it.
   - **The new rule:** Skein's patches of `patches.nix` now apply after nixpkgs' own, in `postPatch`, still with
     `-F0`. A change of their context still fails the build, which is what ADR-084 item 2 asks for.
   - **Checked:** the fix lands in `wpa_verify_key_mic()`, as in nixpkgs; no Skein patch touches
     `src/ap/wpa_auth.c`.

## Why
- **The policy:** the latest stable kernel (ADR-062), with each new series a deliberate bump with these re-checks
  (ADR-082 item 2).
- **How the patches were checked:** five read-only reviews on 2026-12-30, one per patch, two hwsim patches together.
  - **What each compared:** the 7.3.9 and 7.4 sources of `net/wireless`, `net/mac80211` and
    `drivers/net/wireless/virtual`, and the code paths its patch relies on: locking, RCU, MLO, NAN, the new CIGTK keys.
  - **Upstream:** each looked for a fix in wireless.git, wireless-next.git and mainline after 7.4.
  - **What they found:** every rebase is a context change, and no 7.4 path needs what a patch does without it.
- **The doc comment and commit message of 0001** stated a lock its callers no longer hold.

## Rejected alternatives
- **Staying on 7.3 through `linuxPackages_7_3` (7.3.11):** it would change ADR-082 item 1 (`linux-skein` is
  `linuxPackages_latest`), and 7.3 leaves nixpkgs at its end of life.
- **Holding nixpkgs before 7.4:** not the latest release the owner asked for.
- **A lockdep assertion in `reg_dfs_domain_same()`:** see item 3.
- **Leaving 0002's new callers without the RCU read lock:** harmless today, outside `ieee80211_tx_dequeue()`'s
  contract.
- **A copy of nixpkgs' CVE patch refreshed for 2.12.2:** Skein would then carry nixpkgs' security fixes by name. Once
  nixpkgs changes or drops them, it would apply them twice or miss the new ones.

## Consequences
- **Nix:**
  - `nix/pkgs/linux-skein`: series 7.4;
  - `flake.lock`;
  - cfg80211 0001 and 0003, hwsim 0001 and 0002 regenerated against 7.4;
  - cfg80211 0002 and hwsim 0003 unchanged;
  - `nix/pkgs/wpa-supplicant`: Skein's patches in `postPatch`.
- **Next series bumps:**
  - **cfg80211 0001:** its context changes if wireless-next's "fix the DFS region used for CAC results" (patchwork
    15132691) lands. Its namespace check then goes before that function's RCU section.
  - **hwsim 0002:** it needs a full re-review against wireless-next's TXQ rework. Two upstream fixes would make it
    fail to apply, as intended, if they reach 7.4.y: 9074143fb662 and 7aeb79f16008.
  - **hwsim 0003:** when it is offered to Linux (#207), it cites `fba360a047d5`, the 24-byte minimum it relaxes.
- **Upstream:** a stable backport of `68b6fc8c8d31` is the owner's to ask for once it reaches mainline (#396).
- **Tests:** every VM test, on 7.4.
- **Docs:** 04 §3, §4.1; 07 §5.1, §5.2; 10 N17; ADR-082, ADR-084, ADR-109 and ADR-139 are marked.
