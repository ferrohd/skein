# ADR-100 A temporary static mesh on sim nodes, from each node's own configuration **[Amended by ADR-180: the static mesh disables IPv6 on the interfaces it brings up (S2.24)]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** — (settles what ADR-086 item 1 left to S2.03); 04 §4.1; 07 §6.3; 08 §2.1, §4; 12 §5
  (S2.03, S2.04, S3.04)
- **Issue / PR:** #29 (S2.03)

## Decision
Owner decisions while planning S2.03.
1. **A temporary static mesh on the sim platform,** until `skein-radiod` configures the node (S3.04 wpa_supplicant,
   S3.07 batman-adv, S3.08 the bridge), which removes it.
   - **`skein-static-mesh`,** a temporary crate, reads the node's configuration with the node's own checks
     (`skein_common::config::load`). For each band that may run, it writes the band's wpa_supplicant configuration
     (04 §4.1, values from the profile) and finds the band's radio by its permanent address (ADR-093). It writes
     `static-mesh.env` with the radios, the 04 §9 MACs, the MTU (1560, 04 §4.3) and the bridge's `10.73.N.1/16` from
     `skein_common::identity` (ADR-086).
   - **The setup** (`platform/sim-static-mesh.nix`) applies it with `iw` and `ip`:
     - a mesh point named after each running band, on its radio;
     - `bat0` (B.A.T.M.A.N. V) with `mesh24` first. batman makes the first *active* hard interface primary (04 §5),
       so `mesh24` goes up as it joins `bat0`, before wpa_supplicant brings up `mesh5`;
     - `br0` = `bat0` + `usb0`.

     A node where no band runs sets up nothing. The node's namespace outlives a container that reboots, so the setup
     first removes what an earlier boot made.
   - **One wpa_supplicant per running band** joins the mesh; `mesh_nolearn` is set once the band has joined (04 §4.1),
     by a unit of its own, so the boot doesn't wait for `mesh5`'s CAC.
   - **Left to radiod:** batman options beyond the algorithm (S3.07), TX power and distance (S3.02), radar moves
     (S3.06), snooping and multicast entries (S3.08), filters (S3.09), DHCP (S3.11).
2. **Both bands, as the node's checks decide:** `mesh24` on every provisioned node, and `mesh5` on `ground` nodes on
   the first pair of the mesh's `chan-seq-v1` order, after its 60-s CAC.
3. **The mesh ID and the passphrase are written in hex** (unquoted, which wpa_supplicant reads as hex). A quoted
   passphrase holding both `"` and `#` breaks: wpa_supplicant's comment stripping pairs the quotes. Every printable
   passphrase works this way (ADR-077); radiod's renderer (S3.04) keeps it.
4. **The band plans of `skein-common` carry what the profile sets for the link** (`LinkProfile`: regdomain, security,
   802.11s settings), so the configuration takes every value from the node's own checks.
5. **The VM test `mesh-3`** (S2.04's, now S2.03's) checks the result:
   - **topology:** until S2.08 sets links before boot, every link is at wmediumd's default SNR, so the test cuts link
     1–7 on both bands over the wserver socket (-10 dB);
   - **EUDs:** they get static addresses from their nodes' pools (04 §9) until DHCP (S3.11).

## Why
- **The field's own path:** each node derives its mesh from its `node.toml` and passphrase, as hardware will (ADR-090).
  The values come from where they are defined (the profile, the address plan, `chan-seq-v1`), not from a Nix copy
  (ADR-086).
- **Little to throw away:** the renderer is the part radiod needs, on the same plans. Applying it with `iw` and `ip`
  stays in a shell script, since S3.02 and S3.07 do it properly over netlink.
- **Both bands:** 08 §4's `mesh-3` checks formation on both, and `mesh5`'s CAC and pair come from the same checks.
- **`mesh24` up as it joins `bat0`:** with both interfaces joined while down, whichever wpa_supplicant brought up
  first became primary. In 4 of 5 runs of `mesh-3` some node was known by its `mesh5` address; with the fix, 10 of 10
  runs passed (2026-12-20).

## Rejected alternatives
- **A `skeinctl` subcommand printing the node's values, with the configurations from a Nix template filled in by
  shell:** the shell would handle the passphrase file and its rules (ADR-077) itself.
- **skein-sim writing each node's mesh configuration:** the simulator would configure the node, not the node itself.
- **systemd-networkd for `bat0` and `br0`:** more to set up in a container without udev, for a temporary setup.
- **A quoted passphrase:** see item 3.
- **`mesh24` only:** faster, but `mesh-3` checks both bands.
- **Multi-hop left to S2.08:** S2.03's acceptance needs it, and a test-side cut costs one wserver request.

## Consequences
- **Code:** the crate `skein-static-mesh` (temporary); `skein-common`: `LinkProfile` in both band plans, and
  `Channel24::centre`.
- **Nix:** `platform/sim-static-mesh.nix` (`skein.staticMesh.{enable,package}`), and `skein.wpaSupplicant.package`
  (ADR-085 item 7's first wpa_supplicant consumer).
- **Tests:**
  - **unit:** the configurations (both bands, an open profile), the setup values, the radios, whole runs;
  - **VM `mesh-3`:** formation on both bands with `mesh24` primary, the bridge and its addresses, `mesh_nolearn`, a
    two-hop path and EUD to EUD ping, a node that reboots joining again.
- **12:** S2.04 is closed by S2.03, and its radiod and `fast_repair` checks move to S3.04 and S5; S3.04, S3.07 and
  S3.08 remove the static mesh.
- **Docs:** 04 §4.1 (hex), 07 §6.3, 08 §2.1 and §4.
