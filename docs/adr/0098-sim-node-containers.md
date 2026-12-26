# ADR-098 Sim node containers: NixOS's template in the node's namespace, booted together, a passphrase per run **[Amended by ADR-108: item 9; ADR-119: item 7, a preview without the passphrase; ADR-158: item 4, the teardown detaches every node, then releases the radios at once]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-090 (how skein-sim runs the containers, and the DHCP it left to S2.02/S2.03);
  08 §2.1; 07 §6.3; 12 §5 (S2.02c, S2.15)
- **Issue / PR:** #220 (S2.02c)

## Decision
Owner decisions while planning S2.02c (passphrase, randomness, node system, containers that stop), and what the
implementation found (private network, journal, immutable flag).
1. **One container per node:** `container@skein-<N>`, an instance of NixOS's container template
   (`nixos-containers.nix`), named like the node's namespace. Its configuration
   `/etc/nixos-containers/skein-<N>.conf` sets:
   - `SYSTEM_PATH`: the node system (item 6);
   - `PRIVATE_NETWORK=1` with `NETWORK_NAMESPACE_PATH=/run/netns/skein-<N>`: the container joins the node's
     namespace as a private-network container, so nspawn mounts sysfs inside that namespace, leaves `/proc/sys/net`
     writable, and keeps `CAP_NET_ADMIN`;
   - `EXTRA_NSPAWN_FLAGS=--link-journal=no`: the node's journal stays in its root; `journalctl -M skein-<N>` reads it
     during a run.
2. **A fresh root per run,** `/var/lib/nixos-containers/skein-<N>`, holding the node's files (ADR-076):
   - `/persist/skein/node.toml` (mode 0644): the node's settings from the scenario (ADR-091);
   - `/persist/skein/mesh-passphrase` (mode 0600, root): the run's passphrase, without a newline.

   A root that already exists fails the start. The root outlives a reboot of the container within the run (S2.09)
   and goes with the teardown.
3. **The containers boot together,** once every node's namespaces, radios and EUD link exist (ADR-090). Every
   container is started at once over D-Bus (ADR-097), and the setup waits for each to finish booting (the template is
   `Type=notify`). The first that fails ends the setup; the rollback removes every container.
4. **Teardown** removes the containers first, all at once, then the radios, the namespaces and the medium (ADR-096):
   - **Stop:** each container's stop job, waited for;
   - **Files, once it stopped:** its root, then the profile and GC root directories the template's start script
     makes, then its configuration. NixOS makes every system's `/var/empty` immutable, so the root's flag is cleared
     first, as `nixos-container destroy` does. A container that does not stop keeps its files.
   - **Leftovers:** the configuration is written first and removed last, so it marks every container whose files may
     exist. The next run and `skein-sim clean` remove those containers first.
5. **The run's mesh passphrase** (ADR-091):
   - **Form:** 32 characters from A–Z, a–z and 0–9, about 190 bits;
   - **Randomness:** the OS's random source through the `getrandom` crate, with rejection sampling so every
     character is equally likely;
   - **Handling:** one per run, the same on every node, held as `Passphrase` (redacted `Debug`, no `Display`), never
     logged.
6. **The node system:**
   - **Options:** `skein.simhost.nodeSystem` (linked at `/etc/skein-sim/node-system`) and `skein.simhost.package`
     (skein-sim on the path). The flake sets both for `nixosConfigurations.simhost`; the VM test sets them too.
   - **Per run:** skein-sim resolves the link once, so every node of a run boots the same store path. The system is
     in simhost's closure, so no garbage collection takes it during a run. Without it, `skein-sim run` refuses to
     start.
7. **Node checks first.** Before it touches simhost, `skein-sim run` runs each node's own checks (05 §4) with the
   node system's `/etc/skein`, as `skein-sim check --node-config` does, and logs what each band would do. A node
   that cannot read its configuration ends the run. The checks take `Run::assess`'s stand-in passphrase, since the
   run's is valid by its type.
8. **`sim-node` has no DHCP client** (`networking.useDHCP = mkDefault false` in the sim platform). A gateway's WAN
   gets its own configuration (S6).
