# ADR-086 Node identity values live in `skein-common`; `skein-radiod` sets the hostname

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends ADR-079 (hostname consequence) and ADR-085 item 5 (three rows of its table);
  03 §8, 07 §4/§7.6, 12 §5 (S1.14, S1.21, S2.03; new task S3.01b)
- **Issue / PR:** #169, #170

## Decision
Owner decisions on #169 and #170.
1. **The address plan is defined in Rust only.** `MESH_SUBNET` (`10.73.0.0/16`, ADR-022) and `SERVICE_IP`
   (`10.73.255.254`, ADR-065) in `skein_common::identity` (ADR-079) are the only definitions; `skein-radiod` applies
   them (`br0` address S3.08, anycast service IP S3.12). The NixOS options `skein.network.subnet` and
   `skein.network.serviceIp` are removed. Nix code that needs these values gets them from Rust, never from a copy: the
   first case, S2.03's temporary static mesh, picks the mechanism in its issue (e.g. `skeinctl` printing a node's
   addresses).
2. **The hostname is `skein-<N>`, set by `skein-radiod`.**
   - The prefix is the constant `HOSTNAME_PREFIX = "skein"` in `skein_common::identity`, with `NodeId::hostname()`.
     The NixOS option `skein.node.hostnamePrefix` is removed.
   - `skein-radiod` sets the **transient** hostname (the root is read-only, so `/etc/hostname` is never written): at
     config load, and again when the node ID changes. A node without a node ID (first boot, after a factory reset)
     is `skein`, the prefix alone, also set by `skein-radiod`, so no Nix code carries the prefix. Before
     `skein-radiod` starts, the hostname is the system's fallback.
   - Gossip `NodeAnnounce` keeps reporting the system hostname (04 §14).
   - New task **S3.01b**, after the `skein-radiod` skeleton (S3.01).
3. **ADR-085 item 5's table:** `node.hostnamePrefix`, `network.subnet` and `network.serviceIp` are removed (S1.21)
   instead of warning.

## Why
- **One definition per value.** `skein-common` already derives the node addresses, the MACs and the DHCP pools from
  `MESH_SUBNET` and `SERVICE_IP` (ADR-079). A Nix option with another value would silently disagree with the node,
  and nodes with different subnets could not form one mesh anyway. The address plan is fixed by ADR-022 and ADR-065.
- **The hostname needs the node ID, which only the runtime knows** (`node.toml` or the image's
  `settings.node.id`, ADR-079), so Nix cannot set it at build time. `skein-radiod` loads the configuration and owns
  the node's network identity. A configurable prefix had no use in the plan; one constant next to the address plan
  keeps every identity value in one place.

## Rejected alternatives
- **Keeping the options and asserting they equal the plan values:** two names for one fixed value.
- **Options that reach the runtime** (a `[network]` section in `defaults.toml`): every rule derived from the address
  plan would have to hold for any subnet, for no use.
- **A configurable prefix passed to the runtime** (image-only key in `defaults.toml`): a setting nobody needs.
- **A oneshot unit or the dashboard setting the hostname:** a second component that reads the configuration and
  follows node ID changes; `skein-radiod` already does both.
- **A static hostname written to `/etc/hostname`:** the root is read-only (07 §5).

## Consequences
- 07 §4 (options), §7.6 (`skein-radiod` writes the hostname), 03 §8; ADR-079 and ADR-085 marked.
- 12 §5: S1.21 also removes the three options; new task S3.01b; S2.03 takes the addresses from Rust. The issues
  #169 and #170 are closed with this ADR; #178 (S1.21) and #29 (S2.03) are synced after merge.
- 12 §5 S1.14: its row no longer says VM test scripts stay inline (they moved to `.py` files in #183).
