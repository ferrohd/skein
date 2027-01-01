# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The dependency lists (checks.crate-deps, policy.nix): ADR-075 item 4, a list per crate since ADR-114 item 4, for every
# pure crate and daemon core since ADR-188 (a new one joins here with its list). Each of these crates has its direct
# dependencies (normal, build and target-specific) on its list. The pure crates get no async runtime, HTTP, protobuf,
# netlink, GStreamer or systemd, and the Skein crates they depend on keep the direction of ADR-075 item 3 and ADR-114
# item 3. Adding a crate to a list is reviewed in its PR with the ADR-081 vetting (an ADR only where ADR-081 item 4 asks
# for one); transitive dependencies come only through these.
{
  # ADR-075: pure and synchronous.
  skein-common = [
    "serde"
    "thiserror"
    # ADR-094: text forms of enums, a compile-time derive.
    "strum"
    # ADR-095: lists with at least one element.
    "vec1"
    # S2.32, vetted in its PR (ADR-081 item 5): the hex digits of MACs.
    "hex"
  ];
  # ADR-114: the simulator's model, pure and synchronous as skein-common; of the Skein crates, skein-common, the
  # validator and the node settings (ADR-190).
  skein-sim-model = [
    "skein-common"
    # ADR-190 item 5: the validator, for a run's verdicts (`check`) and sim-rng-v1's keystream (ADR-101).
    "skein-config"
    # ADR-190 item 2: the node settings, for the scenarios' node.toml files (ADR-090).
    "skein-settings"
    "serde"
    "thiserror"
    # ADR-091: scenario files are TOML.
    "toml"
    # ADR-094: text forms of enums.
    "strum"
    # ADR-103: routes are GeoJSON.
    "geojson"
    # ADR-101: sim-rng-v1 derives its keys with SHA-256.
    "sha2"
    # ADR-173: Student's t quantile of a comparison across runs, vetted in #385's PR.
    "statrs"
  ];
  # ADR-075 item 3: prost types only, and no Skein crate. `prost` joins with the first message (S4.01).
  skein-proto = [ "prost-build" ];
  # ADR-177 item 3: the daemons' API bodies, pure: serde wire types over skein-common's vocabulary, the validator's
  # and the cores' kinds (ADR-198), their text forms derived with strum (ADR-094). `serde_json` only in its tests.
  skein-api = [
    "skein-common"
    # ADR-198: the conversions from the validator's types stay here.
    "skein-config"
    # ADR-198 item 2: the bodies carry the cores' own kinds, and skein-api converts from the cores' types.
    "skein-radio-core"
    # ADR-222: the revision to and from skein-http's strong entity tag, and `State::precondition`.
    "skein-http"
    "serde"
    "strum"
    "thiserror"
  ];
  # ADR-222 (amending ADR-214): HTTP's strong entity tags and conditional request fields, pure: headers' typed
  # values and http's header map, with its own opaque-tag check; no async runtime, no I/O.
  skein-http = [
    "skein-common"
    "headers"
    "http"
    "strum"
    "thiserror"
  ];
  # ADR-175 item 2: radiod's core, pure and synchronous; no skein-api (item 7). Vetted in S3.01j's PR.
  skein-radio-core = [
    "skein-common"
    # ADR-190 item 9: radiod uses the validator; its core takes the validator's plans and verdicts.
    "skein-config"
    # ADR-094: text forms of the reasons' kinds, a compile-time derive.
    "strum"
    # AGENTS.md *Errors*: a run report that names no action of its plan, a compile-time derive (S3.01p).
    "thiserror"
  ];
  # ADR-190 item 5: the validator, pure and synchronous (ADR-075).
  skein-config = [
    "skein-common"
    "skein-passphrase"
    "skein-profiles"
    "skein-settings"
    # ADR-078: chan-seq-v1 (SHA-256 seed, ChaCha20 keystream), RustCrypto (S1.05); node-id-v1's SHA-256 (ADR-079).
    "chacha20"
    "sha2"
    # S2.32, vetted in its PR (ADR-081 item 5): the hex digits of machine IDs.
    "hex"
    # ADR-094: text forms of enums, a compile-time derive.
    "strum"
    "thiserror"
  ];
  # ADR-190 item 2: the node settings, pure and synchronous (ADR-075); of the Skein crates, skein-common.
  skein-settings = [
    "skein-common"
    "serde"
    "strum"
    "thiserror"
    # ADR-077: node.toml and defaults.toml are parsed here (S1.04b).
    "toml"
  ];
  # ADR-190 item 3: the profile data, pure and synchronous (ADR-075); of the Skein crates, skein-common.
  skein-profiles = [
    "skein-common"
    "serde"
    # ADR-076: profiles.json is parsed here.
    "serde_json"
    "strum"
    "thiserror"
  ];
  # ADR-190 item 4: the mesh passphrase, wiped when dropped (ADR-115); no Skein crate.
  skein-passphrase = [
    "thiserror"
    "zeroize"
  ];
  # ADR-075 item 2, ADR-206: what the daemons share. No netlink, zbus (skein-systemd), GStreamer, skein-api,
  # skein-config or skein-passphrase: a daemon's shell takes those itself.
  skein-runtime = [
    # ADR-095: the drain's failures, at least one; ADR-094: text forms, with strum.
    "skein-common"
    "strum"
    "thiserror"
    # ADR-157 item 5: the tasks, their stop and their handles.
    "tokio"
    "tokio-util"
    "tracing"
    "tracing-subscriber"
    # ADR-206: journald, and sd_notify(3) for READY, STOPPING and the watchdog.
    "tracing-journald"
    "sd-notify"
    # ADR-184, ADR-206 item 7 (S3.01l): the server, the client and the metrics, behind the features `server` and
    # `client`; serde for the bodies, futures for the event streams.
    "axum"
    "futures"
    "http-body-util"
    "hyper"
    "hyper-util"
    "prometheus-client"
    "serde"
    "serde_json"
    # ADR-214: the client's entity tags, typed.
    "headers"
    # The feature `test-util` alone: the temporary socket of the daemons' tests (`testing::temp_socket`).
    "tempfile"
  ];
  # ADR-186: systemd over D-Bus, for skein-sim and radiod; no netlink and nothing of the simulator.
  skein-systemd = [
    "futures"
    "skein-common"
    "strum"
    "thiserror"
    # ADR-199: the job wait's bound (ADR-192 item 2), with tokio's `time`, which zbus's `tokio` feature builds.
    "tokio"
    "zbus"
  ];
  # ADR-178 item 5: Skein's netlink requests and their parsing; no simulator crate, D-Bus, TLS or plotting. An
  # adapter, so ADR-188 item 2 does not require a list; it keeps ADR-178's, as skein-systemd keeps ADR-186's.
  skein-netlink = [
    "futures"
    "genetlink"
    "netlink-packet-core"
    "netlink-packet-generic"
    # The kernel's errnos, read once; in the graph through rtnetlink (ADR-168 item 1).
    "nix"
    "rtnetlink"
    "skein-common"
    # ADR-212, amending ADR-178 item 5: `NetlinkSocket`'s `VariantArray` (ADR-094), a compile-time derive
    # skein-common builds already.
    "strum"
    "thiserror"
    "tokio"
    "tokio-util"
    "tracing"
    "wl-nl80211"
  ];
}