9. **Containers that stop during a run** are not watched: that is S2.09's `node_down`, `crash` and `reboot`. The
   template restarts a container that fails.

## Why
- **The template:** NixOS's own unit for a container started from a system path (ADR-090) brings readiness, machined
  registration and a clean stop. Its layout keeps `nixos-container run`, `machinectl` and `journalctl -M` working.
- **Private network:** measured in the VM test `sim-testbed`. With `--network-namespace-path` alone, the containers
  saw simhost's sysfs, with none of their radios, because nspawn mounts sysfs before it joins the namespace. They also
  lacked `CAP_NET_ADMIN`, which the node needs to configure its interfaces (S2.03). Only private networking changes
  both (`nspawn.c`). systemd's own tests run the two options together (`TEST-13-NSPAWN`), although the man page says
  they cannot be combined.
- **Booting together:** a run waits for its slowest node, not for the sum of all. Measured in the VM test
  (2026-12-20, one vCPU): three nodes up, containers booted, in 6.3 s.
- **Fresh roots:** every run starts from fresh nodes as from fresh radios (ADR-090).
- **The passphrase:** letters and digits need no quoting in the wpa_supplicant configuration, a shell or a log, and
  32 of them are far beyond any search. `getrandom` is the standard crate for the OS's random source (the
  `getrandom(2)` system call). ADR-081 item 4 asks for this ADR, since it makes a secret.
- **No journal link:** with `try-guest`, nspawn links each container's journal into simhost's `/var/log/journal`
  under a machine ID made at each boot, and that link would outlive the root.
- **Checks first:** an unreadable configuration would boot nodes whose bands all stay down. The same checks the node
  runs find it before anything is built.

## Rejected alternatives
- **`nixos-container create` and `destroy`:** `create` gives every container a veth with addresses of its own, not
  the node's namespace; `destroy` is a Perl script run as a subprocess, with exit codes instead of job results.
- **`SYSTEMD_NSPAWN_API_VFS_WRITABLE=network`:** it also mounts sysfs inside the namespace, but systemd makes no
  stability promise for it (`docs/ENVIRONMENT.md`), and it leaves the container without `CAP_NET_ADMIN`.
- **Ephemeral containers (`--ephemeral`):** a reboot (S2.09) would lose what the node wrote to `/persist`.
- **One container after the other:** a run of 50 nodes would wait for 50 boots in a row.
- **63 printable ASCII characters:** quotes, backslashes and spaces would need escaping in every consumer.
- **`/dev/urandom` read with `std`:** own code where the standard crate does the job.

## Consequences
- **Code:**
  - `skein_sim::testbed`: the `Containers` port and its `NodeContainers` adapter, `NodeSystem`, the passphrase,
    `session::prepare`; the plan carries each node's `node.toml`, the node system and the passphrase;
  - `skein-common`: `Assessment::into_config`, and `Passphrase::expose_secret` names the simulator's files.
- **Crates (ADR-081):** `getrandom` 0.4 (the passphrase), `rustix` 1.1 (`fs`: the immutable flag) and `tempfile` 3
  (tests of the files), all three already in `Cargo.lock` through `tempfile` and `proptest`.
- **Nix:** the two simhost options and the flake's simhost host; the sim platform without DHCP.
- **Tests:**
  - **unit:** the configuration and the files, the passphrase, the plan, the lifecycle with containers (every
    failing step undone, leftovers), `session::prepare`;
  - **VM `sim-testbed`:** each container sees exactly its two radios and its EUD port, with `CAP_NET_ADMIN` and
    writable network sysctls; its `node.toml`; the passphrase (the same on every node, mode 0600, new each run,
    never logged); nothing left after a run (units, machines, files, journal links); a killed run's containers
    removed by the next run and by `skein-sim clean`.
- **12:** S2.15 measures container boots at scale against the template's start timeout (1 minute, fixed for
  containers not declared in Nix).
- **Docs:** 08 §2.1, 07 §6.3; ADR-090 marked.
