# 07 — Software

Revision 2 + Rev 2.1 addendum: one MT7916 card (`mesh24` + `mesh5`), patched batman-adv ("fast repair", Part A only),
`etsi` only with one DFS 5 GHz mesh per mesh ID (`mounting` = `ground` | `uas`), gateway in v1, reuse-first services
(ADR-037 … ADR-055). Rev 2.2: Wi-Fi card decided at WPR.1 (AW7916 = provisional reference; software driver-agnostic),
latest stable kernel, fixed video ladder with per-viewer HQ/LQ selection via node-local RTSP, EUD services on the
anycast service IP `10.73.255.254`, NATO 6-pin audio (ADR-061 … ADR-069). Network behaviour is specified in
`04-networking.md`, regulatory data in `05-regulatory-profiles.md`; this document covers how the software is built,
packaged and structured.

## 1. Repository layout (monorepo `github.com/<owner>/skein`)

```
skein/
├── flake.nix / flake.lock
├── README.md  CONTRIBUTING.md  LICENSE (AGPL-3.0)  LICENSES/ (REUSE: AGPL-3.0-or-later, GPL-2.0-only, CERN-OHL-S-2.0, CC-BY-SA-4.0)
├── docs/
│   ├── plan/                 # this document set
│   └── adr/                  # new ADRs after bootstrap (one file each)
├── nix/
│   ├── flake/                # flake-parts modules: packages, checks, dev shell, apps, hosts, experiments, reports, CI (ADR-085)
│   ├── modules/              # kernel, batman-adv, hwsim and simhost modules for systems that are no Skein node
│   ├── modules/skein/        # NixOS modules (options under `skein.*`, §4)
│   │   ├── default.nix       # platform, SSH, image options
│   │   ├── settings.nix      # `skein.settings` (= defaults.toml) and /etc/skein/defaults.toml
│   │   ├── profiles.nix      # etsi data (read-only; allowed 5 GHz pairs, mounting rules) + assertions; fcc / ham-us later (L5)
│   │   ├── network.nix       # bat0 (batman options, fast_repair), br0, nftables, tc, dnsmasq, chrony, gateway
│   │   ├── radios.nix        # mesh24 / mesh5, wpa_supplicant units, regdb, Wi-Fi card firmware (card per WPR.1)
│   │   ├── services.nix      # skein-* systemd units, sockets, users, capabilities, watchdogs
│   │   ├── media.nix         # GStreamer, libyuv, MediaMTX, umurmur, ALSA, USB gadget
│   │   ├── image.nix         # repart partitions, erofs, verity, A/B, sysupdate, factory reset
│   │   └── platform/{sim,x86-bench,evk,carrier-reva}.nix
│   ├── pkgs/
│   │   ├── default.nix                   # package scope: every Skein package, used by outputs, checks, tests, modules (ADR-085)
│   │   ├── rust/                         # the crates' crane build, the Rust checks and the crate rules (ADR-176, ADR-188, ADR-221)
│   │   ├── linux-skein/                  # latest stable kernel (ADR-062) + SoM DT/patches, config fragments (§5.1)
│   │   ├── batman-adv/                   # pinned upstream release (chosen in WP0.2), out-of-tree module
│   │   │   └── patches/fast-repair/      # local patch (ADR-038, Part A only), not upstreamed
│   │   ├── wpa-supplicant/               # 2.12.2 + mesh patches, provenance check (ADR-063, ADR-084)
│   │   ├── wireless-regdb (pinned stock, v1); regdb-skein-ham/ later (L5, custom signed)
│   │   ├── linux-firmware/               # pinned revision (Wi-Fi card firmware, Wave5 firmware)
│   │   ├── wmediumd/                     # Mininet-WiFi fork (runtime link updates, ADR-063)
│   │   ├── ti-boot/                      # tiboot3 / tispl / U-Boot (evk, carrier-reva)
│   │   ├── sdi-bridge/                   # gs2971a + CrossLink loader (Antmicro, ported)
│   │   └── umurmur/                      # only if the nixpkgs version is insufficient
│   ├── lib/                  # helpers (profile types, regulatory checks, option types, warnings for options not implemented yet) and the L5 reference data (`profiles-l5.nix`)
│   ├── checks/               # repository checks: C header numbers, regdb DFS ranges, the Rust fixtures (`rust-fixtures/`), the scenario library, the nodes' crates (ADR-221)
│   ├── reports/              # outputs that measure and never fail (`sim-node-closure`)
│   └── tests/                # reference node; eval/ and regulatory/: eval tests; vm/: NixOS VM tests (small-N, 08 §4), each a .nix + .py, helpers in vm/lib/, experiments in vm/experiments/
├── hosts/                    # nixosConfigurations: sim-node, simhost, x86-bench, evk-<vendor>, carrier-reva
├── crates/                   # Rust workspace (§6)
├── sim/
│   ├── scenarios/            # TOML scenario files (+ routes/ GeoJSON)
│   └── reports/              # generated (gitignored)
├── bench/                    # rig drivers config, WPR + conducted test scripts, recorder configs, results/
├── hardware/                 # KiCad: adapters/ (NATO 6-pin audio adapter, FFC adapters); carrier-reva/ (v2)
└── .github/workflows/        # ci.yml, image.yml, nightly-sim.yml, release.yml
```

Platform modules:

| Platform | Hardware | Notes |
|---|---|---|
| `sim` | systemd-nspawn container inside `simhost` with 2 `mac80211_hwsim` phys (08 §2) | no image/boot; shares simhost's store, no Nix daemon, dashboard off by default (`platform/sim.nix`, S1.12; closure reported by `reports.sim-node-closure`); ALSA loopback, `videotestsrc`; EUD = veth namespace instead of USB gadget |
| `x86-bench` | x86 mini PC + candidate Wi-Fi card (AW7916 and AW7990 benched in WPR.1; WPR, 06) | UEFI → systemd-boot → UKI, same A/B image design; EUD port = Ethernet NIC (phone via USB-C Ethernet adapter); node ID set at provisioning, suggested from `/etc/machine-id` (persisted in `/persist`; ADR-079); kept as a regression rig after MR |
| `evk` | AM67A evaluation kit (vendor at G1) | TI boot chain (§5); Wi-Fi card on an externally powered mini-PCIe/M.2 riser (ADR-067); 24AA02E48 EEPROM breakout on I²C (§7.4) |
| `carrier-reva` | v2 custom carrier | as `evk` + knobs/LED, PD, I2S codec |

## 2. Development environment

- `nix develop` provides: the Rust toolchain of `rust-toolchain.toml` (latest stable via `rust-overlay`, the release
  pinned by `flake.lock`, ADR-074: rustc, cargo, clippy, rustfmt, rust-analyzer, rust-src), `cargo-nextest`,
  `cargo-deny`, `cargo-insta` (reviews the tests' snapshots), `treefmt` (rustfmt + nixfmt + taplo; Nix lint
  deadnix + statix; ruff for the Python scripts of the checks, `ruff.toml`; actionlint for the GitHub workflows),
  `reuse`, `batctl`, `iw`, `gst-launch-1.0`, `nixos-rebuild`/`nix` tools. The same toolchain builds the crates, runs
  the checks and the pre-commit hooks. Unused dependencies are reported by Cargo's own lints
  (`cargo::unused_dependencies`, Rust 1.100), which the checks treat as errors.
- Rust checks (`nix flake check`) build in the dev profile, like a local `cargo nextest run` (overflow checks and
  debug assertions on), and fail on any warning of the workspace crates (`CARGO_BUILD_WARNINGS=deny`: rustc, clippy
  and Cargo lints); packages build in the release profile.
- Rust bump (manual, ADR-074): `nix flake update rust-overlay`, then `nix flake check`; a new minor release fails
  `checks.rust-version` until `rust-version` in `Cargo.toml` names it; new clippy findings are fixed in the same PR.
- Pre-commit hooks via `git-hooks.nix`: treefmt, clippy (fast), reuse lint, DCO sign-off check in CI.
- Aarch64 builds: Apple Silicon Mac as remote builder (nix-darwin `linux-builder` or a NixOS VM), registered in the
  x86 host's `nix.buildMachines`; CI uses GitHub `ubuntu-24.04-arm` runners. Binary cache: Cachix (free for OSS).

## 3. Flake

