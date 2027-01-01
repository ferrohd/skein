# ADR-085 NixOS module and flake layout **[Amended by ADR-086: item 5; ADR-090: S2.02's node ID; ADR-099: item 7, the crates in modules; ADR-106: S1.13's aarch64 checks; ADR-122: item 4, the seal checks declarations; ADR-128: item 4, the seal covers `/etc/skein/profiles.json`; ADR-221: item 4, no key check, and item 7, one provider of the package scope and `modulePackage` options]**

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends ADR-059 (clarification "a gateway requires `bridgeEth0 = false`"), ADR-072 item 2,
  ADR-077 item 2 and ADR-079 item 1 (option names); 03 §4/§6.4/§8, 04 §7/§11, 05 §5.4, 07 §1/§3/§4/§7.1/§7.2/§7.6,
  12 §5 (S1.11–S1.13, S2.02, S6.02; new tasks S1.14–S1.21)
- **Issue / PR:** owner request, no backlog task (#168)

## Decision
Owner decisions after a review of the Nix code (flake, modules, checks). Items 1–5 change the `skein.*` options of
07 §4; items 6–8 change how the flake, the packages and the tests are wired.

1. **Node settings mirror `defaults.toml`** (the layout of NixOS RFC 42).
   - `skein.settings` has exactly the keys `/etc/skein/defaults.toml` carries, under the same names:
     `node.{id, profile, mounting}`, `radio.<band>.{enabled, antenna_gain_dbi, feed_loss_db}`, `cot.format`,
     `audio.accessory_power`, `video.high_mode`, `qos.{video_cap_mbps, bulk_cap_mbps}`,
     `gateway.{uplink_enabled, bandwidth, health_targets}`, `eud.{default_route, nmea}`. The module writes
     `defaults.toml` from it and leaves out unset (`null`) keys. The hand-written mapping and the read-only
     `skein.defaults` option go.
   - **Closed schema** (no `freeformType`): an unknown key fails the build, as `node.toml`'s strict parser fails on the
     node (ADR-076 item 5).
   - Every key under `skein.settings` can also be set in `node.toml`, except `radio.<band>.enabled`, which stays
     image-only (ADR-077 item 2).
   - **Renamed:** `node.idDefault` → `settings.node.id`; `profile.default` → `settings.node.profile`;
     `mounting.default` → `settings.node.mounting`; `radios.wifi.<band>.{enable, antennaGainDbi, feedLossDb}` →
     `settings.radio.<band>.{enabled, antenna_gain_dbi, feed_loss_db}`; the camelCase options of the service sections
     → their `node.toml` keys (e.g. `video.highMode` → `settings.video.high_mode`). No rename shims: the options have no
     users outside this repository.
   - **Unchanged:** the options that configure the image itself keep their camelCase names under `skein.*`:
     `platform`, `node.hostnamePrefix`, `profiles`, `profile.data`, `radios.wifi.card`, `batman.*`, `network.*`,
     `gateway.uplink.interface`, `gateway.health.{intervalS, failures, successes}`, `gossip.hmac`, `cot.tcpPort`,
     `services`, `ssh`.
2. **`network.bridgeEth0` is removed.** `eth0` is the development port, or the WAN when `gateway.uplink_enabled` is
   set; it is never bridged (03 §4, 04 §7). The invalid combination "gateway with a bridged `eth0`" can no longer be
   written, at build time or in `node.toml`, so the 07 §4 assertion `gateway.uplink.enable ⇒ network.bridgeEth0 ==
   false` and ADR-059's clarification have nothing left to check.
3. **Option types say what is valid.**
   - Image options get types that reject invalid values at evaluation: `gateway.uplink.interface` is a Linux interface
     name (1–15 characters, `IFNAMSIZ`), `ssh.authorizedKeys` a list of single-line strings. Shared types live in
     `nix/lib/types.nix`.
   - The service-section keys of `skein.settings` (`cot`, `audio`, `video`, `qos`, `gateway`, `eud`) get their types
     from the task that types them in `skein-common`, so a rule exists in both languages at the same time, with a
     parity test (ADR-076 item 7; e.g. `gateway.bandwidth` and `gateway.health_targets` in S6.02/S6.04).
4. **Profile data is read-only.**
   - `skein.profiles` is a read-only option. Its data is defined once, by a module with the key `skein/profiles-data`
     inside `nix/modules/skein/profiles.nix`, next to its checks (ADR-076).
   - Any other definition, `lib.mkForce` included, fails evaluation ("read-only, but it's set multiple times"), so a
     host cannot change a field of a shipped profile.
   - The regulatory eval tests replace the data with `disabledModules = [ { key = "skein/profiles-data"; } ]`. A check
     fails if that key is disabled anywhere outside `nix/tests/`.
5. **Options that do nothing yet warn.** An option implemented by a later task emits a NixOS warning, naming the task,
   when its value differs from its default. The implementing task removes its entry (`nix/lib/pending.nix`).

   | Option | Implemented by |
   |---|---|
   | `radios.wifi.card` | S3.03 |
   | `batman.origIntervalMs`, `batman.elpIntervalMs.*` | S3.07 |
   | `batman.fastRepair` | S5.03 |
   | `gossip.hmac` | S4.03 |
   | `gateway.uplink.interface` | S6.02 |
   | `gateway.health.{intervalS, failures, successes}` | S6.04 |
   | `cot.tcpPort` | A1.04 |
   | `node.hostnamePrefix` | open: no task sets the runtime hostname yet (ADR-079) |
   | `network.subnet`, `network.serviceIp` | open: `skein-common` holds them as constants (`MESH_SUBNET`, `SERVICE_IP`, ADR-079) |

   Not warned: `platform` (required; the platform modules arrive with S1.12) and `services.<name>.enable` (setting
   `false` already matches what runs; each description names the task that adds the unit).
6. **The flake uses flake-parts.** `flake.nix` keeps the inputs and imports `nix/flake/*.nix` (packages, checks, dev
   shell, apps, hosts) as flake-parts modules. `treefmt-nix` and `git-hooks.nix` are wired by their own flake modules.
   Hosts set `nixpkgs.hostPlatform` instead of passing `system` to `nixosSystem`.
7. **One package scope, modules that do nothing until enabled.**
   - `nix/pkgs/default.nix` (`lib.makeScope`) builds Skein's packages (`linux-skein`, `batman-adv`, `batctl`,
     `wpa-supplicant`, the crates). The flake outputs, the checks, the VM tests and the modules all take them from it.
   - A module takes a package through a `package` option that defaults to the scope (the nixpkgs idiom), added with
     the module's first consumer (wpa_supplicant: S2.03). This is how the fast-repair patch (S5.03) reaches the
     batman-adv module.
   - No overlay: it would replace nixpkgs' packages of the same name (e.g. `wpa_supplicant`) for every consumer,
     NixOS's own services included.
   - The kernel and batman-adv modules get enable options; `skein.enable` sets them. Importing a module changes nothing
     until it is enabled.
