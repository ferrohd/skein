# ADR-224 The passphrase file is read into a fixed buffer of 66 bytes, no further

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-115 items 3 and 6 (how the passphrase file's buffer is sized, and the copy
  `fs::read` made)
- **Issue / PR:** #874, PR #926 (the split-crates audit's G6)

## Decision
Owner decision of 2027-01-01 (strict audit, approve all five; `TooLong` approved on PR #926).
1. **The passphrase file is read into a buffer of a fixed size, on the heap:** `skein_passphrase::read` opens the file
   and reads it into `FileContent`, a `Box<[u8; 66]>` that is whole before the read fills it and wiped when it is
   dropped. The read stops at the file's end or at 66 bytes, whichever comes first, and reads nothing past them.
   66 is one byte more than the longest passphrase file, 63 characters (ADR-076) and the `\r\n` that
   `Passphrase::from_file_content` strips (ADR-077). This replaces ADR-115 item 3's "`fs::read` sizes the passphrase
   file's buffer from the file".
2. **A content longer than the longest passphrase file is refused on its length alone:** `from_file_content` refuses
   more than 65 bytes as `PassphraseError::TooLong`, before it looks at the bytes, as a read cut at its bound cannot
   count them. It is the same `MissingItem::Passphrase` as any invalid passphrase, so the band verdict
   (`not-provisioned`), the labels and the API bodies stay as they were; only the error inside
   `PassphraseProblem::Invalid` of a content over 65 bytes changes, from `WrongLength(n)` or `NotPrintableAscii` by its
   bytes. Contents up to 65 bytes give what they gave before.
3. **ADR-115 item 6's `fs::read` copy is gone:** the read goes into `FileContent`'s buffer alone, with no stack probe of
   its own. The kernel's copies (page cache, the file) stay as item 6 says.

## Why
- **`fs::read` has no upper bound:** a corrupt or huge file was read whole into memory, and that its buffer never grew
  rested on std's size hint and `read_to_end`'s internals, not on our code.
- **A count the read cannot know is not reported:** `WrongLength(66)` for a file of a mebibyte would name a length the
  file does not have.
- **On the heap:** `read` returns the content, so it moves; ADR-115 item 4 keeps a secret that moves on the heap.

## Rejected alternatives
- **`Read::take(66)` into a `Vec::with_capacity(66)` with `read_to_end`:** the bound holds, but whether the `Vec`
  grows, or probes on the stack first, is again `read_to_end`'s internals.
- **An inline `[u8; 66]`:** each move of the content copies the bytes and leaves the old copy unwiped (ADR-115 items 4
  and 6).
- **`WrongLength` with the bytes read as its count:** a length the file does not have, item 2's reason.
- **Reading the rest to count it:** unbounded time for a count nothing shows (`MissingItemKind` drops the problem).

## Consequences
- skein-passphrase: `FileContent`, `read` returning it, `PassphraseError::TooLong`; its `AGENTS.md`. skein-config:
  `load` passes `FileContent::as_bytes` to `assess`.
- Tests: the boundaries of length and bytes, a property test of ADR-076/077's rule, the read's bound, and `load` with a
  file of a mebibyte (PR #926).
- ADR-115 marked.
