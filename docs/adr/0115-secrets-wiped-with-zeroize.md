# ADR-115 Secrets are wiped with `zeroize` **[Amended by ADR-224: items 1, 2, 3 and 6, the passphrase file read into a fixed buffer, no further than one byte past the longest file]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** — (adds to `AGENTS.md`'s *Secrets*; ADR-098 item 5 and ADR-113 item 2 keep their redaction)
- **Issue / PR:** #298 (Rust review of 2026-12-24)

## Decision
Owner decisions (2026-12-24) after the Rust review of 2026-12-24.
1. **`zeroize` 1.9 wipes secrets when they are dropped,** and `secrecy` is not added. The root
   `[workspace.dependencies]` entry has `default-features = false, features = ["alloc"]` (`String`, `Vec`); no
   `derive`: each secret type implements `Drop` itself and is marked `ZeroizeOnDrop`.
2. **What is wiped:**
   - `skein_common::config::Passphrase`: its text, when it is dropped; and the buffer `config::load` reads the
     passphrase file into (`Zeroizing<Vec<u8>>`).
   - skein-sim's run passphrase (ADR-098): the random bytes and the text `testbed::passphrase::generate` makes them
     into (`Zeroizing`).
   - skein-sim's `airtime::ccmp::TemporalKey` (ADR-113): its 16 bytes, when it is dropped; the debugfs `key` text it
     is parsed from (`Zeroizing<String>`); and, through aes's and ctr's `zeroize` features, the AES-128 key schedule,
     the counter and the keystream buffer when the cipher is dropped.
   - skein-static-mesh (ADR-100): each rendered `wpa_supplicant` configuration, which holds the passphrase in hex
     (`Zeroizing<String>`). The files themselves are out of scope, as all secrets on disk (`/persist`).
3. **A secret is copied no more than needed:**
   - **`Passphrase` is not `Clone`.** It is held once: `MeshCredentials` holds it in an `Arc` that `Provisioned`,
     both bands' plans and every clone of a `NodeConfig` share, and its text is wiped when the last of them is
     dropped. skein-sim's `Plan` holds the run's in an `Arc` that each container's write task (`ContainerFiles`)
     shares, where it took a copy per node.
   - **`TemporalKey` keeps its bytes on the heap** (`Box<[u8; 16]>`), so moving a key, or a `Vec` of keys that grows,
     copies a pointer, not the key. It is `Clone` and `PartialEq` in tests only, where a fake hands out a radio's keys
     at each read as debugfs does, and tests compare them (`Eq` too).
   - **Buffers that hold a secret are sized before they are filled and never grow:** a `Vec` or `String` that grows
     frees its old buffer unwiped. `Passphrase::from_file_content` fills a string of the content's length; the debugfs
     key text is read into a buffer of its 33 bytes (32 hex digits and a newline, `key_key_read`); skein-static-mesh
     measures a configuration, then renders it into a buffer of that size; `fs::read` sizes the passphrase file's
     buffer from the file.
4. **A new secret type** (e.g. the gossip HMAC key, 07 §7.5) follows the same rules (`AGENTS.md`, *Secrets*): no
   `Display` or `Serialize`, a redacted `Debug`, wiped on drop, not `Clone`, shared by reference or `Arc`, on the heap
   if it moves or sits in a collection, and its buffers sized before they are filled.
5. **What this guarantees:** the zeros are written. The compiler drops stores to memory that is freed next (dead-store
   elimination); zeroize prevents it with volatile writes, or on x86_64 and aarch64 with a fill followed by an `asm!`
   optimisation barrier (its documentation, "What guarantees does this crate provide?"). So every buffer a secret type
   or a `Zeroizing` owns holds zeros before it is freed or leaves scope.
6. **What it does not guarantee:** copies outside those buffers. Registers and stack spills; copies that moves of
   inline data make (the `Ctr128BE` value that `ccmp::decrypt` makes may be moved); buffers inside `std` and
   `core` (`fs::read` reads a file under 32 bytes through a 32-byte stack probe first, `core::fmt` writes each byte's
   hex digits on the stack); copies the kernel holds (page cache, the files, debugfs), swap and core dumps; and
   microarchitectural side channels, which zeroize names as out of its scope. It narrows what a later disclosure of
   the process's memory (a core dump, a read of freed memory) finds; it does not protect a secret while it is in use.
7. **Not secrets:** `MachineId` and `SocUid` (ADR-079) keep their derived `Debug`. They identify a board, and
   `node-id-v1` only suggests a node ID from them; they protect nothing.