8. **Eval tests and fixtures use a reference node:** a configuration with the `skein` module and its defaults, kept for
   tests, instead of `nixosConfigurations.sim-node`.

## Why
- **Two names per setting.** `nix/modules/skein/default.nix` mapped about 15 camelCase options to the snake_case keys
  of `defaults.toml` by hand, and the Rust fixture test mapped them back (`crates/skein-common/src/config/tests.rs`).
  The names also mixed styles (`node.idDefault`, `profile.default`, `cot.format`). Mirroring the file gives each
  setting one name in Nix, `defaults.toml`, `node.toml`, the dashboard and the docs. RFC 42's usual freeform type
  would move typos from the build to the node.
- **`bridgeEth0` guarded a state the plan never uses.** 03 §4 and 04 §7 never bridge `eth0`. `gateway.uplink_enabled`
  is a node setting, `bridgeEth0` was image-only, so a build-time assertion could only check the defaults, never a
  gateway enabled in `node.toml`.
- **Profile data could be overridden.** A host could `mkForce` any field of a shipped profile. The assertions guard the
  regulatory fields, not the mesh link settings, batman timers or gossip interval, and all of it is `risk:high` data
  (05). Disabling the data module by its key is explicit, and the check finds it.
- **Options that silently did nothing.** About twenty options of 07 §4 are declared ahead of their implementation;
  setting one had no effect and no message.
