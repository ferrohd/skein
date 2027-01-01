# ADR-224 The passphrase file is read into a fixed buffer, no further than one byte past the longest file

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-115 items 1, 2, 3 and 6 (the passphrase file's buffer: item 1, `FileContent` is
  marked `ZeroizeOnDrop` and its field's `Zeroizing` is its `Drop`, not one of its own; item 2, its type; item 3, how
  it is sized; item 6, the copy `fs::read` made)
- **Issue / PR:** #874, PR #926 (the split-crates audit's G6)

## Decision
Owner decisions of 2027-01-01 (`risk:high`): the strict audit's five `risk:high` issues approved, and on PR #926
`PassphraseError::TooLong` approved over `WrongLength`.
1. **A fixed buffer on the heap, filled once:** `skein_passphrase::read` opens the file and reads it into
   `FileContent`, whose buffer is a `Box<Zeroizing<[u8; 66]>>`: zeroed and full-size before the read fills it, so it
   never grows, and wiped in place by `Zeroizing` when the content is dropped. `FileContent` has no `Clone` or
   `Display` and a redacted `Debug`; it is marked `ZeroizeOnDrop`, and its field's `Zeroizing` is its `Drop`, where
   ADR-115 item 1 has each secret type implement its own. The read stops at the file's end or at 66 bytes, whichever
   comes first, retries `EINTR`, and reads nothing past 66 bytes. 66 is one byte more than the longest passphrase
   file: 63 characters (ADR-076) and the `\r\n` ADR-077 strips. This replaces item 2's `Zeroizing<Vec<u8>>` and item
   3's "`fs::read` sizes the passphrase file's buffer from the file".
2. **A content over 65 bytes is `PassphraseError::TooLong`,** refused before its bytes are looked at. The contents
   accepted and the passphrase made of them are those of ADR-076 and ADR-077, as before; only the reason for a content
   over 65 bytes changes, from `WrongLength(n)` or `NotPrintableAscii` by its bytes. The verdict stays
   `not-provisioned` with `MissingItem::Passphrase`; no label, kind, API body or log changes. A file gives what its
   whole content gives, so the read's bound cannot be seen (a property test pins it).
3. **Item 6:** `fs::read`'s 32-byte stack probe no longer applies to the passphrase file, which `read(2)` writes
   straight into the heap buffer. The rest of item 6 stands.

## Why
- **`fs::read` has no upper bound:** a corrupt or huge file was read whole into memory, and that its buffer never grew
  rested on std's size hint and `read_to_end`'s internals, not on code of ours.
- **The bound must not change a result:** a count of the bytes read, or a byte among the first 66 that decides, would
  make the reason depend on where the read stopped. `TooLong` decides on the length alone, which every file past the
  bound has.
- **On the heap:** `read` returns the content, so it moves; ADR-115 item 4 keeps a secret that moves on the heap.
- **`Zeroizing` inside the `Box`:** zeroize wipes an array (`[Z; N]`) and a boxed slice, not a boxed array, so the
  wrapper sits around the array, and no `Drop` of ours repeats what `Zeroizing`'s does (AGENTS.md *Secrets*).

## Rejected alternatives
- **`WrongLength(bytes read)`:** the reason would depend on where the read stopped: `WrongLength(66)` for 1 MiB of
  `a`, `WrongLength(64)` for 64 characters, `\r\n` and anything after them, `NotPrintableAscii` for a bad byte among the
  first 66. A later change of the bound would change them, and "has 66" names a length the file does not have.
- **The issue's inline `Zeroizing<[u8; 66]>`:** `read` returns it by value, so it moves and leaves copies (ADR-115
  items 4 and 6).
- **`Read::take(66)` into a `Vec::with_capacity(66)` with `read_to_end`:** rests on `read_to_end`'s exact-fit probe, a
  32-byte stack buffer, and on its growth policy.
- **`arrayvec::ArrayVec`:** it cannot be filled from `Read` without a temporary on the stack or an `unsafe` `set_len`.
- **Reading the rest to count it:** unbounded time for a count nothing shows (`MissingItemKind` drops the problem).
- **A runtime proof of the wipe by a test allocator in its own test binary:** a `#[global_allocator]` that checks all
  66 bytes in `dealloc`, before any allocator touches them, would hold under every allocator, but `GlobalAlloc` is an
  `unsafe` trait, which AGENTS.md allows only in FFI wrappers. The compile-time pin proves the decision, and zeroize's
  guarantee the wipe.

## Consequences
- skein-passphrase: `FileContent`, `read` returning it, `PassphraseError::TooLong`; its `AGENTS.md`. skein-config:
  `load` passes `FileContent::as_bytes` to `assess`.
- Tests (PR #926): the boundaries of length and bytes; a property test of ADR-076/077's rule; a property test that a
  file gives what its whole content gives; the read's bound; `load` with a file of a mebibyte.
- The wipe's proof is a compile-time pin that the buffer is a `Zeroizing` in its heap block, which stops building
  (E0308) without it; zeroize's guarantee (ADR-115 item 5) does the rest. A runtime test reading the freed block
  (through `/proc/self/mem`) was rejected: it depends on the allocator's layout and passes falsely under one that
  clears freed memory, such as graphene-hardened malloc, which NixOS can preload.
- ADR-115 marked.