Inputs: `nixpkgs` branch `nixos-26.11` ("Zokor", supported to 2027-06-30; 26.05 ends 2026-12-31), pinned (V-PLT-2
closed); kernel from `linuxPackages_latest` (§5.1); `flake-parts` (outputs as modules in `nix/flake/`, ADR-085),
`crane` (Rust builds), `rust-overlay` (Rust toolchain, ADR-074), `treefmt-nix`, `git-hooks.nix` (both wired by their
flake-parts modules), `nix-unit` (its flake-parts module runs the eval tests' suites in `checks.nix-unit`, ADR-221). Optional `nixpkgs-unstable` overlay for individual packages only. Skein's own packages come from
one package scope (`nix/pkgs/default.nix`), not an overlay, so nixpkgs' packages of the same name stay untouched for
other consumers (ADR-085). The crates need two flake inputs (crane, rust-overlay's `mkRustBin`); the flake passes them
to its own scope and, with `lib.modules.importApply`, to `nix/modules/packages.nix`, which builds the scope once per
configuration from its own nixpkgs, crates included, as the module argument `skeinPkgs` (ADR-099, ADR-221). Every
`nixosModules.*` comes with it, and every Skein package a module uses is an option defaulting to the scope. The check
`node-rust-packages` keeps a node's binaries, and simhost's skein-sim, the very derivations of `packages.<system>`.

Outputs:
| Output | Content |
|---|---|
| `nixosModules.skein` | all modules under `nix/modules/skein` |
| `nixosModules.{linux-skein,batman-adv,mac80211-hwsim,simhost}` | for systems that are not Skein nodes: the kernel, batman-adv and the patched hwsim on their own (VM tests), and `simhost`, the machine the simulator runs on (08 §2.1, ADR-090) |
| `nixosConfigurations.{sim-node,simhost,x86-bench,evk-<vendor>,carrier-reva}` | hosts |
| `packages.<system>.*` | every crate; images and update artefacts per platform (`skein-<version>-<platform>-mt7916`, §5.4); `linux-skein`; patched `batman-adv`; `wpa-supplicant` (2.12.2 + mesh patches, ADR-084); `wmediumd` (Mininet-WiFi fork); pinned stock `wireless-regdb`; pinned firmware; release bundle (image + artefacts + `SHA256SUMS` + `BUILD_INFO.json`) |
| `checks.<system>.*` | fmt, clippy, nextest (incl. decision-vector tests), doc tests, cargo-deny, `rust-version` = toolchain (ADR-074), reuse, NixOS VM tests (08 §4), profile/mounting assertion tests (T8, T28) |
| `apps.x86_64-linux.sim` | run the simulator host VM with a scenario |
| `apps.<system>.ci` | list CI's jobs (all, or those with something to build, as on a push to `main`), or build what no binary cache holds of one job or of `plan`'s prebuild (`tools/ci.py`, ADR-106, ADR-162) |
| `legacyPackages.<system>.ci.jobs` | CI's jobs, one runner each: every package and every check, grouped (`ci.yml` runs them, ADR-106); `ci.installables` names each job's derivations by the flake attributes they come from, `ci.slowFirst` the evaluations a job starts first, `ci.kvm` the checks that need KVM (a job runs several one at a time, ADR-162), `ci.prebuild` what every sim VM job needs, which `plan` builds first, `ci.docsOnly` the jobs a pull request that changes only documentation runs (ADR-162) |
| `devShells.default` | §2 |

## 4. NixOS module options (`skein.*`)

Layout of ADR-085: node settings under `skein.settings` with the names of `defaults.toml`, everything else configures
the image. Options that do nothing yet are listed in `nix/lib/pending.nix`.

```nix
skein = {
  platform = "sim" | "x86-bench" | "evk" | "carrier-reva";

  # Node settings: exactly the keys of /etc/skein/defaults.toml (§9), closed schema (an unknown key fails the build).
  # node.toml can override each one except radio.<band>.enabled (image-only, ADR-077); null = not written.
  settings = {
    node = {
      id = null;                             # 1–254; null: set at provisioning (ADR-079); images for one node may set it
      profile = "etsi";                      # only profile in v1; fcc / ham-us later (L5)
      mounting = null;                       # "ground" | "uas"; operator sets it (node.toml/dashboard); unset → mesh5 down
    };
    radio = {
      mesh24 = { enabled = true; antenna_gain_dbi = 5.0; feed_loss_db = 0.0; };
                                             # 2.4 GHz ch 1+5, HE40 forced (patch 301), batman primary hard-if; all nodes
      mesh5 = { enabled = true; antenna_gain_dbi = 5.0; feed_loss_db = 0.0; };
                                             # 5 GHz DFS mesh, `ground` only; pair from the mesh ID hash (§7.6)
    };
    cot.format = "protobuf";                 # TAK protobuf mesh format; per-node switch to "xml"
    audio.accessory_power = false;           # 3.3 V current-limited NATO 6-pin accessory power (ADR-066); off by default (ADR-070 D4)
    video.high_mode = "1080p30";             # per source: "1080p30" | "720p60", both 3 Mb/s; LQ fixed (ADR-064, §7.2)
    qos = { video_cap_mbps = 5; bulk_cap_mbps = 2; };
    gateway = {
      uplink_enabled = false;                # Ethernet port = WAN (DHCP client, NAT), batman gw_mode server; eth0 is never bridged
      bandwidth = "10mbit/10mbit";           # advertised by gw_mode server (default 10/10 Mbit/s, configurable)
      health_targets = [ ];                  # 2 ping targets, set per deployment
    };
    eud = {
      default_route = false;                 # off: DHCP without options 3 and 6; on: option 3 only (§7.4)
      nmea = true;                           # Android only: ATAK Network GPS, UDP 4349 (iTAK has no network GPS input)
    };
  };

  # Image options. Those marked "warns" do nothing yet: a value other than the default gives a build warning naming
  # the task that implements it (ADR-085). Not options: the address plan (10.73.0.0/16, service IP 10.73.255.254)
  # and the hostname skein-<N> are constants of skein-common, applied by skein-radiod (ADR-086).
  profiles = { etsi = { ... }; };            # read-only data + assertions, see 05; profile.data = profile of settings.node.profile
                                             # L5 fcc / ham-us reference data: nix/lib/profiles-l5.nix (partial)
  radios.wifi.card = "aw7916-npd";           # provisional reference until WPR.1 (ADR-061); or "aw7916-aed"; other
                                             # candidates AW7990-NPD/AED (mt7996e), Compex WLE7002E25 (ath12k);
                                             # the card selects the driver quirk module (§7.6); warns until S3.03
  kernel.enable = true;                      # boot linux-skein (§5.1); set by skein.enable, importing alone changes nothing
  kernel.cfg80211Package = skeinPkgs.cfg80211For config.boot.kernelPackages;   # Skein's cfg80211 (§5.2)
  batman = { enable = true; origIntervalMs = 1000; elpIntervalMs = { mesh24 = 1000; mesh5 = 1000; }; fastRepair = true;
             modulePackage = skeinPkgs.batmanAdvFor config.boot.kernelPackages; batctlPackage = skeinPkgs.batctl; };
                                             # enable: the pinned module + batctl (§5.2), set by skein.enable;
                                             # modulePackage: the fast-repair patch's route (S5.03, ADR-221);
                                             # timers default to the profile's batman data (05 §2.1); ADR-038 Part A, 04;
                                             # timers warn until S3.07, fastRepair until S5.03
  hwsim = { enable = false; modulePackage = skeinPkgs.hwsimFor config.boot.kernelPackages; };
                                             # the simulator's patched mac80211_hwsim (ADR-088): simhost and VM tests
                                             # only (nixosModules.mac80211-hwsim); skein.enable never sets it
  simhost = { enable = false; radios = 0; wmediumd.package = skeinPkgs.wmediumd;
              package = skeinPkgs.rust.packages.skein-sim; nodeSystem = null; };
                                             # the machine the simulator runs on (nixosModules.simhost, ADR-090):
                                             # linux-skein, batman-adv, the patched hwsim (channels=1), country IT,
                                             # the wmediumd unit skein-sim starts, containers; radios = what hwsim
                                             # makes at load (skein-sim makes each scenario's), set by VM tests
  gateway = {
    uplink.interface = "eth0";               # WAN interface name; warns until S6.02
    health = { intervalS = 5; failures = 3; successes = 3; };   # warns until S6.04
  };
  cot.tcpPort = 8087;                        # CoT TCP streaming on the service IP: iTAK always (TAK server), ATAK optional;
                                             # warns until A1.04
  gossip.hmac = true;                        # disabled only in ham profiles (L5); warns until S4.03
  services = { radiod.enable = true; linkd.enable = true; gossipd.enable = true; pttd.enable = true;
               videod.enable = true; cotd.enable = true; eudd.enable = true; dashboard.enable = true;
               umurmur.enable = true; mediamtx.enable = true; containers.enable = true; };
                                             # each unit arrives with its daemon's first task (no warning)
  ssh = { user = "admin"; authorizedKeys = [ ... ]; };   # dedicated key-only login, wheel + passwordless sudo;
                                             # no root login over SSH (ADR-071)
};
```

The module writes `/etc/skein/defaults.toml` from `skein.settings` (read-only, from Nix; unset keys left out) and
`/etc/skein/profiles.json` (every shipped profile; the runtime trusts it — the checks ran at build — and only parses it
strictly, ADR-076). Profile data is read-only and sealed: no host can override it, `lib.mkForce` or a second
declaration of the option included (ADR-085, ADR-122), nor replace, disable, copy or shadow `profiles.json` (ADR-128).
Runtime overrides live in `/persist/skein/node.toml` (§9).
`defaults.toml` has the `node.toml` layout without `[mesh]` (no build-time mesh, ADR-076) plus the image-only key
`[radio.<band>] enabled` (from `skein.settings.radio.<band>.enabled`), which `node.toml` cannot set (ADR-077).
Effective config = defaults ⊕ overrides; `skein-config` validates the node settings at runtime with the same
rules the Nix assertions apply to the defaults (T8, T28). Profile data is checked by Nix only (ADR-076). Assertions (data in 05):

- `profile == "etsi"` (v1, regdomain `IT` only); `mounting` ∈ {`ground`, `uas`} or unset; per band
  `antenna_gain_dbi ≥ 0` (default 5 dBi, bundled antennas — verify; card antenna-gain limits per V-HW-11; AW7916 FCC
  grant: max 5 dBi) and `feed_loss_db ≥ 0` (default 0; values above 3 dB are clamped to 3 dB, ADR-060).
- `mesh24`: HE40 pair 1+5 inside the band, ≤ 20 dBm EIRP.
- `mesh5` (`ground`): 40 MHz pair from the allowed set 100+104, 108+112, 132+136 (inside 5470–5725 MHz), `dfs = true`,
  CAC 60 s, ≤ 27 dBm EIRP; weather-radar pairs 116+120 / 124+128 never (assumption A-REG-3, ADR-068); 5150–5350 MHz and
  140+144 never. `uas`: `mesh5` off.
- `video.high_mode` ∈ {`1080p30`, `720p60`}.
- No per-node channel or width override in v1.
- Runtime: `mounting` unset → `mesh24` runs, `mesh5` down, dashboard banner; a failed regulatory validation takes down
  only the affected band.

## 5. OS image, boot and updates

| Aspect | Design |
|---|---|
| Boot chain (evk, carrier) | TI ROM → `tiboot3.bin` (R5 SPL + TIFS) → `tispl.bin` (TF-A BL31, OP-TEE, DM firmware, A53 SPL) → U-Boot (EFI) → systemd-boot → UKI (kernel + initrd + cmdline with dm-verity root hash) |
| Boot chain (x86-bench) | UEFI firmware → systemd-boot → UKI (same partitions and A/B logic) |
| Partitions | `image.repart`: bootloader area (TI only), ESP (UKIs, systemd-boot), `root-a`, `root-b` (erofs + verity), `persist` (ext4), `containers` (ext4) |
| Root | read-only erofs, dm-verity; `/etc` overlay; `/var` tmpfs except bind mounts from `/persist` |
| A/B | systemd-boot automatic boot assessment (boot counting via ESP file names, `systemd-bless-boot`; fallback after 3 failed boots) |
| Updates | `systemd-sysupdate` from a local directory: dashboard upload or `skeinctl update <dir or tar>` unpacks to `/run/skein/update` and runs sysupdate (privileged unit); reboot |
| Fallback design | If U-Boot EFI / systemd-boot is impractical on the SoM (V-PLT-3): U-Boot FIT + RAUC with U-Boot boot counting (ADR-010 alternative) |
| Initrd | systemd initrd; `boot.initrd.systemd.enable = true` |
| Footprint | `profiles/minimal` + `perlless`; no Nix daemon (`nix.enable = false`), no docs, `system.switch.enable = false` |
| Logs | journald `Storage=volatile`, size-capped |
| Robustness | read-only root; `/persist` written atomically (temp file + fsync + rename); power-pull test T26; watchdog and factory reset §8 |
| Time to mesh-up | measured (HW-M4) on `mesh24`; v2 target < 20 s; `mesh5` follows after the 60 s DFS CAC |

### 5.1 Kernel `linux-skein`

Kernel policy (ADR-062, supersedes the LTS choice of ADR-011): latest stable mainline kernel, `linuxPackages_latest`
from `nixos-26.11` (7.4 since ADR-170), pinned per Skein release and bumped at each mainline release; CI builds the
next kernel early (risk N17). Reason: wave5 packed 4:2:2 input (UYVY/YUYV) and TI CSI-RX multistream from 7.2,
BeagleY-AI camera overlays from 7.3, J722S GPU node in master; LTS 6.18 lacks them (V-PLT-1 closed). Every bump
re-checks the out-of-tree batman-adv + fast-repair patch, Skein's cfg80211 patches (and whether the kernel has the fix
of the IGTK one, ADR-131, or of the released-socket one, ADR-160), the mac80211_hwsim patches, the wpa_supplicant
patches and the Wave5 firmware (7.4: ADR-170).
SoM DT/patches are minimised (prefer upstream); `x86-bench` uses the same version with a generic x86 config. J722S
camera + wave5 on the chosen kit: V-PLT-6.

`linux-skein` (ADR-082) is the stock `linuxPackages_latest`, prebuilt by Hydra, as long as its configuration meets the
table below. The table is written as config fragments in `nix/pkgs/linux-skein/fragments` (GPL-2.0-only).
- **Checks:**
  - `checks.kernel-config` verifies them per system (x86_64 in `nix flake check`, aarch64 in the arm CI job). Every
    option must be known to Kconfig.
  - It also checks the pinned series (7.4): a new series needs a deliberate bump with the N17 re-checks; point
    releases arrive with `flake.lock`.
  - The VM test `kernel` checks the running kernel and exercises each area.
- **Where it boots:** `nixosModules.linux-skein` boots it where `skein.kernel.enable` is set: on Skein nodes by
  `skein.enable`, on simhost and in the VM tests by hand. Importing the module alone changes nothing (ADR-085).
- **cfg80211:** the module adds Skein's cfg80211 (§5.2, ADR-109) beside the stock kernel; it shadows the in-tree one.
- **Own build:** Skein builds its own kernel only when a fragment must differ from the stock configuration.

| Area | Required |
|---|---|
| Wi-Fi | cfg80211 (Skein's, out of tree, §5.2) + mac80211; drivers of the candidate cards (ADR-061): `mt7915e` (AW7916/MT7916, PCI `14c3:7906`, mainline since 5.18), `mt7996e` (AW7990: MT7990 + MT7976CN), `ath12k` (WLE7002E25: QCN6224/QCN9274); signed regdb (`CFG80211_REQUIRE_SIGNED_REGDB`, `CFG80211_USE_KERNEL_REGDB_KEYS` for the stock regdb; Skein key in `CFG80211_EXTRA_REGDB_KEYDIR` with the L5 regdb) and no relaxed rules (`CFG80211_REG_RELAX_NO_IR`, `CFG80211_REG_CELLULAR_HINTS` off; ADR-082); `mac80211_hwsim` (sim, VM tests); debugfs (radar injection on benches) |
| Mesh | batman-adv as out-of-tree module (pinned release + fast-repair patch, §5.2); the stock in-tree `BATMAN_ADV` module is shadowed: depmod prefers `updates/`, where the pinned module installs (ADR-082) |
| Network | bridge with IGMP/MLD snooping; nftables incl. bridge family and NAT/masquerade (gateway); `sch_fq_codel`, `act_police` |
| Video | V4L2 Wave5 (`wave5`, firmware `cnm/wave521c_k3_codec_fw.bin`; UYVY input from 7.2), TI CSI-RX (`j721e-csi2rx`, `cdns-csi2rx`; multistream from 7.2), SDI bridge driver (out-of-tree, §5.2) |
| EUD | USB gadget configfs (NCM, ECM); I²C (24AA02E48 EUI-48 EEPROM, §7.4) |
| Audio / PTT | USB audio, hidraw, evdev (CM108; NATO 6-pin PTT on a CM108 GPIO) |
| Storage | erofs, dm-verity, overlayfs, cgroup v2 (podman) |
| Time | PPS (`pps-gpio`, 3.3 V PPS) |
| Reliability | hardware watchdog driver per platform (AM67A: K3 RTI watchdog `rti_wdt`, mainline; verify on the chosen kit) |
| Cmdline | `pcie_aspm=off` (mt76 ASPM panics, N1), dm-verity root hash |

### 5.2 Out-of-tree and patched packages

| Package | Source | Notes |
|---|---|---|
| `batman-adv` | pinned upstream release (latest release at bootstrap, chosen in WP0.2; nixpkgs `batman_adv` module) + `patches/fast-repair` | Part A only (Rev 2.1); module parameter `fast_repair`, default 1 in Skein (ADR-038, 04); the same module in sim and on hardware; every batman upgrade re-validates the patch (N5, R22); must build against each new kernel (N17). `nixosModules.batman-adv` builds it for the booted kernel (`skein.batman.modulePackage`, which the fast-repair patch overrides, ADR-221) and loads it at boot where `skein.batman.enable` is set (nodes by `skein.enable`, simhost) and the system boots a kernel; it installs to `updates/` and shadows the stock in-tree module (ADR-082); the pinned `batctl` is on every node, sim containers included |
| `cfg80211` | the `cfg80211` of the booted kernel, from its own source, with Skein's patches: 0001 shares DFS state only among the wiphys of one network namespace (ADR-109); 0002 accepts a mesh point's IGTKs, which Linux refuses since 7.3, so PMF protects group-addressed management frames (ADR-131); 0003 acts on a released netlink socket only in its own network namespace (ADR-160); installed to `updates/`, shadowing the in-tree module; added by `nixosModules.linux-skein`, so nodes, simhost and the VM tests run the same one | 0001: in the simulator one node's radar or CAC no longer reaches the others (08 §2.2); a node's own radios share one namespace, so nothing changes for them; not offered to Linux for now (#277). 0002: fixes a Linux 7.3 regression, still in 7.4; accepted into wireless.git as `68b6fc8c8d31` (2026-12-28, without `Cc: stable`) and dropped once the booted kernel has it (#396). 0003: in the simulator a supplicant that exits on one node no longer takes another node's mesh down when their sockets have the same port ID (08 §2.2); sent upstream by the owner and dropped once the booted kernel has the fix. All three apply without fuzz and are re-checked with each kernel series (N17; 7.4: ADR-170) |
| `wpa-supplicant` | release 2.12.2, pinned by Skein (signed tarball; nixpkgs' package and patches, the latter applied as nixpkgs applies them, without D-Bus and PC/SC) + hostap backport `1e07a2ade` (HE40 mesh on 2.4 GHz) + OpenWrt hostapd patches: 010 (mesh: allow DFS channels), 011 (mesh: deterministic channel on channel switch), 012 (nl80211: set HANDLE_DFS for mesh channel switch), 013 (nl80211: fail a channel switch that does not fit), 212 (needed by 460), 300 + 301 (mesh noscan), 460 + 463 (`mcast_rate` at mesh join), 464 (fix mesh OBSS check); `checks.wpa-supplicant-patches` compares them with their sources (ADR-084); they apply after nixpkgs' patches without fuzz (ADR-170) | without 010/011/012 a radar hit can split the mesh (verify on WPR, V-NET-9); 301 forces HE40 on 2.4 GHz, no 20/40 coexistence fallback (V-NET-14); 010 needs `country=` and 464 needs `fixed_freq=1` in the config (04 §4.1); mesh does a normal CAC (no background/zero-wait DFS); `mesh_nolearn` is not set by wpa_supplicant → radiod sets it over nl80211 (§7.6, ADR-210) |
| `wireless-regdb` (stock, pinned) | upstream; its IT entry covers v1 (ADR-060) | no custom regdb in v1; `regdb-skein-ham` (custom signed) later (L5); runtime regdb switching (V-REG-4) only matters then |
| `linux-firmware` | pinned revision | AW7916: `mediatek/mt7916_wm.bin`, `mt7916_wa.bin`, `mt7916_rom_patch.bin` (+ `mt7916_eeprom.bin`); AW7990 (MT7990 firmware in linux-firmware checked at WPR.1); WLE7002E25: ath12k firmware + Compex-only `board.bin`/`regdb.bin`; Wave5 `cnm/wave521c_k3_codec_fw.bin`; bump only after a soak run (N1) and with each kernel bump (N17) |
| `wmediumd` | Mininet-WiFi fork (`ramonfontes/wmediumd`, branch `mininet-wifi`), pinned to a commit (no releases), with Skein's patches (`nix/pkgs/wmediumd/patches.nix`, ADR-087, ADR-089: one-way SNR update; HT/VHT rates; unicast management frames that follow the link; zeroed stations; a gray link's unicast data lost, ADR-204); `wmediumd -V` reports the pin | upstream wmediumd has no runtime link updates; the fork's wserver socket (`SNR_UPDATE`, `ERRPROB_UPDATE`, `POSITION_UPDATE` …) is driven by `skein-sim`, with `ONE_WAY_SNR_UPDATE` in SNR mode (V-SIM-2 closed, 08 §2.3, ADR-105); the VM test `wmediumd` checks the messages and replies skein-sim relies on, and the rates rate control settles at; the package's check phase tests the rate model against `tools/wifi-rates-reference` and the frame records' lost counts, and loads each mode's configuration under valgrind |
| `mac80211-hwsim` (simulator only) | the `mac80211_hwsim` of the booted kernel, from its own source, with Skein's patches: it reports A-MPDU tx status, a failed frame's without a Block Ack so mac80211 sends a BAR (ADR-088, ADR-164), takes frames through mac80211's TXQ scheduler, with AQL and airtime fairness (ADR-139, ADR-164), and takes short control frames such as BARs from wmediumd (ADR-164); installed to `updates/`, shadowing the in-tree module; loaded where `skein.hwsim.enable` is set (simhost, VM tests), never on nodes | without it, rate control stops learning once a Block Ack session starts (08 §2.2); not offered to Linux for now (#207); the patches apply without fuzz and are re-checked with each kernel series (N17; 7.4: ADR-170) |
| `mediamtx` | nixpkgs | node-local RTSP server on the service IP (§7.2) |
| `libyuv` | nixpkgs | NEON UYVY→I420 + downscale for the LQ rendition (§7.2) |
| SDI bridge driver | `gs2971a` (Antmicro, out-of-tree) + CrossLink loader, ported to TI CSI-RX and to `UYVY8_1X16` media-bus codes (check chroma byte order) | prebuilt bitstreams for 1080p60/1080p30/720p60; rebuild needs Lattice Diamond 3.12; R4, R5 |
| `ti-boot` | tiboot3 / tispl / U-Boot | evk, carrier-reva |
| `umurmur` | nixpkgs | own package only if needed |

No Morse/HaLow packages (ADR-037). No HE ER-SU support (dropped from v1, later research; ADR-063). Later task: port
TI's out-of-tree wave5 patches (OPT_CHANGE_PARAM runtime bitrate + force key frame) so the adaptive encoder loop can
return (ADR-064, N16).

### 5.3 x86-bench and sim specifics
- `x86-bench` builds the same modules and services; only the platform module differs (REQ-PLT-02).
- `sim` nodes share the `simhost` kernel: the patched batman module and its `fast_repair` parameter are global to all
  simulated nodes (08 §2.1).

### 5.4 Release hygiene (adopted from OpenMANET)
- Image name: `skein-<version>-<platform>-mt7916` (`<platform>` = host name: `x86-bench`, `evk-<vendor>`, `carrier-reva`)
  (chip suffix follows the card chosen at WPR.1).
- Each release publishes: full disk image, sysupdate artefacts (root erofs + verity, UKI), `SHA256SUMS`,
  `BUILD_INFO.json`, bench results.
- `BUILD_INFO.json` records the source pins: git commit and version, `flake.lock` input revisions (nixpkgs …), kernel
  version, batman-adv release + fast-repair patch hash, wpa_supplicant version + patch set, linux-firmware revision
  (Wi-Fi and Wave5 firmware), MediaMTX version, regdb version + signing-key fingerprint, crate versions.
- Bench results per release (conducted rig and/or WPR, 08 §5–6) are archived in `bench/results/` and linked from the
  release notes; decision-vector tests (videod HQ/LQ selection, linkd) run in CI for every release.

## 6. Software reuse map and Rust workspace

### 6.1 Reuse map (ADR-048: custom code only as thin glue; crates before own code, ADR-081)

| Function | Reuse | Custom |
|---|---|---|
| Link/mesh | wpa_supplicant (mesh + SAE; 2.12.2 plus the mesh patches of §5.2), iw/nl80211 via rust-netlink (`wl-nl80211`, `genetlink`, `rtnetlink`; ADR-093, ADR-168) in `skein-netlink` (ADR-178), batctl JSON / batman genl | `skein-radiod` reconciler (profile/mounting → configs; gateway routes; driver-agnostic nl80211/cfg80211 + per-driver quirk modules) |
| Network | systemd-networkd (netdevs, bridge), nftables (JSON API / generated files), tc, dnsmasq | generated config |
| Telemetry | nl80211, batman netlink, prometheus-node-exporter (wifi collector), `prometheus-client` crate | `skein-linkd` decisions (gray zone, peer removal, per-band health) |
| Gossip | prost, tokio, hmac/hkdf crates | `skein-gossipd` (own protocol, §7.5) |
| Voice | GStreamer (gstreamer-rs), umurmur, Rust Mumble protocol crate, evdev/hidraw crates | `skein-pttd` control |
| Video | GStreamer (v4l2src, v4l2h264enc, tee, mpegtsmux, udpsink), libyuv (LQ scaling), MediaMTX (node-local RTSP) | `skein-videod` control + per-viewer HQ/LQ selection |
| SA | TAK protobuf definitions (takproto) + prost, quick-xml, gpsd, chrony | `skein-cotd` (incl. CoT TCP endpoint) |
| EUD | `usb-gadget` crate (configfs) | `skein-eudd` (thin; host MAC from the 24AA02E48) |
| Dashboard | axum + askama + htmx | pages |
| Updates | systemd-sysupdate + systemd-boot boot counting | upload page |
| Sim | mac80211_hwsim, wmediumd (Mininet-WiFi fork), Mininet-WiFi mobility/propagation models (ported) | `skein-sim` runner |
| Routing | batman-adv (pinned release) | fast-repair patch |

### 6.2 Common stack
tokio, tracing (+ journald through tracing-journald, ADR-206; INFO unless `RUST_LOG` says otherwise, ADR-218),
serde/toml, prost, axum + askama + htmx, hyper (the daemons' clients, ADR-184), headers (under skein-http's entity tags,
ADR-214, ADR-222), prometheus-client, clap, thiserror/anyhow, netlink crates (rust-netlink: `wl-nl80211`,
`netlink-packet-*`, `genetlink`, `rtnetlink`; ADR-093, ADR-168; Skein's requests, the batman-adv generic-netlink module
among them, in `skein-netlink`, ADR-178), `zbus` (`skein-systemd`, ADR-097, ADR-186), nftables JSON, wpa_supplicant
control-socket client, gstreamer-rs, libyuv bindings, usb-gadget, evdev/hidraw, hmac/hkdf, zeroize (secrets wiped on
drop, ADR-115), zerocopy (skein-sim's Ethernet, IPv4 and UDP headers, ADR-138, and in the same way wmediumd's frame
records, wserver's messages, the flows' datagram header and RTP's), tokio-util (cancellation tokens, tasks aborted on
drop and the supervisor's `JoinMap`, ADR-157, ADR-219), quick-xml, sd-notify (readiness and watchdog, ADR-206). This is
the starting point, not a closed list: further crates are added once they pass the ADR-081 vetting (fit, guarantees,
boundary, health, cost). Every dependency is declared once in the root `[workspace.dependencies]`; crates inherit it
(`name.workspace = true`; cargo-deny's `[bans.workspace-dependencies]`). Lints: the `[workspace.lints]` table (incl.
`clippy::pedantic`), every warning an error in the checks; `unsafe` only in FFI wrappers.

### 6.3 Crates

| Crate | Kind | Responsibility |
|---|---|---|
| `skein-common` | lib | the shared types, pure and synchronous (ADR-075, ADR-190): units, node IDs, addresses (`10.73.N.x`) and deterministic MACs, mesh names and IDs, callsigns, the MTUs (04 §4.3); the `radio` module, the vocabulary that cores, adapter crates and the simulator share (bands, mounting, frequencies and channels, link telemetry: channel width, signal, peer link state, throughput, bitrate, from S3.02b; TX levels, regulatory domains, profile names, from S3.16a; the 04 §9 groups and ports in `radio::groups`; ADR-178 item 4); no file I/O, hashing, file format or secret; no async runtime, HTTP, protobuf, netlink, GStreamer or systemd dependencies (`checks.crate-deps`) |
| `skein-settings` | lib | the node settings (ADR-190, from S3.16g): `defaults.toml` and `node.toml`, their schema, merge and typed values, the service sections each service types (ADR-076 item 7), their load, which never reads the passphrase; every daemon reads them |
| `skein-profiles` | lib | the profile data (ADR-190, from S3.16h): `profiles.json`'s types and loader, no re-check (profile data is checked by Nix only, ADR-076), the band limits and the power limits only they make; radiod, gossipd and the dashboard read it |
| `skein-passphrase` | lib | the mesh passphrase (ADR-190, from S3.16e; ADR-076 item 3, ADR-115): the type, its errors and its file read; only the binaries `checks.passphrase-binaries` lists link it: radiod, gossipd, the simulator and its static mesh, the dashboard, and each skein-api client, which joins the list in its PR (ADR-198 item 5) |
| `skein-config` | lib | the validator (ADR-190, from S3.16f): the validated node configuration (`assess`, `preview`, `load`, which reads `node.toml` once and gives its revision, the SHA-256 of its bytes, with the assessment), the checks of 05 §4 with the same rules as the Nix assertions on the defaults, the verdicts and plans with their proofs, the TX power formula (05 §2.3), the hashed DFS pair sequence from the mesh ID (`chan-seq-v1`), node-id-v1; radiod and the dashboard use it |
| `skein-runtime` | lib | shared daemon code (ADR-075, created with S3.01; ADR-206): one `current_thread` runtime per daemon; task supervision and shutdown (tokio-util, ADR-157): one supervised `Task` type and a daemon's supervisor, a task's end exits the daemon with a failure, the drain bounded by the unit's `TimeoutStopSec`; the watchdog pinged only while every task runs (§8.1), sd_notify through `sd-notify`; journald logging through `tracing-journald`; Unix-socket HTTP server (`/status`, `/metrics`, `/events`, every SSE stream ended at the stop) and client with retry/backoff (§7, ADR-207), behind the Cargo features `server` and `client`, so a client-only binary compiles no axum; Prometheus registry helpers, each daemon's metrics prefixed `skein_<service>_`, errors labelled `kind`; release builds unwind, and a panic in one HTTP connection ends that connection only |
| `skein-netlink` | lib | Skein's netlink requests and their parsing on rust-netlink (ADR-178, from S3.02c), concrete clients that convert into skein-common's `radio` vocabulary, used by the simulator now, radiod and linkd later; port traits stay with their consumers (ADR-175). Its modules: `genl`, the generic netlink codec (a family's `Message`, `dump` with its sealed `Dump` and `Replies`, `acknowledged`, the attribute builders) and nl80211's wiphy (`wiphy_dump` with `card_max`, `move_wiphy`); `batman`, batman-adv's originators, neighbours and local translations; `nl80211`, the mesh interfaces and their stations; at its root, one `Connection` per socket (`Opened`, the sealed `Protocol`), `NetlinkError` with `GONE` and `refused`, and `IfIndex`; `testing` (feature `test-util`), the recorded replies, byte mutations, logs and constructors other crates' tests use |
| `skein-systemd` | lib | systemd over D-Bus (ADR-186, from S3.04b): a client of systemd1's manager that starts, stops and resets units and reads their states, the job wait and the job results, with a validated unit name (systemd.unit(5)); each command within its connection's bound, `Within` for radiod, `AsSystemctl` for the simulator alone (ADR-192, ADR-199); no ports, which stay with its consumers (ADR-175); radiod starts its `wpa_supplicant@` units with it, the simulator its wmediumd and the nodes' containers (ADR-097), whose machined calls stay in skein-sim |
| `skein-proto` | lib | protobuf definitions: gossip envelope and messages (§7.5), TAK protobuf (takproto) for cotd |
| `skein-api` | lib | the daemons' Unix-socket HTTP and SSE bodies (ADR-177, from S3.01h), pure: requests, responses and event payloads, one module per daemon, golden JSON shared by servers and clients (skeinctl, the dashboard, other daemons, the simulator); wire types parsed into domain types where they enter; the closed sets they carry are the domain's own enums, and the conversions from the validator's and the cores' types are its `From` impls (ADR-198) |
| `skein-http` | lib | the daemons' conditional request types, pure (ADR-222): `StrongETag`, a strong entity tag with a strict opaque-tag check, converted to and from `headers::ETag`, which also reads and writes the `ETag` response field, and `Precondition`, exactly one `If-Match` tag or `If-None-Match: *`, read from and written to a header map and compared strongly; its dependency list in `nix/pkgs/rust/allowed-deps.nix`; skein-api and skein-runtime use it |
| `skein-radio-core` | lib | radiod's decisions, pure and synchronous (ADR-175; `checks.crate-deps`): the desired and observed state and the plan of actions with their reasons (a level-triggered reconciler), the DFS state machine (`mesh5` transmits only after CAC, typestate), the renderers of the wpa_supplicant, nftables, tc and dnsmasq configurations |
| `skein-gossip-core` | lib | gossipd's protocol, pure and synchronous (ADR-175): the wire module (prost stays in it; only the HMAC and replay check builds the verified packet), the node table, announce and sync timing, rate limits |
| `skein-link-core` | lib | linkd's decisions, pure and synchronous (ADR-175): the gray-zone state machine, dead and stale peers, per-band health, from the samples its shell reads |
| `skein-radiod` | bin | the shell of `skein-radio-core` (ADR-175), a reconciler: profile + mounting → regdb/country, phys, TX power, coverage class, `mesh5` DFS pair (CAC, radar moves), wpa_supplicant configs (`mesh24`, `mesh5`), `mesh_nolearn` over nl80211 (with IPv6 off and the coverage class, actions of skein-radio-core's plan, ADR-210), MACs, MTU, batman options, bridge (incl. `usb0` mdb entries), anycast service IP, nftables (filters incl. service-IP isolation, DSCP rewrite, container CS1, gateway NAT), tc caps, dnsmasq; gateway uplink health; gateway selection → default route (§7.6); nl80211/cfg80211 only, driver specifics in quirk modules `mt7915e`, `mt7996e`, `ath12k` and `hwsim`, a closed enum of descriptors chosen by its `--card` argument (ADR-185, ADR-211; driver reload §8.1) |
| `skein-linkd` | bin | the shell of `skein-link-core` (ADR-175): link telemetry, gray-zone control, peer removal (seen by fast repair), per-band health incl. firmware-hang detection (patterns from the quirk module), path API, congestion hints (§7.7, 04) |
| `skein-gossipd` | bin | the shell of `skein-gossip-core` (ADR-175): own multicast protobuf gossip with HMAC; node table; conflict/mismatch detection (§7.5) |
| `skein-pttd` | bin | control of GStreamer voice pipelines: talkgroups, dual-watch, TX gate, floor control, FEC adaptation, RTCP talker ID, tones, NATO 6-pin PTT (CM108 GPIO), accessory power switch, Mumble bridge (§7.1) |
| `skein-videod` | bin | control of GStreamer video pipelines (capture → Wave5 H.264 HQ + libyuv-scaled LQ at a fixed ladder → MPEG-TS → multicast); on viewer nodes: per-viewer HQ/LQ selection feeding the node-local MediaMTX RTSP relay (§7.2) |
| `skein-cotd` | bin | radio PLI (with suppression), camera markers (one "auto" entry per source), CoT TCP endpoint :8087 bridging SA/GeoChat, position sharing radio ↔ EUD, NMEA to Android EUDs (§7.3) |
| `skein-eudd` | bin | USB gadget (NCM + ECM fallback, self-powered), host MAC from the 24AA02E48 EEPROM, EUD attached state; v2: PD policy via `tipd`/typec sysfs (§7.4) |
| `skein-dashboard` | bin | web UI pages: status, node table, map, topology, links, talkgroups, video sources, warnings (mounting unset, DFS/radar state, no 5 GHz pair available); config editing incl. mounting (with confirmation), antenna gain/feed loss, EUD default-route toggle, HQ mode per source, accessory power switch; aggregated `/metrics`; update upload; factory reset |
| `skeinctl` | bin | CLI: status, links, paths, talkgroups, profile/mounting, update, factory reset, debug dumps |
| `skein-sim-model` | lib | the simulator's model, pure and synchronous (ADR-114; `checks.crate-deps`): scenario files (08 §2.4, ADR-091, ADR-092) and the runs they expand into; mobility + propagation (ported from Mininet-WiFi; tracks and GeoJSON routes, ADR-103; random waypoint and random placement, ADR-104; the link budget and `sim-rng-v1`, ADR-101); each link's SNR at a time of the run, with the events' impairments (ADR-105, ADR-107); the scenario's asserts, what a run measured, the asserts' verdicts (ADR-127, ADR-133, ADR-134) and their plots (ADR-135); what `skein-sim check` prints of a run (ADR-114 item 6) |
| `skein-sim-testbed` | lib | the testbed on simhost, on `skein-sim-model` (ADR-179; ADR-093, ADR-096, ADR-098): radios, namespaces, containers; SNR → wmediumd (Mininet-WiFi fork, wserver socket; every link before the boot, then at 10 Hz, ADR-105); events on the testbed (ADR-107, ADR-108); traffic generated in the testbed, measured into the run's directory (ADR-110), whose files it writes and reads; what the run ran on (ADR-135) |
| `skein-sim` | bin | the simulator's command line on `skein-sim-testbed` (ADR-179): `skein-sim check` (the model's printout), `skein-sim run` and `skein-sim clean`, the asserts judged by the run's files when it ends and again with `skein-sim assess` (ADR-127), comparisons across runs (`skein-sim compare`, ADR-173), and the reports with plots (plotters, SVG; ADR-135) |
| `skein-static-mesh` | bin | **temporary** (S2.03 → S3.04/S3.07/S3.08, ADR-100): a sim node's static mesh from its own configuration: each running band's wpa_supplicant configuration and the setup values (radios, MACs, `10.73.N.1/16`); removed once radiod configures the node |
| `skein-bench` | bin | conducted-rig driver (programmable attenuators) reusing the simulator's scenarios (`skein-sim-model`, ADR-114); bench recorders (08 §5–6) |

v2 adds `skein-uid` (knobs + status LED, WP10.5).

The pure crates and the daemon cores have dependency lists (`checks.crate-deps`, ADR-188), a core's production code
names none of std's `fs`, `net`, `thread`, `process`, `env` and `os`, and each binary is built from its own crates
without their test code, which no production file holds (ADR-176; both rules kept by review, ADR-221). A daemon with decision logic is a pure core and a thin shell (ADR-175): the core takes inputs
and the time and returns an outcome with its reason and the commands its shell runs; the shell owns the sockets, the
clock and the ports.

## 7. Service specifications

All daemons: systemd `Type=notify` with `WatchdogSec=` (§8.1), `Restart=always`, own user, minimal capabilities, socket
`/run/skein/<svc>.sock` with `GET /status` (JSON), `GET /metrics` (Prometheus), `GET /events` (SSE) where useful.
Their request, response and event bodies are `skein-api`'s (ADR-177).
Every service tolerates the others being down (retry with backoff: from 1 s, each delay 1.6 times the last, capped at
15 s; a request times out after 10 s; ADR-184). A timed-out request is retried as one closed before its reply: GET,
PUT and radiod's `/apply` with its precondition (`If-Match` or `If-None-Match: *`, ADR-222), never a plain POST
(ADR-207). Request and reply bodies are capped at 2 MiB, skein-runtime's `BODY_LIMIT`, on both ends (ADR-215). DSCP
is set per socket with `IP_TOS`
(batman derives the 802.1d priority from it at every hop, 04 QoS), so no daemon needs `CAP_NET_ADMIN` for priority.

| Service | Runs as / caps | Inputs | Outputs | Key API |
|---|---|---|---|---|
| radiod | root (network config) | effective config (profile, mounting, mesh ID, antenna data, gateway, EUD toggle, talkgroups), hardware presence (card → quirk module), regdb/DFS events (CAC, radar), linkd per-band health, batman gateway list, gossip node table | wpa_supplicant configs/units, regdb/country, `mesh5` pair, TX power, coverage class, `mesh_nolearn`, MACs/MTU, batman/bridge/mdb/nft/tc/dnsmasq state, service IP on `br0`, transient hostname `skein-<N>` (ADR-086), gateway withdraw/restore, default route, chrony sources, driver reloads, persisted `node.toml` and passphrase file (ADR-182) | `POST /apply`, `PUT /passphrase`, `GET /state` |
| linkd | `CAP_NET_ADMIN` | nl80211 station/survey, batman genl, wpa_supplicant ctrl (MESH-PEER events), kernel log (driver patterns from the quirk module, e.g. mt76's `Message %08x (seq %d) timeout`, ADR-211) | peer removal (→ fast repair sees the neighbour dead at the next ELP run), gray-zone blocks, per-band health incl. firmware hang, congestion hints, link summaries | `GET /path/{N}`, `GET /links`, `GET /events` |
| gossipd | unprivileged | local status from radiod, linkd, eudd, cotd (merged position), videod, pttd; mesh passphrase + mesh ID (HMAC key) | multicast gossip (AF41), node table, conflict/mismatch flags | `GET /nodes`, `GET /events` |
| pttd | `audio` + `input` groups | ALSA, hidraw/evdev (CM108 GPIO: NATO 6-pin PTT), multicast RTP/RTCP, umurmur | RTP/RTCP (CS6), audio out, tones, talker events, accessory power on/off | `GET/PUT /talkgroups`, `POST /ptt` (test hook) |
| videod | `video` group | V4L2 capture + Wave5 M2M, linkd (batman path throughput to each source), gossip (sources), MediaMTX (RTSP session open/close per path) | MPEG-TS multicast HQ/LQ (CS3) at the fixed ladder; on viewer nodes: HQ or LQ group join + stream for MediaMTX path `skein-<S>`; status JSON with reason strings | `GET /sources`, `GET /status`, `PUT /renditions` |
| cotd | unprivileged | gpsd, EUD CoT (from the EUD's IP: multicast or CoT TCP), CoT TCP clients on the service IP :8087, eudd (attached), gossip (video sources), linkd (congestion hint), power monitor (v2) | radio PLI + camera markers on 239.2.3.1:6969 (AF41, br0), CoT TCP stream to clients, merged position → gossipd, NMEA to the Android EUD UDP 4349 | `GET /cot` (last sent) |
| eudd | root (configfs) | UDC/USB state, dnsmasq leases, ARP, 24AA02E48 EUI-48 (I²C) | gadget functions, `usb0`, EUD attached state | `GET /eud` |
| dashboard | unprivileged; reads others' sockets | all sockets, node exporter | HTML, aggregated `/metrics`, config changes via radiod, update upload → sysupdate unit, factory-reset request | HTTP :80 (`10.73.N.1` and the service IP) |

### 7.1 Voice details (`skein-pttd`, GStreamer media path, ADR-044)
- 16 talkgroups; dual-watch (primary + secondary); TX on primary. TG n → RTP `239.73.16.n : 40000+2n`, RTCP +1.
- Opus 48 kHz mono, 20 ms frames, PT 111, 24 kb/s default; in-band FEC on with the packet-loss hint adapted 10–30 %
  from jitter-buffer gap statistics (EWMA); FEC is **decoded** (`opusdec use-inband-fec`) + PLC up to 200 ms; DTX off.
- RTP correctness: marker bit only on the first packet of a talkspurt; continuous timestamps; per-node SSRC.
  RTCP SR + SDES (CNAME, NAME = callsign) every 5 s and once at talkspurt start (immediate talker ID).
- Jitter buffer adaptive 40–120 ms; starts on any packet (late join); resets on SSRC change.
- Floor control per TG: busy if a non-local SSRC was heard within 300 ms → local PTT refused with busy tone.
  Collision handling: lock to the first talker for the talkspurt; ignore other SSRCs until 300 ms silence.
- Dual-watch mix: primary 0 dB, secondary −6 dB; secondary ducked a further −12 dB while primary is active.
- Capture stays open; PTT only flips a TX gate; encoding off the audio thread; local tones (PTT start/stop, busy).
- Latency budget: ~150–200 ms mouth-to-ear over 3 hops (capture 20, encode 5, network 30, jitter 60, playback 40 ms);
  PTT key-up to TX ≤ 100 ms. Requirement stays ≤ 300 ms unloaded / ≤ 400 ms under video load (REQ-PTT-08).
- Headset v1 (ADR-066): Nexus TP-120 (U-174/U plug, no PTT) through an in-line PTT (U-94/A passive, or powered
  Constant Able NATO) into the NATO 6-pin adapter: CM108-class USB audio + 40–60 dB low-noise mic preamp (dynamic
  5–150 Ω, no DC bias) + earphone amp (10 Ω–1 kΩ); PTT on pin C (to ground) → CM108 GPIO (or SoC GPIO), debounced;
  U-174 wiring variants jumper-selectable. 3.3 V current-limited accessory power (pin E or F, V-HW-10) switched by
  pttd from the dashboard (`audio.accessory_power`) (v1: CM108 GPIO2 drives a current-limited load switch on the adapter; v2: SoC GPIO; ADR-070 D4). v2: same front
  end with the I2S codec.
- Talker ID: RTCP SDES NAME + gossip TalkerEvent → dashboard.
- Mumble: `umurmur` per node on :64738, reachable at the service IP (`10.73.255.254`); pttd runs a bridge client (Rust
  Mumble protocol crate) mapping channels `TG01…TG16` ↔ TGs for channels with local users (transcode only if frame
  sizes differ).
- iPhone voice in v1 (ADR-065): App Store app "Mumble (new)" (iOS 18+; single developer, N15; backup "Wumble – Mumble",
  iOS 26.5+) → iPhone minimum iOS 18. Android: ATAK Vx (RTP multicast); Mumla best-effort (needs mobile data off,
  §7.4). Vx interop (V-PTT-1): receiver tolerant — ignore PT; the Opus decoder reads the TOC at 48 kHz.
- Declined: browser PTT, link-gated PTT cues, spoken TG announcements.

Pipeline sketch (element choice final in WP2.5):

```
TX (primary TG):
alsasrc (CM108, always open) ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=1
  ! valve (TX gate, flipped by PTT) ! queue (encoder thread)
  ! opusenc bitrate=24000 frame-size=20 inband-fec=true packet-loss-percentage=<10–30> dtx=false
  ! rtpopuspay pt=111 ssrc=<node>        (marker on first packet of a talkspurt via pad probe)
  ! udpsink host=239.73.16.<tg> port=<40000+2tg> qos-dscp=48 (CS6), multicast iface br0
  (+ RTCP SR/SDES to port +1)

RX (primary and secondary TG, each):
udpsrc 239.73.16.<tg>:<40000+2tg> ! rtpjitterbuffer (adaptive 40–120 ms) ! rtpopusdepay
  ! opusdec use-inband-fec=true plc=true ! volume (0 dB / −6 dB, ducking −12 dB) ! audiomixer
audiomixer (+ tones, Mumble bridge) ! alsasink (CM108)
```

### 7.2 Video details (`skein-videod`, ADR-045, ADR-064)
- 3G-SDI → Antmicro SDI→CSI-2 bridge (gateware output 8-bit 4:2:2 UYVY) → V4L2 → GStreamer `tee` → two Wave5 H.264
  encoders (`v4l2h264enc`) → `mpegtsmux` → `udpsink` multicast (4 × 188 B per datagram, 752 B payload), DSCP CS3,
  TTL 1 (flat L2). H.264 only. Max 2 simultaneous sources per mesh.
- Fixed ladder in v1: mainline wave5 reads the bitrate only at STREAMON and has no FORCE_KEY_FRAME control, so neither
  bitrate nor keyframes change at runtime (V-VID-4 closed):

| Rendition | Format | Bitrate | Notes |
|---|---|---|---|
| HQ | per source (`video.high_mode`): 1080p30 (default) or 720p60 | 3 Mb/s | H.264 High, no B-frames, GOP 1 s; Wave5 encodes UYVY directly (zero-copy) |
| LQ | 640×360 @ 15 fps (exact 3:1 from 1080p) | 0.5 Mb/s | GOP 1 s; scaled on the CPU (libyuv NEON: UYVY→I420 + downscale) |

- Wave5 alignment (V-VID-1 closed): `W5_ENC_RAW_STEP_HEIGHT` = 16, so 1080 rounds to 1088: capture buffers
  ≥ 3840×1088 bytes, crop 1080 via `S_SELECTION`.
- LQ hardware scaling only when a mainline-compatible path exists (TI VPAC MSC needs TIOVX vendor firmware + an
  out-of-tree kernel patch; or an open-FPGA scaler, e.g. Antmicro's CrossLink-NX Video Converter); R4.
- Groups: HQ `239.73.32.N:5600`, LQ `239.73.33.N:5600`. 4 × 188 B datagrams fit batman's multicast packet type
  (1280 B with its destination list, 04 §8) up to 79 subscriber nodes, which batman-adv uses for every datagram
  (ADR-171): no flooding; cost ~6 % more header overhead than 7 × 188 B. Per-node video
  egress capped at 5 Mb/s (tc police; HQ + LQ = 3.5 Mb/s per source).
- Per-viewer selection via node-local RTSP: every node runs MediaMTX as RTSP server on the service IP
  (`10.73.255.254:8554`, ADR-065). When its EUD opens `rtsp://10.73.255.254:8554/skein-<S>` (S = source node), videod
  on that node joins the HQ group of S if the batman path throughput to S is ≥ 1.5 × the HQ bitrate (4.5 Mb/s) for
  10 s, else the LQ group, and feeds the selected rendition to the MediaMTX path `skein-<S>`; it switches at keyframes
  (GOP 1 s) with hysteresis: down to LQ when the path is < 1.2 × HQ (3.6 Mb/s) for 3 s or MPEG-TS continuity loss
  > 2 % over 5 s; ≥ 10 s between switches (ADR-070 D1). Feed: MediaMTX path `skein-<S>` uses `runOnDemand` to start
  `skein-videod relay <S>` (joins the chosen group, switches at keyframes, publishes to the local MediaMTX over RTSP);
  it stops 10 s after the last reader leaves (ADR-070 D2). The group is left when the last RTSP session for S closes.
- Video groups are joined by the viewer node itself on `br0`, never by EUD IGMP over USB, so batman pulls video only
  to nodes with an RTSP viewer.
- The RTSP URL is the same on every node (anycast service IP), so each source has one "auto" ATAK/iTAK video entry
  (camera marker §7.3, `__video` URL = the RTSP URL). RTSP serves both ATAK and iTAK (iTAK plays only
  RTSP/RTSPS/RTMPS, no UDP multicast). Supersedes the two HQ/LQ entries (ADR-045) and the unicast relay fallback
  (V-VID-5). Playback on both apps: V-VID-2, V-VID-3, V-VID-6.
- Dropped in v1: receiver reports (UDP 5610), queue-delay probes (UDP 5611), the adaptive encoder loop and forced IDR
  on new subscribers; they may return with the adaptive encoder once TI's wave5 runtime bitrate/force-IDR patches are
  ported (later task, N16).
- Status JSON with reason strings for every selection decision; deterministic decision-vector tests (T29).

Pipeline sketch:

```
Source node N:
v4l2src (SDI bridge, UYVY; 1080p: buffers ≥ 3840×1088 B, crop 1080) ! tee name=t
t. ! queue ! v4l2h264enc (HQ, 3 Mb/s, GOP 1 s) ! h264parse ! mpegtsmux alignment=4 ! udpsink 239.73.32.N:5600 qos-dscp=24 ttl-mc=1
t. ! queue ! [libyuv NEON: UYVY→I420, 640×360, 15 fps] ! v4l2h264enc (LQ, 0.5 Mb/s, GOP 1 s) ! h264parse
   ! mpegtsmux alignment=4 ! udpsink 239.73.33.N:5600 qos-dscp=24 ttl-mc=1

Viewer node (per source S with an RTSP session):
udpsrc 239.73.32.S:5600 | 239.73.33.S:5600 (joined on br0 by videod; switch at keyframes)
  → MediaMTX path skein-<S> → rtsp://10.73.255.254:8554/skein-<S> → EUD (ATAK / iTAK)
```

### 7.3 CoT details (`skein-cotd`, ADR-047)
- Radio marker: CoT type `a-f-G-U-U-S-R` (2525C SFGPUUSR "radio unit"; V-SA-1 closed), uid `SKEIN-<N>`,
  callsign/display name = node callsign, `skein-N` when no callsign is set; detail: contact, `<remarks>` with link summary, battery in v2. Every 10 s or 25 m movement
  (×3 slower under linkd's congestion hint); stale 5 min. TAK protobuf mesh format by default; per-node switch to XML
  (`cot.format`); multicast egress pinned to `br0`, DSCP AF41.
- Suppressed while an EUD is attached to the node (USB link up + active DHCP lease + ARP reply, from eudd): one icon per
  person; unattended relays/vehicles are still shown.
- Camera marker: one per video source ("auto" entry, ADR-064), type `b-m-p-s-p-loc` uid `SKEIN-<N>-CAM` (ADR-070 D3;
  was `SKEIN-<N>-CAM-HQ` / `-LQ`), `__video` URL = `rtsp://10.73.255.254:8554/skein-<N>` (§7.2); sent every 30 s and on
  change, stale 5 min; always published when the source has a position.
- CoT TCP endpoint (ADR-065): plain TCP CoT streaming on the service IP `10.73.255.254:8087`; bridges mesh SA
  `239.2.3.1:6969` and GeoChat `224.10.10.1:17012` ↔ TCP clients; a client's own CoT is republished to the mesh
  multicast groups (AF41, mesh format `cot.format`), never echoed back to the sender. iTAK always uses it (configured
  as TAK server `10.73.255.254:8087` TCP; no dependence on iOS multicast over USB); Android ATAK uses multicast (static
  mdb entries on `usb0`, §7.4) and may also use the TCP endpoint.
- Position: own GNSS first (u-blox L1/L5 + PPS; gpsd + chrony); without a fix, adopt the attached EUD's self-position —
  CoT accepted only from the EUD's IP (multicast or the TCP endpoint) and only for the EUD's own PLI uid, learned from
  its first self-report. cotd owns the merged GNSS/EUD position and publishes it to gossipd (NodeAnnounce).
- NMEA GGA + RMC ≥ 1 Hz with current UTC to the Android EUD on UDP 4349 (ATAK Network GPS default port) when the radio
  has a fix (per-node toggle `eud.nmea`, default on) (sent to whichever EUD is attached; iPhones ignore UDP 4349, so no phone-type detection; ADR-070 D5). iTAK has
  no external/network GPS input: iPhones use their own GPS; the radio's position reaches them via radio PLI (V-EUD-4
  closed).
- Mesh time without GNSS: chrony peering (REQ-SA-03).

### 7.4 EUD details (`skein-eudd`)
- `usb-gadget` crate (configfs), ADR-065: CDC-NCM in configuration 1 + CDC-ECM fallback (iOS accepts NCM; ECM reported
  working on iPhone 15 Pro; V-EUD-1 checks our gadget on iOS); configuration attributes self-powered (`bmAttributes`
  0xC0). Device-side MAC `02:73:00:NN:00:0E`.
- Host-side MAC (configfs `host_addr`, the MAC the phone sees) = the factory-programmed EUI-48 of a Microchip
  24AA02E48 EEPROM read over I²C (small breakout on v1 eval kits, on-board on the v2 carrier). It is globally
  administered (U/L and I/G bits clear): Linux usbnet names cdc_ether/cdc_ncm links `usb%d` when the MAC is locally
  administered, and Android 13/14 EthernetTracker manages only `eth\d` (Android 15: `(usb|eth)\d+`, OEM-dependent).
  V-EUD-2 closed. No EEPROM fitted: eudd falls back to the locally administered host MAC `02:73:00:NN:00:0F` and
  the dashboard warns "Android EUDs not supported on this node" (ADR-070 D6).
- EUD services on the anycast service IP `10.73.255.254` (ADR-065; on `br0` of every node, kept off the mesh by radiod,
  §7.6): RTSP :8554 (MediaMTX, §7.2), CoT TCP :8087 (cotd, §7.3), NTP :123 (chrony), dashboard :80, Mumble :64738
  (umurmur). Phones are configured once with the same addresses on every node.
- `usb0` is a `br0` port with **permanent bridge mdb entries** (set by radiod) for ATAK SA `239.2.3.1`, GeoChat
  `224.10.10.1` and the node's primary + secondary TG groups (`239.73.16.n`, updated when the TGs change): the EUD
  receives these independent of its IGMP behaviour. Other TGs (Vx) follow EUD IGMP via snooping; video groups are
  joined by the node itself for its EUD's RTSP session (§7.2), not by EUD IGMP. `usb0` is **not** a permanent
  multicast-router port (batman would then request all routable multicast at every EUD node); verify V-NET-11.
- `usb0` ingress (nftables, generated by radiod): DSCP rewrite — traffic to `239.73.16.0/24` → CS6, to
  `239.2.3.1`/`224.10.10.1` → AF41, everything else → CS0 (phones cannot self-promote); bridge filters per 04: only
  IPv4 and ARP cross `bat0`, so the EUD's IPv6 stays on its link (ADR-180).
- dnsmasq on `br0`: `10.73.N.100–199` (one EUD expected); DHCP **without** option 3 (router) and option 6 (DNS) unless
  the `eud.default_route` toggle is on (then option 3 only, §7.6). DHCP option 26 only if the MTU fallback is active
  (§7.6). DHCPv4 only: no router advertisements, no DHCPv6, never option 108 (RFC 8925, ADR-180).
- Android operating procedure: **mobile data off** while using Skein (Android keeps the USB Ethernet link as a
  non-default network; unicast to node-local services — RTSP video, dashboard, Mumla — needs it; N14, V-EUD-5). iPhone:
  iOS 18+; iTAK via the CoT TCP endpoint (V-EUD-6).
- EUD attached state (link + lease + ARP) is published to cotd (marker suppression) and gossipd (capability flag).
- `x86-bench` / `sim`: no gadget; the EUD port is an Ethernet NIC (phone via RTL8153 USB-C Ethernet adapter) or a veth,
  configured identically to `usb0` (service IP included).

### 7.5 Gossip details (`skein-gossipd`, ADR-046)
Protocol in `04-networking.md` (gossip section); summary:
- UDP multicast `239.73.0.1:7373` on `br0`, TTL 1, DSCP AF41, protobuf (`skein-proto`); every packet ≤ 900 B.
- Wire: 4-byte raw prefix `SKG1` (magic + version 1), then a protobuf `Envelope` { header fields: node_id, boot_id
  (u64 random per boot), seq (u32), sent_at_ms (chrony time), callsign (optional); `bytes body` (the serialized
  message); `bytes mac` }.
- mac = HMAC-SHA256 over `"SKG1"` + the serialized Envelope with `mac` empty (whole packet, header included;
  ADR-060), truncated to 16 B; key = HKDF-SHA256(ikm = mesh passphrase, salt = mesh ID, info = `"skein-gossip-v1"`) —
  integrity/authentication only, no encryption; on by default, disabled only in ham profiles (L5). Replay: per sender,
  packets whose (boot_id, seq) is not newer than the last accepted are dropped (T30).
- Messages: NodeAnnounce (10 s ± jitter and on change, ~250 B), LinkSummary (30 s, ≤ 600 B), TalkerEvent
  {tg, node_id, ssrc, state start|stop, sent_at_ms} (talkspurt start/stop, rate-limited), VideoSource (30 s and on
  change), SyncRequest (new node; others re-announce within random 0–3 s, rate-limited), RadarEvent (immediately on
  radar detection: `{pair, next_pair, sent_at_ms}`; all nodes move `mesh5` to `next_pair`, ADR-060).
- Stale after 3 missed intervals, expired after 10; a new boot_id resets state; duplicate node_id with a different
  primary MAC → conflict flag (dashboard + ARP probe), never reboot; profile mismatch → dashboard warning.
- Consumers: dashboard, radiod (dnsmasq hosts `skein-N.mesh`), cotd, pttd (talker names), videod. Not used for gateway
  selection. Load ~2.5 KB/s mesh-wide at 50 nodes (estimate; T11).

### 7.6 `skein-radiod`: reconciler and gateway (ADR-043)
- Applies 04/05: wpa_supplicant mesh configs for `mesh24`/`mesh5` (SAE, 802.11s link settings, fixed channels:
  `mesh24` 1+5 HE40 forced by patch 301 with no 20/40 coexistence fallback (V-NET-14), `mesh5` below), TX power =
  min(requested, card max, max EIRP − antenna gain + feed loss) per band (configured value = total across chains, mt76
  subtracts the path delta; V-REG-10 closed), beamforming off on mesh, deterministic MACs (`mesh24` =
  `02:73:00:NN:00:24`, `mesh5` = `…:00:05`, `bat0`/`br0` = `…:00:01`, `usb0` device side = `…:00:0E`), batman options
  over genl, bridge (snooping, IGMP querier, `usb0` mdb entries §7.4), `disable_ipv6` on every mesh and EUD interface
  before it comes up (ADR-180), nftables, tc caps (video CS3 5 Mb/s, bulk CS1 2 Mb/s per node), dnsmasq.
- Driver-agnostic (ADR-063): radiod and linkd use nl80211/cfg80211 only; driver-specific behaviour (firmware-hang
  detection, driver reload, coverage-class quirks, debugfs incl. radar injection) lives in per-driver quirk modules
  `mt7915e`, `mt7996e`, `ath12k`, selected from the configured card; in the simulator, `hwsim` (card `hwsim`), which
  refuses a reload with its reason and leaves radar to the scenario's events (ADR-185). The modules are a closed enum
  of descriptors; a field for which docs/plan give no value reads unverified, and an unverified TX power path starts
  no band: mt7915e's until V-REG-19 confirms one wiphy per band (WPR.2) (ADR-211).
- TX power is set before the band starts and read back after the join (ADR-193). A restarted radiod adopts a band it
  finds running when its unit is active, its interface and channel match, its configuration file is the one radiod
  would render now and wpa_supplicant reports that file's `id_str`; radiod writes a band's file only while its unit is
  stopped, in `/run/skein/radiod`, which survives radiod's restarts (ADR-191, ADR-209).
- `mesh_nolearn`: after each mesh join radiod plans `set-mesh-nolearn` from a read-back and sets
  `NL80211_MESHCONF_NOLEARN` over nl80211 (upstream since Linux 5.9; refused before the join; wpa_supplicant does not
  set it), with `mesh_fwding=0` (V-NET-12 closed; ADR-210).
- Coverage class: one value per node from the maximum of the two band settings (04: 5000 m `mesh24`, 3000 m `mesh5` →
  5000 m, class 12 as `iw phy <phy> set distance` computes it, 04 §4.2), because on mt7915e it applies to both bands of
  the card; planned as `set-coverage-class` when the value differs, and not where the card's quirk module has none
  (hwsim) (ADR-210); only ACK/CCA timeouts change (V-NET-2 closed). AQL + airtime fairness are active by default on
  mt7915e (V-NET-5 closed).
- Anycast service IP (ADR-065): `10.73.255.254` on `br0` of every node; the nftables bridge filter drops ARP and IP for
  it on `bat0` in both directions, so it never crosses the mesh and every EUD reaches its own node's services (§7.4).
- Containers: bridged podman/netavark network by default; CS1 (bulk) marking by container subnet in the nftables
  forward hook (ADR-069).
- `mesh5` channel (`ground` only): 40 MHz pair sequence derived deterministically from a hash of the mesh ID over the
  allowed pairs 100+104, 108+112, 132+136 — every node of a mesh computes the same sequence, different meshes spread
  uniformly (EU near-uniform channel loading, assumption A-REG-2); weather-radar pairs excluded (A-REG-3). Algorithm `chan-seq-v1`
  (ADR-060, frozen, in `skein-config`): seed = SHA-256("skein-chan-v1" ‖ mesh ID); Fisher–Yates shuffle of the pairs in
  canonical order with a ChaCha20 RNG seeded by the seed; radar moves are announced by gossip `RadarEvent`.
- CAC and radar (every `ground` node is a DFS master): CAC 60 s at boot and before using another pair; `mesh5`
  transmits only afterwards while `mesh24` carries the mesh. In-service monitoring; on radar: vacate within 10 s, the
  pair is blocked for the 30-min non-occupancy period, the node moves to the next pair of the same hashed sequence
  (deterministic, so the mesh converges), with mesh channel-switch announcements (wpa_supplicant patches 011/012;
  without 010/011/012 a radar hit can split the mesh; verify on WPR, V-NET-9); no pair available → `mesh5` down,
  dashboard alarm; return to the first pair when its non-occupancy ends. wpa_supplicant mesh does a normal CAC (no
  background/zero-wait DFS for mesh).
- `mesh5` is down while `mounting` is unset (dashboard banner), for `uas` (off), when no pair is available (alarm) and
  when its regulatory validation fails (`mesh24` unaffected). A mounting change restarts `mesh5` only (`ground`: CAC,
  then join).
- MTU: 1560 on `mesh24`/`mesh5` so `bat0` carries 1500 unfragmented (V-NET-3); fallback `bat0`/`br0` 1460 + MSS clamp
  + DHCP option 26. MSS clamping on the gateway WAN regardless. T25.
- Gateway node (`gateway.uplink_enabled`; `eth0` is never bridged): Ethernet port = WAN (systemd-networkd DHCP
  client), nftables NAT masquerade `br0` → WAN, WAN input policy drop (established/related only), no forwarding
  WAN → mesh, MSS clamp; batman `gw_mode server` with the configured bandwidth (default 10/10 Mbit/s).
- Uplink health: carrier + DHCP lease + ping to 2 configurable targets every 5 s; 3 failures → withdraw the gateway
  (`gw_mode client`) so clients fail over; 3 successes → restore `gw_mode server`.
- Other nodes: `gw_mode client` (default `gw_sel_class`); radiod reads batman's selected gateway originator MAC →
  node ID N (decoded from either the `mesh24` or the `mesh5` MAC, both encode N, so a primary-interface change does not
  break it) → default route via `10.73.N.1` on `br0`; local dnsmasq forwards to the gateway's dnsmasq; chrony may add
  internet NTP servers while a gateway exists. Failover target ≤ 30 s (REQ-NET-13, T23). Several gateways may exist.
- batman's gw client mode intercepts DHCP; the bridge filter drops DHCP towards `bat0` first, so each node keeps
  serving its own EUD.
- EUD default-route toggle (per node, default off): off → DHCP without options 3 and 6 (an iPhone keeps cellular;
  Android runs with mobile data off, §7.4); on → DHCP option 3 = `10.73.N.1` only (no option 6), the node forwards to
  the selected gateway (`net.ipv4` `send_redirects=0`), EUD internet traffic marked bulk (CS1) and capped.
- API bodies (`skein-api`'s `radiod` module, ADR-177, S3.01h): `GET /status` is what the node does (the profile, the
  mounting, each band's state with its reason's `kind()` and its §4 check; the observed channels, TX power and DFS
  state of 05 §5.2 step 7 join with S3.02 and S3.06); `GET /state` is the reconciler's view (`node.toml`'s revision for
  `If-Match`, the desired state, the last plan: skein-radio-core's outcome and each band's actions with their reasons
  or why it has none, as the core's kinds, ADR-198; the observed state joins with S3.02); `POST /apply` replies with
  the assessment after the write (ADR-182). The revision is skein-config's: `load` returns it with the configuration, a
  `Revision` newtype, the SHA-256 of the same `node.toml` bytes it parsed (64 lowercase hex digits), so a revision and
  a missing file cannot disagree (no file, no revision, no `ETag`). The `ETag` is skein-http's `StrongETag`, and
  `POST /apply`'s `If-Match` or `If-None-Match: *` its `Precondition`, exactly one and strongly compared; an existing
  file without a revision never passes `If-None-Match: *` (ADR-214, ADR-222).

### 7.7 `skein-linkd`
Behaviour in `04-networking.md` (link manager). Inputs: nl80211, batman netlink, wpa_supplicant events, kernel log.
Removing a peer (dead or blocked neighbour, `MESH_PEER_REMOVE`, V-NET-8) makes the dead state visible to batman at the
next ELP run; the fast-repair patch (Part A) then forces that neighbour's link throughput to 0 in route comparison.
A stale peer (04 §13, #367), a rebooted neighbour whose old station this node kept, passes every nl80211 criterion:
the new instance's ACKs and beacons keep the station active, while batman hears no ELP from it. The band never peers
again by itself, and stock batman may route over it until its 200-s purge (04 §6.1). The proposed criterion, decided
with S4.09 and its ADR (#67): remove a peer whose station looks alive while batman has heard no ELP from it for
3 × `elp_interval`; it is also #278's survivor-side reset.
Exposes per-band health (single card = both bands, N8) incl. firmware-hang detection (driver-specific patterns from the
card's quirk module, §7.6) for the watchdog logic (§8.1),
congestion hints for cotd/videod, and link summaries for gossip. Generic Wi-Fi metrics also come from
prometheus-node-exporter (wifi collector).

## 8. Reliability (ADR-053)

### 8.1 Watchdog
- Hardware: systemd `RuntimeWatchdogSec=30s` (PID 1 pets the platform watchdog; kernel or PID 1 hang → reset) and
  `RebootWatchdogSec=10min`.
- Services: `Type=notify` + `WatchdogSec=10s` per service; each daemon sends `WATCHDOG=1` only while its main loops are
  healthy and every supervised task runs, and exits with a failure as soon as such a task ends (ADR-206);
  `Restart=always`; `StartLimitBurst=5` within 60 s → reboot. radiod's loop pings every `WatchdogSec`/2 and before
  each command, and bounds every command below that interval, the bound measured by S3.04d (ADR-208); a driver reload
  runs in a task (ADR-192), which comes with the first quirk module that reloads (ADR-211).
- Radio firmware hang (mt76, N1: MCU timeouts mt76#690, beaconing #912): skein-linkd detects no TX/RX progress on a
  band for 10 s while peers are expected, or a driver hang sign in the kernel log (quirk module; `mt7915e`: mt76's
  `Message %08x (seq %d) timeout`, `mt7915/mcu.c:165`, ADR-211) → skein-radiod reloads the driver through the card's
  quirk module (`mt7915e`, `mt7996e` or `ath12k`: module remove/insert or PCI remove/rescan) and re-applies the radio
  config (incl. CAC on `mesh5`); max 3 reloads per 10 min, then reboot. Both bands drop during a reload.
- Recovery limits (T27): service ≤ 15 s, radio ≤ 60 s (`mesh5`: plus its CAC, ADR-194), kernel hang → hardware reset
  ≤ 60 s.
- `pcie_aspm=off` against ASPM panics (mt76#886). Tests: T27, WPR soak.

### 8.2 Factory reset
- Wipes `/persist` (node.toml, SSH host keys, mesh passphrase, node identity) and the `containers` partition; both
  root slots, ESP and A/B state are kept. Next boot runs on Nix defaults (mounting unset; no node ID unless the image sets one, no mesh
  name or passphrase, so both bands stay down until the node is provisioned again, ADR-076, ADR-079).
- Triggers: dashboard action (with confirmation) and `skeinctl` (USB-C local access is trusted) → reboot → wipe in
  early boot before `/persist` is mounted; a "factory reset" boot-menu entry (systemd-boot) on `evk` and `x86-bench`
  for recovery without network; v2 also the volume knob pressed at power-on.

## 9. Runtime configuration file (`/persist/skein/node.toml`)

```toml
[node]
id = 7
# callsign = "IU0XYZ"        # optional in etsi (CoT, RTCP NAME, gossip); unset → CoT callsign `skein-N`;
                             # 1–32 bytes UTF-8 without control characters, not normalised, like the mesh name (ADR-076)
profile = "etsi"             # only profile in v1
mounting = "ground"          # ground | uas; unset → mesh24 only, mesh5 down + dashboard banner; uas → mesh5 off (05)

[mesh]
name = "alpha"               # mesh ID suffix (both bands); the mesh ID hash selects the mesh5 pair sequence (§7.6);
                             # 1–26 bytes UTF-8 without control characters (Cc; format characters Cf such as U+200B
                             # pass), case-sensitive, not normalised: "é" as U+00E9 or e+U+0301 are two meshes (ADR-076)
# The SAE passphrase (also the gossip HMAC key source) is not here: /persist/skein/mesh-passphrase, 8–63
# printable ASCII characters (one trailing newline is ignored, ADR-077), readable only by skein-radiod and
# skein-gossipd (ADR-076), written by skein-radiod (`PUT /passphrase`, ADR-182).

[radio.mesh24]
antenna_gain_dbi = 5.0       # default 5 dBi (bundled antennas, verify); >= 0
feed_loss_db = 0.0           # default 0, capped at 3 dB
# tx_power_dbm = 17          # optional request, any finite value (ADR-077); effective = min(request, card max,
                             # max EIRP − gain + loss), whole dBm rounded down; below 0 dBm → band down (A16, ADR-080)

[radio.mesh5]
antenna_gain_dbi = 5.0
feed_loss_db = 0.0

[cot]
format = "protobuf"          # TAK protobuf mesh format; "xml" as per-node switch
                             # CoT TCP endpoint 10.73.255.254:8087 is always on (iTAK TAK-server setting)

[ptt]
primary = 1
secondary = 2
opus_kbps = 24

[audio]
accessory_power = false      # 3.3 V current-limited accessory power on the NATO 6-pin (pin E or F, V-HW-10); default off (ADR-070 D4)

[video]
enabled = true
high_mode = "1080p30"        # default; or "720p60" — HQ fixed at 3 Mb/s; LQ fixed 640×360 @ 15 fps, 0.5 Mb/s (ADR-064)

[qos]
video_cap_mbps = 5
bulk_cap_mbps = 2

[gateway]
uplink_enabled = false       # Ethernet port becomes WAN (DHCP client, NAT, gw_mode server)
bandwidth = "10mbit/10mbit"  # advertised to batman gateway clients (default 10/10 Mbit/s)
health_targets = ["…", "…"]  # 2 ping targets, checked every 5 s with carrier + DHCP lease (§7.6)

[eud]
default_route = false        # false: DHCP without options 3/6; true: option 3 = 10.73.N.1 only, EUD internet via the
                             # selected gateway (bulk, capped)
nmea = true                  # NMEA GGA+RMC ≥ 1 Hz to an Android EUD (UDP 4349, ATAK Network GPS) when the radio has a
                             # GNSS fix; iTAK has no network GPS input
# Gadget (NCM + ECM fallback, self-powered) and host MAC (24AA02E48 EUI-48) are not configurable (§7.4).
```

Without a node ID, a mesh name and a passphrase (first boot, after a factory reset) both bands stay down (ADR-079). A `node.toml` that cannot
be read (syntax error, unknown key, wrong type or value) keeps both bands down with an error on the dashboard; there is
no fallback to the Nix defaults (ADR-076). The dashboard only writes validated files.
Every section, in `defaults.toml` too, is a TOML table (a `[section]` header, dotted keys or an inline table); an
array or a datetime in its place is a wrong type (#500, #549).

Channels are not configured per node: no per-node channel or width override in v1. `mesh24` is fixed (1+5); `mesh5`
follows the mesh ID hash and DFS events (§7.6).

## 10. Conventions

- Commits: Conventional Commits; DCO `Signed-off-by`; one logical change per PR, CI green before merge.
- Every new daemon feature: unit tests + one NixOS test or sim scenario assertion; control logic (videod HQ/LQ
  selection, linkd) also gets decision-vector tests.
- Docs: decisions → new ADR file in `docs/adr/`; plan docs updated in the same PR when behaviour changes.
- Versioning: CalVer for images (`2027.01.0`), crates follow the image version; release artefacts per §5.4.
- Third-party binaries (Wi-Fi card firmware from linux-firmware, Compex `board.bin`/`regdb.bin` if the WLE7002E25 is
  chosen, Wave5 firmware, TI firmware) are listed in `LICENSES/THIRD-PARTY.md` with their terms (R18).