- **Plumbing that grows with every package.** `nix/pkgs/linux-skein` was imported in five places, batctl and batman-adv
  in two each. The batman-adv package takes `patches`, but no module could pass them. `flake.nix` carried hand-written
  per-system plumbing and the treefmt/git-hooks glue while 07 §3 still adds images, `apps.sim` and more packages;
  flake-parts is the widely used framework for this (the spirit of ADR-081).
- **Importing changed the system.** `nixosModules.skein` with `skein.enable = false` still switched the kernel and
  loaded batman-adv, against the NixOS convention that a module does nothing until it is enabled.
- **Tests followed a host.** `eval-sim-node`, `eval-profiles`, `regulatory-checks` and `rust-fixtures` evaluate
  sim-node, which gets its own settings with S1.12 (platform module) and S2.02 (one node ID per container).

## Rejected alternatives
- **RFC 42 with `freeformType`:** unknown keys reach the node and fail there (ADR-076 item 5).
- **Keeping the camelCase options and the mapping:** two names per setting; drift caught only by the fixtures.
- **An `eth0` role enum (`dev | bridge | wan`) in the image:** makes "gateway" an image property and removes
  `gateway.uplink_enabled` from `node.toml`, so the dashboard could no longer make a node a gateway; `bridge` is not in
  the plan.
- **Both options plus a build assertion and a runtime check:** two checks for a state the plan never uses.
- **Typing the service-section keys in Nix now:** needs values the plan does not give (bandwidth grammar, ping target
  format) and would differ from `skein-common`, which keeps those sections raw (ADR-076 item 7).
- **Profile data overridable, guarded by the assertions only:** leaves the unchecked fields open.
- **Profile data in its own file:** rejected by ADR-076 (data away from its checks). The keyed module keeps it in
  `profiles.nix`.
- **Deleting the options until their task:** 07 §4 lists them, and hosts and docs already use the names.
- **Warning on every definition (by priority):** would also fire when a platform module sets a default value with
  `mkDefault`.
- **A plain split of `flake.nix` without flake-parts:** keeps own glue where a widely used framework exists.

## Consequences
- **Docs:** 07 §1 (layout), §3 (input `flake-parts`), §4 (options), §7.1/§7.2 (key names), §7.6 (gateway); 03 §4,
  §6.4, §8; 04 §7, §11; 05 §5.4. ADR-059, ADR-072, ADR-077 and ADR-079 are marked.
- **New tasks** in 12 §5 (M1a), in this order:
  - S1.14 Nix lint (deadnix, statix; Python of the `runCommand` checks in `.py` files with ruff);
  - S1.15 flake-parts (item 6);
  - S1.16 package scope (item 7);
  - S1.17 enable options for the kernel and batman-adv modules (item 7);
  - S1.18 reference node (item 8);
  - S1.19 read-only profile data (item 4, `risk:high`);
  - S1.20 `skein.settings`, `bridgeEth0` removed, option types (items 1–3, `risk:high`: the radio checks A6/A16);
  - S1.21 warnings (item 5).
- **Existing tasks:**
  - S1.11 follows S1.16, so wmediumd lands in the package scope.
  - S1.12 follows S1.18 and S1.20. Its platform modules are imported unconditionally and guarded by `lib.mkIf` on
    `skein.platform`, because `imports` cannot depend on `config`.
  - S1.13 closes M1a after S1.14–S1.21, and the aarch64 CI job builds the checks the flake lists for aarch64 (except
    those that need KVM) instead of a hand-written list.
  - S2.02 sets `settings.node.id`; S6.02 drops `bridgeEth0`.
  - The issues of S1.11–S1.13 (#24–#26), S2.02 (#28) and S6.02 (#77) are synced after merge.
- **Open** (`needs-decision` issues): which task sets the runtime hostname `<hostnamePrefix>-<N>` (#169); whether
  `network.subnet` and `network.serviceIp` stay options next to the `skein-common` constants (ADR-022, ADR-065,
  ADR-079; #170).
- **Until S1.19–S1.21 land,** the module keeps the option names of 07 §4 before this ADR.
