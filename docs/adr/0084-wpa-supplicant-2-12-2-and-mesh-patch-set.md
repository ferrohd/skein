# ADR-084 wpa_supplicant 2.12.2 with a pinned, verified mesh patch set **[Amended by ADR-170: item 2, nixpkgs' patches apply as nixpkgs applies them]**

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends ADR-063 (version, patch list, wpa_supplicant configuration); 04 §4, 07 §1/§3/§5.2,
  08 §4, 10 V-NET-9; task S1.10
- **Issue / PR:** #23 (S1.10)

## Decision
Owner decisions taken while planning S1.10, and what the build and the VM test showed.
1. **Version: wpa_supplicant 2.12.2, pinned by Skein.**
   - It is the signed release tarball, verified against the hostap release key `EC4AA0A991A5F2464582D52D2B6EF432EFC895FA`
     (Jouni Malinen), the same key that signed 2.12.
   - **Why not 2.12:** 2.12.1 and 2.12.2 (2026-12-02 and 12-07) fix SAE processing (process termination,
     use-after-free, double free) and "IEEE 802.11s mesh use of SAE … unexpected message sequences". nixpkgs `master`
     ships 2.12.2; `nixos-26.11` still ships 2.12.
   - **Why not OpenWrt's hostap snapshot:** `96e58ea`, 2026-12-03, lacks several of those fixes.
2. **Patch set**, applied in this order after nixpkgs' own patches, without fuzz (`patchFlags = -p1 -F0`):

   | Patch | Purpose | Status |
   |---|---|---|
   | hostap `1e07a2ade` | HE40 for a 2.4 GHz mesh at all (2.12.x limits it to 20 MHz) | backport of an upstream master commit, verbatim |
   | OpenWrt 010 | DFS channels for a mesh, when a country is set | verbatim |
   | OpenWrt 011 | deterministic channel on a DFS channel switch | verbatim |
   | OpenWrt 012 | HANDLE_DFS for a mesh channel switch | verbatim |
   | OpenWrt 013 | an error, not success, when a channel-switch request does not fit | verbatim; new (owner decision) |
   | OpenWrt 212 | `WLAN_SUPP_RATES_MAX` in `defs.h` | rebased; needed by 460 |
   | OpenWrt 300 | `noscan`/`no_ht_coex` fields of the AP code | rebased; hostapd-only hunk dropped |
   | OpenWrt 301 | `noscan=1`: HE40 on 2.4 GHz without the 20/40 coexistence fallback (V-NET-14) | verbatim |
   | OpenWrt 460 | `mcast_rate` network field | rebased; new (owner decision) |
   | OpenWrt 463 | `mcast_rate` passed at mesh join | verbatim; new (owner decision) |
   | OpenWrt 464 | no OBSS primary swap with `fixed_freq=1` | verbatim |

   - **Sources:** OpenWrt `main` at `514ed9c` (2026-12-19), and hostap's cgit for the backport.
   - **Manifest:** `nix/pkgs/wpa-supplicant/patches.nix` records each source URL, its hash, the status and what a rebase
     changed. The code of rebased patches is unchanged; only the context differs.
   - **`checks.wpa-supplicant-patches`:** fetches every source (fixed-output, so its hash is checked) and requires each
     verbatim patch to equal it. OpenWrt's files at a commit never change, so they are compared byte for byte. cgit
     generates the backport on request, with a footer naming the cgit version and index lines whose hash abbreviations
     grow with the repository, so for it only the diff is hashed and compared.
   - **Licence:** the patches modify hostap, so they are BSD-3-Clause like hostap (OpenWrt's package says the same);
     `REUSE.toml` names their authors.
3. **The configuration must set `country=<regdomain>` and `fixed_freq=1`** on both bands (04 §4).
   - Patch 010 enables DFS for a mesh only if wpa_supplicant's own configuration sets a country. Without it, `mesh5`
     never starts its CAC (shown by the VM test).
   - Patch 464 skips the 5 GHz OBSS check only with `fixed_freq=1`. That check can swap the primary and secondary
     channels: without 464, an access point whose primary is 40 moved the test mesh from primary 36 to 40. Nodes with
     different scan results could then pick different primaries.
4. **Lean build:** no D-Bus, no PC/SC (owner decision). `skein-radiod` uses the control socket and Skein uses SAE mesh
   only. wpa_cli keeps readline. The closure shrinks from 99 MiB (nixpkgs' default) to 55 MiB.
5. **nixpkgs' own patches stay.** `unprivileged-daemon.patch` moves wpa_cli's default control directory to
   `/run/wpa_supplicant/control` and its client sockets to `/run/wpa_supplicant/client`, which NixOS's wireless service
   creates. Skein does not use that service: S3.04 aligns the `ctrl_interface` it generates and creates the client
   directory, or drops the patch.

## Why
- **The plan's list could not run 04 §4's configuration on 2.12.** Stock 2.12.x has neither `noscan` nor `mcast_rate`,
  so wpa_supplicant refuses the file. It also has no 40 MHz mesh on 2.4 GHz, which upstream added on master only
  (`1e07a2ade`, 2026-10-14). OpenWrt's 301 is written on top of that commit.
- **OpenWrt's series follows hostap master.** Applied to the 2.12.2 tarball, 010 fails without the backport, and 212,
  300 and 460 need their context adjusted. With the backport, 010, 301 and the other patches apply as published.
- **Vendored patches can be audited.** Each one is compared with its source by a check, and the rebased ones are small
  and documented.

## Rejected alternatives
- **nixpkgs 2.12:** ships without the 2.12.1/2.12.2 SAE fixes.
- **OpenWrt's hostap snapshot:** its patches apply as they are, but several mesh-SAE fixes are missing.
- **`mcast_rate` set by `skein-radiod` through nl80211:** two fewer patches, but the lowest basic rate applies until it
  is set. OpenWrt mesh deployments set it at join.
- **Fetching the patches at build time:** the rebased ones must be vendored anyway, and one vendored set with a
  provenance check is simpler to review.

## Consequences
- **Package:** `packages.<system>.wpa-supplicant` and `checks.wpa-supplicant-patches`. The aarch64 CI job builds the
  package too.
- **VM test `wpa-supplicant`** (hwsim, `channels=1`, signed regdb, country IT), with two nodes in separate network
  namespaces:
  - `mesh5`: the 60-s CAC on 100+104, then SAE peers at 40 MHz and ping.
  - `mesh24`: HE40 on 1+5 with `noscan=1` next to a 2.4 GHz network on channel 3, which without `noscan` falls back to
    20 MHz. SAE peers and ping.
  - `mcast_rate=24`: passed at join, and broadcast data goes out at 24 Mb/s on the air.
  - `fixed_freq=1`: keeps primary 36 next to an access point whose primary is 40.
  - The radar move (011/012/013) is tested by the `dfs-radar` scenario (S3.06).
- **Docs:** 04 §4.1 configurations (`country`, `fixed_freq`) and §4.2 patch table; 03 diagram; 07 §1, §3, §5.2;
  08 §4; 10 V-NET-9; 11 references; 12 S1.10. ADR-063 is marked.
- **A version bump** re-checks every patch: the rebased ones by hand, then the provenance check and the VM test.
- **A known quirk of OpenWrt's 460,** kept as published: its config writer never writes a set `mcast_rate`
  (`!ssid->mcast_rate == 0`). It only matters for `update_config`, which Skein does not use.
