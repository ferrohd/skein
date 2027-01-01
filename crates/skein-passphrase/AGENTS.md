# skein-passphrase

The mesh passphrase (ADR-076 item 3, ADR-115, ADR-190 item 4): its file's path, its read into a buffer that is wiped
when dropped, its validation into a `Passphrase`, and why a node has none (`PassphraseProblem`).

- **Not here:** no Skein crate, no serde, no async runtime, no clock. Nothing that writes the passphrase or derives a
  key from it: the validator, gossipd and the simulator use it in their own crates.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `thiserror`,
  `zeroize`.
- **Secrecy:** `Passphrase` and `FileContent` have no `Display` or `Serialize`, a redacted `Debug`, are not `Clone` (a
  `compile_fail` doc test and a const assertion pin each) and wipe their bytes when dropped; every buffer that holds
  the text is sized before it is filled, so it never grows and leaves no copy behind (ADR-115). `Redacted` is what
  other crates' `Debug` shows in its place.
- **Bounded read (ADR-224):** `read` reads the file into `FileContent`'s fixed buffer on the heap, a
  `Box<Zeroizing<[u8; 66]>>`, no further than one byte past the longest passphrase file (63 characters and `\r\n`), so
  a corrupt or huge file costs no more memory than a passphrase; `Passphrase::from_file_content` refuses such a content
  as `TooLong` before looking at its bytes, so a file gives what its whole content gives.
- **Who links it:** only radiod, gossipd and the simulator read the passphrase (07 §6.3); every API client
  may contain it through skein-api (ADR-198).
