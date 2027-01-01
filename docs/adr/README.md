# Architecture Decision Records (after bootstrap)

ADR-001 … ADR-070 live in [`docs/plan/02-decisions.md`](../plan/02-decisions.md). Every decision taken after the
repository bootstrap gets its own file here, numbered from **ADR-071** upwards.

## Process
1. Copy [`0000-template.md`](0000-template.md) to `NNNN-short-title.md` with the next free number (4 digits).
2. Fill in the decision, the reasons, the rejected alternatives and the consequences. Reference the issue/PR.
3. If the ADR supersedes or amends an older one, add the marker to the older ADR's heading — **[Superseded by
   ADR-NNN]** or **[Amended by ADR-NNN]** — and change nothing else in it (`02-decisions.md` or here).
4. Update the plan documents affected by the decision in the same PR, and add a row to the index below.
5. Decisions on regulatory limits, kernel code or security need an explicit owner decision (`AGENTS.md`).

## Index
| ADR | Title | Status | Date |
|---|---|---|---|
| [ADR-071](0071-dedicated-ssh-login.md) | Dedicated SSH login, no root login | Accepted | 2026-12-18 |
| [ADR-072](0072-regulatory-check-clarifications.md) | Regulatory checks: clarifications for the build-time implementation | Accepted | 2026-12-18 |
| ADR-073 | (number not used: drafted during S1.04 and merged as ADR-076) | — | — |
| [ADR-074](0074-rust-toolchain-latest-stable.md) | Rust toolchain: latest stable from rust-toolchain.toml | Accepted | 2026-12-18 |
| [ADR-075](0075-pure-skein-common-and-skein-runtime.md) | Pure `skein-common`, daemon code in `skein-runtime` | Accepted | 2026-12-18 |
| [ADR-076](0076-runtime-config-and-profile-data.md) | Runtime profile data, provisioning and node.toml handling | Accepted | 2026-12-18 |
| [ADR-077](0077-node-configuration-details.md) | Node configuration details | Accepted | 2026-12-18 |
| [ADR-078](0078-chan-seq-v1-exact-specification.md) | `chan-seq-v1`: exact specification | Accepted | 2026-12-18 |
| [ADR-079](0079-node-id-provisioning.md) | Node ID set at provisioning; `node-id-v1` only suggests one | Accepted | 2026-12-18 |
| [ADR-080](0080-tx-power-arithmetic-and-a16.md) | TX power formula: exact arithmetic, whole-dBm setting, check A16 | Accepted | 2026-12-19 |
| [ADR-081](0081-prefer-vetted-crates.md) | Prefer a vetted crate over own code | Accepted | 2026-12-19 |
| [ADR-082](0082-linux-skein-stock-kernel-checked-fragments.md) | `linux-skein`: stock latest-stable kernel with checked config fragments | Accepted | 2026-12-19 |
| [ADR-083](0083-a11-regdb-encoding-and-eirp-in-mw.md) | A11 compares in the regulatory database's encoding; profiles carry the EIRP limit in mW | Accepted | 2026-12-19 |
| [ADR-084](0084-wpa-supplicant-2-12-2-and-mesh-patch-set.md) | wpa_supplicant 2.12.2 with a pinned, verified mesh patch set | Accepted | 2026-12-19 |
| [ADR-085](0085-nixos-module-and-flake-layout.md) | NixOS module and flake layout | Accepted | 2026-12-19 |
| [ADR-086](0086-node-identity-values-in-skein-common.md) | Node identity values live in `skein-common`; `skein-radiod` sets the hostname | Accepted | 2026-12-19 |
| [ADR-087](0087-wmediumd-patches.md) | Skein's patches to the wmediumd fork: one-way SNR, HT/VHT rates, no Block Ack | Accepted | 2026-12-19 |
| [ADR-088](0088-simulator-patched-mac80211-hwsim.md) | The simulator runs a patched mac80211_hwsim that reports A-MPDU tx status | Accepted | 2026-12-20 |
| [ADR-089](0089-wmediumd-rate-model-details.md) | wmediumd's rate model in S2.19: 802.11's codes, legacy receive rates, contention kept, zeroed stations | Accepted | 2026-12-20 |
| [ADR-090](0090-simulator-runtime-setup.md) | The simulator sets up each scenario at run time | Accepted | 2026-12-20 |
| [ADR-091](0091-scenario-format.md) | Scenario format: node.toml settings, groups that scale, fields added by the tasks that use them | Accepted | 2026-12-20 |
| [ADR-092](0092-scenario-events-and-traffic.md) | Scenario events and traffic: every kind with its targets, timelines checked, asserts with S2.13 | Accepted | 2026-12-20 |
| [ADR-093](0093-sim-testbed.md) | skein-sim's testbed: names and addresses, radios told apart by address, one run at a time, rust-netlink | Accepted | 2026-12-20 |
| [ADR-094](0094-strum-text-forms.md) | Text forms of enums derived with strum | Accepted | 2026-12-20 |
| [ADR-095](0095-vec1-non-empty-lists.md) | Lists with at least one element are `vec1::Vec1` | Accepted | 2026-12-20 |
| [ADR-096](0096-wmediumd-per-run.md) | wmediumd per run: one medium per band, started before the radios, a run ends if it stops | Accepted | 2026-12-20 |
| [ADR-097](0097-sim-systemd-over-dbus.md) | skein-sim controls systemd over D-Bus, with zbus and its own proxy | Accepted | 2026-12-20 |
| [ADR-098](0098-sim-node-containers.md) | Sim node containers: NixOS's template in the node's namespace, booted together, a passphrase per run | Accepted | 2026-12-20 |
| [ADR-099](0099-node-modules-build-the-crates.md) | Node modules build Skein's crates from their own nixpkgs, with the flake inputs passed by `importApply` | Accepted | 2026-12-20 |
| [ADR-100](0100-sim-static-mesh.md) | A temporary static mesh on sim nodes, from each node's own configuration | Accepted | 2026-12-20 |
| [ADR-101](0101-sim-link-budget.md) | The simulator's link budget: log-distance per band, wmediumd's noise level, shadowing per link, `sim-rng-v1` | Accepted | 2026-12-20 |
| [ADR-102](0102-airborne-links-scenario-exponent.md) | Airborne links keep the band's model; a relay scenario lowers the band's exponent | Accepted | 2026-12-21 |
| [ADR-103](0103-sim-tracks-and-routes.md) | Mobility: every trajectory is a track; GeoJSON routes on the scenario's `geo_origin` | Accepted | 2026-12-21 |
| [ADR-104](0104-sim-random-waypoint.md) | Random waypoint and random placement: Mininet-WiFi's model as tracks, draws per node ID, a 1-m area floor, a trip limit | Accepted | 2026-12-21 |
| [ADR-105](0105-sim-link-updates.md) | The simulator's links follow the nodes: one-way SNRs at 10 Hz, set before the boot, card_max over nl80211 | Accepted | 2026-12-21 |
| [ADR-106](0106-ci-jobs-from-the-flake.md) | CI: a runner per job of the flake, cached derivations skipped, one gate check | Accepted | 2026-12-21 |
| [ADR-107](0107-sim-events-on-the-testbed.md) | Events on the simulator's testbed: link events in the medium at their time, strengths, the cut, power events in S2.09b | Accepted | 2026-12-22 |
| [ADR-108](0108-sim-power-events.md) | A node's power on the simulator's testbed: off the air and cleared, built and booted again, one turn per node | Accepted | 2026-12-22 |
| [ADR-109](0109-cfg80211-dfs-state-per-namespace.md) | Skein's cfg80211 shares DFS state only within a network namespace, out of tree with linux-skein | Accepted | 2026-12-22 |
| [ADR-110](0110-sim-traffic-generators.md) | Traffic in the simulator: generators in skein-sim, flows with names and windows, measured into the run's directory | Accepted | 2026-12-22 |
| [ADR-111](0111-sim-metrics-and-event-log.md) | Metrics in the simulator: every node's kernel state each second over netlink, and the events as played, in the run's directory | Accepted | 2026-12-22 |
| [ADR-112](0112-sim-airtime-from-wmediumd.md) | Airtime in the simulator: wmediumd's frame records, 802.11's TXTIME, each frame by its transmitter and kind each second | Accepted | 2026-12-23 |
| [ADR-113](0113-sim-airtime-by-batman-packets.md) | Airtime by batman-adv's packets: data frames decrypted with their transmitter's keys, the control share and the floods beside it | Accepted | 2026-12-23 |
| [ADR-114](0114-sim-model-crate.md) | `skein-sim-model`: the simulator's pure model as a crate of its own | Accepted | 2026-12-24 |
| [ADR-115](0115-secrets-wiped-with-zeroize.md) | Secrets are wiped with `zeroize` | Accepted | 2026-12-24 |
| [ADR-116](0116-rounding-by-unit-type.md) | Rounding a decibel value is tied to its unit type | Accepted | 2026-12-24 |
| [ADR-117](0117-txtime-one-bcc-encoder.md) | TXTIME counts the tail of one BCC encoder | Accepted | 2026-12-24 |
| [ADR-118](0118-allowed-pairs-structure-in-the-profile-type.md) | The structure of `allowedPairs` is the profile type's, for every profile | Accepted | 2026-12-24 |
| [ADR-119](0119-node-checks-preview-without-a-passphrase.md) | A node's checks can be previewed without its passphrase | Accepted | 2026-12-24 |
| [ADR-120](0120-run-directory-as-loaded.md) | The run's directory holds the scenario as it was loaded, and its route files | Accepted | 2026-12-24 |
| [ADR-121](0121-sim-multicast-flows.md) | Multicast flows in the simulator: SA and chat at each EUD's phase, PTT's stand-in taking turns, receivers that never join | Accepted | 2026-12-24 |
| [ADR-122](0122-profile-data-sealed-by-declarations.md) | Profile data is sealed: `profiles.nix` alone declares its options, and only it or a test defines them | Accepted | 2026-12-24 |
| [ADR-123](0123-profile-structure-in-the-type-alone.md) | The profile type alone checks the structure; `allowedPairs` has one definition | Accepted | 2026-12-24 |
| [ADR-124](0124-sim-links-at-the-time-of-each-set.md) | The simulator's links: each set at the time it is made, never back to an earlier one | Accepted | 2026-12-24 |
| [ADR-125](0125-sim-links-across-bands-cut.md) | The simulator's wmediumd configuration cuts every link across bands | Accepted | 2026-12-24 |
| [ADR-126](0126-sim-tls-sessions-with-rind.md) | TLS sessions in the simulator: RFC 9411 transactions on rustls, with rind as the provider in skein-sim only | Accepted | 2026-12-24 |
| [ADR-127](0127-sim-asserts.md) | Asserts in the simulator: k6 thresholds on metrics of the run's files, judged when the run ends | Accepted | 2026-12-24 |
| [ADR-128](0128-profiles-json-sealed-by-final-values.md) | `/etc/skein/profiles.json` is sealed: `/etc` is built only with the file made from the sealed data at its path | Accepted | 2026-12-24 |
| [ADR-129](0129-wmediumd-netlink-receive-buffer.md) | wmediumd's socket to hwsim: a 16 MiB receive buffer without auto-ACK, so no frame is lost before the medium | Accepted | 2026-12-24 |
| [ADR-130](0130-sim-links-never-set-cut.md) | The simulator's wmediumd configuration cuts every link skein-sim never sets, each with its reason | Accepted | 2026-12-24 |
| [ADR-131](0131-cfg80211-mesh-igtk.md) | Skein's cfg80211 accepts a mesh point's IGTKs, which Linux 7.3 refuses, until a stable kernel has the fix | Accepted | 2026-12-24 |
| [ADR-132](0132-sim-euds-announce-themselves.md) | EUDs announce themselves in the simulator: a gratuitous ARP reply until their node's translation table holds them | Accepted | 2026-12-24 |
| [ADR-133](0133-sim-routing-metrics.md) | Routing metrics for asserts: formation, route switches, route changes and loops from the nodes' best routes | Accepted | 2026-12-24 |
| [ADR-134](0134-sim-link-channel-airtime-metrics.md) | Link, channel and airtime-category metrics for asserts; fragments and multicast copies in categories of their own | Accepted | 2026-12-24 |
| [ADR-135](0135-sim-report.md) | The run's report: Markdown with each assert's plot over the run's time, and what the run ran on | Accepted | 2026-12-25 |
| [ADR-136](0136-sim-medium-tries.md) | The simulator's medium: each try decided when it starts, a retry's backoff its sender's own | Accepted | 2026-12-25 |
| [ADR-137](0137-mesh-is-one-ip-link.md) | The mesh is one IP link: an on-link /16 over batman-adv, IP routing only between meshes | Accepted | 2026-12-25 |
| [ADR-138](0138-sim-wire-headers-with-zerocopy.md) | Ethernet, 802.1Q, IPv4 and UDP headers in skein-sim: own structs cast by zerocopy, pinned to the kernel's uapi layout; no packet-parsing crate | Accepted | 2026-12-25 |
| [ADR-139](0139-sim-hwsim-txq-scheduler.md) | The simulator's hwsim takes frames through mac80211's TXQ scheduler, with AQL and airtime fairness | Accepted | 2026-12-25 |
| [ADR-140](0140-sim-broadcast-flows.md) | Broadcast flows in the simulator: EUDs send to the mesh subnet's broadcast address, every other EUD receives, batman-adv floods them | Accepted | 2026-12-27 |
| [ADR-157](0157-tokio-util-cancellation-and-task-handles.md) | tokio-util for stop signals and task handles, in skein-sim and skein-runtime; a recorder's runtime on a thread of its own | Accepted | 2026-12-25 |
| [ADR-158](0158-sim-teardown-detach-then-release-at-once.md) | skein-sim's teardown: every node's interfaces out of their masters, then every node's radios released at once, then the namespaces | Accepted | 2026-12-26 |
| [ADR-159](0159-sim-medium-per-destination-queues.md) | The simulator's medium: a queue per destination, each queue's head contending on its own | Accepted | 2026-12-26 |
| [ADR-160](0160-cfg80211-released-socket-per-namespace.md) | Skein's cfg80211 acts on a released netlink socket only in its own network namespace, until the kernel has the fix | Accepted | 2026-12-26 |
| [ADR-162](0162-ci-fewer-jobs-prebuild-runs-sized-to-the-change.md) | CI: fewer jobs per run, the simulator's inputs built once, runs sized to the change | Accepted | 2026-12-26 |
| [ADR-163](0163-sim-medium-backoff-after-each-frame.md) | The simulator's medium: a backoff after each frame, so a station's backlog doesn't always win the medium | Accepted | 2026-12-26 |
| [ADR-164](0164-sim-hwsim-bar-after-a-failed-frame.md) | The simulator's hwsim: a BAR after a failed frame that reaches the receiver, and AQL refunded where it charged | Accepted | 2026-12-27 |
| [ADR-165](0165-sim-airtime-keys-read-again-for-a-missing-key.md) | The airtime reads a radio's keys again at once for a frame whose key is missing, once until a read finds it | Accepted | 2026-12-27 |
| [ADR-166](0166-vm-tests-read-guest-files-through-the-shared-directory.md) | VM tests read growing guest files and long outputs through the driver's shared directory, until the test driver stops losing console output | Accepted | 2026-12-27 |
| [ADR-167](0167-sim-tcp-clients-unbound.md) | TCP clients in the simulator connect unbound: the kernel picks their port at connect(), as for a phone's app | Accepted | 2026-12-30 |
| [ADR-168](0168-rust-netlink-1-0-release-candidates.md) | skein-sim on rust-netlink's 1.0 line: the release candidates now, pinned exactly until 1.0 | Accepted | 2026-12-30 |
| [ADR-169](0169-sim-airtime-keys-read-again-for-a-replaced-key.md) | The airtime reads a radio's keys again at once for a frame whose slot's keys open nothing, once until a frame of it opens | Accepted | 2026-12-30 |
| [ADR-170](0170-linux-7-4-series-bump-and-patch-rechecks.md) | Linux 7.4: the series bump, with Skein's kernel patches re-checked for it | Accepted | 2026-12-30 |
| [ADR-171](0171-multicast-packet-type-first.md) | Multicast: batman-adv's multicast packet type for every packet that fits, unicast copies only for larger ones | Accepted | 2026-12-30 |
| [ADR-172](0172-sim-gossip-envelope-categories.md) | Airtime: gossip's envelope in categories of its own, `gossip`, `gossip-copy` and `gossip-flood`, all control | Accepted | 2026-12-30 |
| [ADR-173](0173-sim-comparisons-across-runs.md) | Comparisons across runs: runs paired by seed, Student's t on their log-ratios or differences, verdicts on the interval | Accepted | 2026-12-30 |
| [ADR-174](0174-sim-hwsim-beacons-each-tbtt-once.md) | The simulator's hwsim beacons each TBTT once when mesh synchronisation sets the TSF back | Accepted | 2026-12-30 |
| [ADR-175](0175-daemons-pure-core-thin-shell.md) | Daemons as a pure core and a thin shell | Accepted | 2026-12-30 |
| [ADR-176](0176-crate-layers-and-per-binary-sources.md) | Crate layers checked, and each binary built from its own crates | Accepted | 2026-12-30 |
| [ADR-177](0177-skein-api-daemon-http-types.md) | `skein-api`: the daemons' HTTP and SSE types | Accepted | 2026-12-30 |
| [ADR-178](0178-skein-netlink-shared-adapters.md) | `skein-netlink`: the shared netlink adapters, on rust-netlink | Accepted | 2026-12-30 |
| [ADR-179](0179-sim-testbed-library-and-binary.md) | skein-sim as a testbed library and a binary | Accepted | 2026-12-30 |
| [ADR-180](0180-ipv4-only-mesh-and-eud-link.md) | IPv4 only on the mesh and the EUD link: no IPv6 crosses `bat0`, and the node sends none | Accepted | 2026-12-30 |
| [ADR-181](0181-in-process-tests-of-daemon-cores.md) | In-process tests of several daemon cores on virtual time | Accepted | 2026-12-30 |
| [ADR-182](0182-radiod-writes-node-toml-and-passphrase.md) | radiod writes `node.toml` and the passphrase file; the dashboard and skeinctl apply through its API | Accepted | 2026-12-30 |
| [ADR-183](0183-radiod-observes-on-events-and-every-60-s.md) | radiod observes and plans again on events, after a lost event, and every 60 s | Accepted | 2026-12-30 |
| [ADR-184](0184-daemon-http-stack-and-backoff.md) | The daemons' Unix-socket HTTP: axum servers, hyper clients, prometheus-client; backoff from 1 s by 1.6 to 15 s | Accepted | 2026-12-30 |
| [ADR-185](0185-hwsim-quirk-module-and-quirk-descriptors.md) | The hwsim quirk module: radar from the scenario, a reload refused with its reason; quirk descriptors in radiod's shell, shared at S4.09a | Accepted | 2026-12-30 |
| [ADR-186](0186-wpa-supplicant-units-over-d-bus-skein-systemd.md) | radiod runs the `wpa_supplicant@` units over D-Bus through `skein-systemd`; its control-socket adapter stays in radiod until linkd uses it | Accepted | 2026-12-30 |
| [ADR-187](0187-scenario-library-v1.md) | Scenario library v1: one file per scenario, sized by `--nodes`, judged on what stock batman-adv meets | Accepted | 2026-12-30 |
| [ADR-188](0188-no-crate-layers.md) | No crate layers: dependency lists for the pure crates and the daemon cores | Accepted | 2026-12-30 |
| [ADR-189](0189-radiod-retries-at-its-next-trigger.md) | radiod plans a failed band again at its next trigger, with no backoff | Accepted | 2026-12-30 |
| [ADR-190](0190-skein-common-split.md) | skein-common holds the shared types; the configuration side moves into skein-settings, skein-profiles, skein-passphrase and skein-config | Accepted | 2026-12-31 |
| [ADR-191](0191-radiod-adopts-running-bands.md) | A restarted radiod adopts the bands it finds running, proven by the configuration it rendered | Accepted | 2026-12-31 |
| [ADR-192](0192-radiod-bounds-its-commands.md) | radiod bounds every command below its watchdog's ping interval | Accepted | 2026-12-31 |
| [ADR-193](0193-tx-power-before-the-join.md) | radiod sets a band's TX power before the band joins its mesh | Accepted | 2026-12-31 |
| [ADR-194](0194-t27-mesh5-recovery-includes-its-cac.md) | T27's radio recovery bound for mesh5 includes its CAC | Accepted | 2026-12-31 |
| [ADR-195](0195-member-targets-and-chain-k.md) | Member targets: tables name a group's members by place or by the run's draw; chain-k and its comparison | Accepted | 2026-12-31 |
| [ADR-196](0196-radio-core-plans-interface-creation.md) | skein-radio-core plans a band's interface creation as an action of its own, before its TX power | Accepted | 2026-12-31 |
| [ADR-197](0197-radio-core-decides-adoption.md) | skein-radio-core decides a band's adoption from what the shell read | Accepted | 2026-12-31 |
| [ADR-198](0198-skein-api-takes-the-domains-types.md) | skein-api takes the domain's types as its source of truth: it depends on the domain crates and converts from them | Accepted | 2026-12-31 |
| [ADR-199](0199-skein-systemd-times-its-job-wait.md) | skein-systemd times its job wait with tokio; skein-sim alone waits as `systemctl` | Accepted | 2026-12-31 |
| [ADR-200](0200-skein-profiles-owns-the-profile-fixtures.md) | skein-profiles owns the profile fixtures; tests of other crates build power limits through `test-util` | Accepted | 2026-12-31 |
| [ADR-201](0201-node-churn-and-dense-cot.md) | node-churn: drawn members restart on a written schedule, one at a time; dense carries T7's CoT | Accepted | 2026-12-31 |
| [ADR-202](0202-sim-compare-runs-of-their-variants-duration.md) | `skein-sim compare` compares a run only if it lasts as long as its variant's runs | Accepted | 2026-12-31 |
| [ADR-203](0203-partition-merge.md) | partition-merge: a barbell split past the originator purge, the merge measured in RFC 6412's terms | Accepted | 2026-12-31 |
| [ADR-204](0204-gray-link-in-wmediumd.md) | A gray link: wmediumd loses its unicast data frames, never acknowledged, while its broadcasts pass | Accepted | 2026-12-31 |
| [ADR-205](0205-sim-loops-two-snapshots.md) | The simulator's no-loops counts a loop only if two snapshots in a row show it | Accepted | 2026-12-31 |
| [ADR-206](0206-skein-runtime-supervision-unwinding-current-thread.md) | skein-runtime: supervised tasks that end the daemon, unwinding release builds, one `current_thread` runtime, sd-notify and tracing-journald | Accepted | 2026-12-31 |
| [ADR-207](0207-timed-out-request-retried-like-one-closed-before-its-reply.md) | A timed-out request is retried like one closed before its reply | Accepted | 2026-12-31 |
| [ADR-208](0208-command-bound-measured-first.md) | radiod's command bound is measured first, before radiod's shell runs a command | Accepted | 2026-12-31 |
| [ADR-209](0209-radiod-wpa-supplicant-files.md) | radiod's wpa_supplicant files: configurations in `/run/skein/radiod`, a shared control directory kept, `scan_freq`, a 16-byte `id_str` | Accepted | 2026-12-31 |
| [ADR-210](0210-radio-core-ipv6-coverage-class-mesh-nolearn.md) | skein-radio-core plans IPv6 off, the coverage class and `mesh_nolearn` as actions of their own | Accepted | 2026-12-31 |
| [ADR-211](0211-quirk-modules-closed-enum-of-descriptors.md) | Quirk modules are a closed enum of const descriptors; a TX power path the plan does not give starts no band | Accepted | 2026-12-31 |
| [ADR-212](0212-skein-netlink-lists-strum.md) | skein-netlink's dependency list gains `strum`, so `NetlinkSocket` derives `VariantArray` in every build | Accepted | 2027-01-01 |
| [ADR-213](0213-gray-zone.md) | gray-zone: the diamond's link gray for five minutes, on two bands and on one; a gray link is a route-switch cause | Accepted | 2027-01-01 |
| [ADR-214](0214-http-entity-tags-typed-with-headers.md) | HTTP entity tags are typed values of hyperium's `headers` crate | Accepted | 2027-01-01 |
| [ADR-215](0215-daemon-http-body-limit.md) | The daemons' HTTP bodies are capped at 2 MiB, one `BODY_LIMIT` for both ends | Accepted | 2027-01-01 |
| [ADR-216](0216-error-kinds-are-enums.md) | Error kinds are enums with a text form | Accepted | 2027-01-01 |
| [ADR-217](0217-no-interface-created-on-an-unread-link.md) | skein-radio-core creates no interface while the band's link is unread | Accepted | 2027-01-01 |
| [ADR-218](0218-daemons-log-level-from-rust-log.md) | The daemons log at INFO unless `RUST_LOG` says otherwise | Accepted | 2027-01-01 |
| [ADR-219](0219-tokio-util-join-map.md) | tokio-util's `join-map` feature: the supervisor keeps task names in a `JoinMap` | Accepted | 2027-01-01 |
| [ADR-220](0220-defaults-toml-fixture-in-skein-settings.md) | The `defaults.toml` fixture moves to skein-settings | Accepted | 2027-01-01 |
| [ADR-221](0221-nix-review.md) | Nix review: one package scope per configuration, four repository checks dropped, a reorganised `nix/`, eval tests on nix-unit, a generated options reference | Accepted | 2027-01-01 |
| [ADR-222](0222-skein-http-strong-etag-and-precondition.md) | `skein-http`: one `StrongETag` and one `Precondition` for the daemons' conditional requests | Accepted | 2027-01-01 |
| [ADR-223](0223-sim-memory-and-boot-times.md) | A run's memory and boot times: each container's cgroup and simhost's memory each second, the boots in `run.toml`; the experiment `sim-scale` | Accepted | 2027-01-01 |
| [ADR-223](0223-bound-from-the-longest-command.md) | radiod's command bound comes from the longest measured command: the job and the client's reads after it | Accepted | 2027-01-01 |
| [ADR-224](0224-passphrase-file-read-into-a-fixed-buffer.md) | The passphrase file is read into a fixed buffer, no further than one byte past the longest file | Accepted | 2027-01-01 |
| [ADR-225](0225-unread-link-waits-only-for-the-interface.md) | An unread link holds back only the interface's actions; a lower TX power stops a running band | Accepted | 2027-01-01 |
| [ADR-226](0226-tx-level-kept-across-radiod-restarts.md) | radiod's shell keeps an upper bound of each band's TX level across radiod's restarts; an adopted band takes the higher of it and radiod's own level, or is stopped where it cannot know | Accepted | 2027-01-01 |
| [ADR-227](0227-failed-tx-power-set-bounds-the-record.md) | A TX power set that does not report done leaves the record a bound at the higher level, or an estimated level unknown | Accepted | 2027-01-01 |
| [ADR-229](0229-rust-log-adds-to-an-info-floor.md) | `RUST_LOG`'s directives add to an INFO floor | Accepted | 2027-01-01 |
