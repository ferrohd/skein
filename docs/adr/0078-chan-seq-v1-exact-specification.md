# ADR-078 `chan-seq-v1`: exact specification

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** amends ADR-060 item 3 (makes it exact; the algorithm stays frozen)
- **Issue / PR:** #18 (S1.05)

## Decision
`chan-seq-v1` orders the allowed `mesh5` pairs of a mesh. Every node of a mesh computes it from the mesh ID, so the
result must be bit-exact across nodes, software versions and implementations:

```text
seed  = SHA-256( b"skein-chan-v1" ‖ UTF-8 bytes of the mesh ID "skein-<name>" )        32 bytes, no separator
words = ChaCha20 keystream (RFC 8439): key = seed, nonce = 12 zero bytes, block counter starting at 0;
        read as consecutive little-endian 32-bit words (16 per 64-byte block)
pairs = the allowed pairs sorted by primary channel, ascending                           canonical order
for i = n − 1 down to 1:                                                                 Durstenfeld's Fisher–Yates
    b = i + 1
    draw words until x < 2^32 − (2^32 mod b)                                            rejection: exactly uniform
    j = x mod b
    swap pairs[i] and pairs[j]
sequence = pairs     # sequence[0] = operating pair; the rest are the radar move targets in order
```

- The ID announced in gossip is `chan-seq-v1`; a different algorithm gets a new ID (ADR-060).
- Reference vector: mesh ID `skein-alpha`, pairs 100+104 / 108+112 / 132+136 → seed `9c13791e5b4bb92159b3e835be01fa55dbc9116ffc8adc814daaac791ce9dbda`,
  sequence 100+104, 132+136, 108+112. The full set is `crates/skein-common/tests/fixtures/chan-seq-v1.json`.
- Implementations: `skein_common::chan_seq` (Rust; RustCrypto `sha2` and `chacha20`, both on `skein-common`'s
  dependency list, ADR-075) and `tools/chan-seq-reference` (Python standard library, ChaCha20 written from RFC 8439
  and self-tested against its vectors). The reference generates the golden vectors; `checks.rust-fixtures` keeps them
  current and the Rust tests must reproduce them.

## Why
ADR-060 named the parts (SHA-256 seed, ChaCha20 RNG, Fisher–Yates, canonical order) but not how a random index is
drawn, the ChaCha20 layout and word order, the exact hashed bytes, or what "canonical" means. A library RNG with its own
`shuffle` (e.g. `rand`) would make the result depend on that library's internal sampling, which is not promised to stay
the same across releases: an upgrade could give nodes of one mesh different pairs. Rejection sampling makes every
order exactly equally likely (a plain `x mod b` is slightly biased), which is what A-REG-2 relies on.

## Rejected alternatives
- `rand`'s `ChaCha20Rng` with `SliceRandom::shuffle`: not reproducible by other implementations, not stable across
  library versions.
- Our own ChaCha20 in Rust: the audited RustCrypto implementation is preferred (owner); the independent Python
  reference covers the cross-check.
- The profile's listing order as the canonical order: reordering the data would silently change every mesh's sequence.

## Consequences
- `AllowedPairs` keeps its pairs sorted, so the canonical order is part of the type.
- Evidence for V-REG-14 (selection part): over 60 000 mesh IDs the operating pair (χ² = 2.29, critical 13.82 at
  α = 0.001) and the full order (χ² = 4.44, critical 20.52) are uniform; a known-biased shuffle gives χ² ≈ 743. Whether
  uniform selection satisfies the EU rule stays assumption A-REG-2.
- 05 §3.4 and 04 §4.4 refer to this specification.