## Why
- **Redaction was all `AGENTS.md` asked:** a dropped `String` leaves its bytes in freed memory until it is reused. The
  passphrase was cloned from `Provisioned` into both plans of every assessment (`checks::band_verdict`), and skein-sim
  cloned the run's into each container's write task, one copy per node; the CCMP keys and their debugfs text were
  never wiped.
- **Not own code:** zeros written by hand are removed as dead stores. Volatile writes and an optimisation barrier are
  subtle to get right and need `unsafe`, which `AGENTS.md` allows only in FFI wrappers. zeroize is the crate the
  RustCrypto ciphers use for exactly this.
- **Vetting** (ADR-081 item 2):
  - **Fit:** `Zeroize` for `String`, `Vec<u8>` (their spare capacity too) and `[u8; N]`, `Zeroizing<T>` for buffers,
    and the `ZeroizeOnDrop` marker: the whole job. Tried against our cases: the passphrase and the key are empty or
    zero after the wipe their `Drop` runs; the buffers keep the capacity they were made with (the passphrase, the
    debugfs key text, both bands' configurations); both plans and a cloned configuration hold the same passphrase;
    the fixtures, the golden vectors, the CCMP reference frames and the recorded run's keys pass unchanged.
  - **Guarantees:** items 5 and 6, from its documentation; its API is semver 1.x.
  - **Our rules:** its types stay where the secrets are (the `Drop` impls, `Zeroizing` inside functions and private
    fields), none in a public signature; `no_std`, synchronous; builds for both targets; `alloc` only.
  - **Health:** `cargo deny check` passes (Apache-2.0 OR MIT). Maintained by the RustCrypto project (RustCrypto/utils;
    1.9.2 of 2026-11-17, published from that repository by trusted publishing), and an optional dependency of the
    RustCrypto crates in our lock file (`aes`, `cipher`, `block-buffer`, `hybrid-array`). About 550 lines; its
    `unsafe` is the volatile writes, the `asm!` barrier and `String::as_mut_vec`, what its job needs. Its minimum
    Rust is 1.85, below the pinned 1.100 (ADR-074).
  - **Cost:** one crate in `Cargo.lock`, with no dependencies of its own (`cargo tree -p zeroize`). aes's and ctr's
    `zeroize` features add none.

## Rejected alternatives
- **`secrecy`** (owner decision): `SecretString` and `SecretBox` give `expose_secret` and a redacted `Debug`, which
  `Passphrase` and `TemporalKey` already have; the wiping is zeroize's either way, and its types would sit in our
  fields or wrap ours for nothing more.
- **Own code:** see *Why*.
- **`Passphrase: Clone` with every copy wiped:** a heap copy per plan and per container to wipe; sharing leaves one.
- **Plans that borrow the passphrase from `NodeConfig`:** a lifetime on every plan and a configuration that refers to
  itself. An `Arc` is one allocation and leaves the plans' API as it was; `Rc` would not reach radiod's tasks
  (`Send`).
- **`TemporalKey` inline, as before:** every move and every growth of a list of keys leaves a copy behind.
- **Locking secrets in memory or keeping them out of core dumps** (`mlock`, `MADV_DONTDUMP`, `memfd_secret`): system
  calls and `unsafe` for a threat this issue does not address; decided when one is named.
- **Redacting `MachineId` and `SocUid`:** item 7.

## Consequences
- **Code:** `skein-common` (`Passphrase`, `MeshCredentials`, `Provisioned`, `config::load`); skein-sim (`passphrase`,
  `plan`, `containers`, `airtime::ccmp`, `airtime::keys`; aes's and ctr's `zeroize` features); skein-static-mesh
  (`WpaConfig::render`). Tests: the wipes, the capacities, the shared passphrase, `Passphrase` not `Clone` (a constant
  that does not compile if it is, and a `compile_fail` doc test, whose error code stable rustdoc does not check, #328).
- **`MeshCredentials::passphrase` and skein-sim's `NodeContainer::passphrase` are no longer `const fn`** (they go
  through the `Arc`); their signatures are unchanged.
- **Nix:** `zeroize` in `skein-common`'s list of `checks.crate-deps` (`nix/rust.nix`).
- **Docs:** `AGENTS.md` (*Secrets*); 07 §6.2.
- **Follow-up for radiod (S3.01, desired-state model and reconcile loop):** a plan has no `Eq`, since `Passphrase`
  has none, so comparing the old and the new plan (05 §5.3: a mounting change tears down or creates `mesh5` only, and
  `mesh24` keeps running) is designed there, and must still see a passphrase that changed.
