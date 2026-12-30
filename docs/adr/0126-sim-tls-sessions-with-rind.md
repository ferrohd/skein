# ADR-126 TLS sessions in the simulator: RFC 9411 transactions on rustls, with rind as the provider in skein-sim only **[Amended by ADR-179: item 6, rind under skein-sim-testbed, which holds the TLS sessions]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-110 items 9 (a third kind of flow file) and 11 (`tcp_tls` to a node is no
  longer a placeholder); 08 §2.4, §2.6, §4; 12 §5 (S2.10c, and S2.14's dependencies)
- **Issue / PR:** #281 (S2.10c)

## Decision
Owner decisions while planning S2.10c.
1. **`tcp_tls` takes `every_s` and `size_b`, both required:** a session starts every `every_s`, and each response
   holds `size_b` bytes (1 B up to 2³² − 1). The plan sets neither, so code holds neither. Reference for scenarios:
   RFC 9411 §7.8 measures HTTPS transactions with objects of 1, 16 and 64 KB.
2. **A session is an HTTPS-like transaction (RFC 9411 §7.8),** from `from`'s EUD to a listener at `to`'s:
   1. a TCP connection;
   2. a full TLS 1.3 handshake, never a resumption (RFC 9411 §4.3.1.3): the client keeps no session, and the server
      issues no ticket and keeps no session;
   3. a request: the 24-byte datagram header of ADR-110 item 2, naming the session;
   4. a response of `size_b` zeros, in records of 16 KiB, then the server's `close_notify`; the client sends its own
      after.
3. **One at a time:** session k starts k periods after the window opens, while the window is open, and must end before
   the next is due. Sessions never overlap, and no timeout value is invented.
4. **A row per session** (amending ADR-110 item 9), when it ends:
   `t_s,sender,receiver,session,outcome,started_s,connect_s,handshake_s,ttfb_s,ttlb_s,bytes,mss`.
   - `sender` is the client, `receiver` the server, `session` its number from 0.
   - `outcome` is `completed` or a stable label: `connect-timeout`, `handshake-timeout`, `transfer-timeout`,
     `bad-certificate`, `tls-alert`, `tls-error`, `truncated` (closed without `close_notify`), `wrong-length`,
     `refused`, `reset`, `aborted`, `broken-pipe`, `host-unreachable`, `network-unreachable`, `io-error`.
   - The four times are from the session's start, as RFC 9411 times TTFB and TTLB from the SYN: the connection open,
     the handshake done, the response's first byte, its last. Each is empty if the session never got there.
   - `bytes` is what arrived of the response; `mss` the connection's `TCP_MAXSEG` when the session ended, empty
     without a connection, so a segment size that path MTU discovery lowered shows.
5. **TLS:** rustls 0.23, TLS 1.3 only (no `tls12` feature), through tokio-rustls 0.26.
   - **The provider is rind's** (`rind-rustls` 0.23), passed to each configuration, not installed for the process.
     Its defaults, as RFC 9411 asks them written down: the groups X25519MLKEM768, X25519, secp256r1 and secp384r1, in
     that order; the suites TLS13_AES_128_GCM_SHA256, TLS13_AES_256_GCM_SHA384 and TLS13_CHACHA20_POLY1305_SHA256.
   - **Certificates:** each flow has a CA of its own, ECDSA P-256 from `rind-rcgen` 0.14 through rcgen 0.14, which
     issues one certificate for the server EUD's address (an IP SAN). The client trusts that CA alone and checks the
     address.
   - **The keys are throwaway test keys,** as the recorded keys of #312: in memory only, never on disk or in the Nix
     store, protecting nothing, gone with the run. They are not secrets in ADR-115's sense, so no type of ours wraps
     them. rind wipes keys on drop, and rcgen's `zeroize` feature is on.
6. **rind in skein-sim only:**
   - `deny.toml` bans `rind-rustls` and `rind-rcgen` but under skein-sim, and `rind` but under them. A node crate
     cannot take it in.
   - `Cargo.lock` pins it. Updates are deliberate PRs.
   - **Fallback:** rustls's default provider, aws-lc-rs, whose API the adapters copy item for item: two lines of
     `Cargo.toml` and two of `traffic/tls.rs`. It is taken if a build of rind fails in Nix or CI, if our tests find a
     wrong result, if RustSec publishes an advisory for it, or if it goes 6 months without a release.
   - TLS on the nodes (pttd's Mumble client, A2) is decided on its own, when it comes.
7. **The fake network** carries both ends' bytes at its rate, none of them while it is cut, and reports a segment
   size of 1448 B, so the unit tests reach every step's timeout.
8. **The VM test `sim-tls`:** sessions both ways between the EUDs of nodes 1 and 7, two hops apart; T25's evidence
   from batman's counters and captures of the middle node's radios, inside batman-adv's unicast packets.

## Findings (2026-12-24)
- **rind:** a fork of ctz's Graviola, begun 2026-10-27 by Luke Curley and written almost entirely by AI agents ("Vibe
  Slopped Cryptography", its launch post); since the fork, its commits are his, one other contributor's and bots'.
  `rind` 0.5 followed four breaking minor releases in six weeks; the adapters follow their upstreams' APIs. It
  carries partial Lean proofs and is tested against vectors (CAVP, ACVP, Wycheproof-style), differentially against
  aws-lc-rs and BoringSSL, by fuzzing and for constant time. No one outside the project has audited it, and it has
  no FIPS validation; its own 1.0 waits for an outside audit. It runs on every x86_64 and aarch64 CPU, with slower
  paths where features are missing, and needs only rustc: its assembly is in `global_asm!`. Its licences pass
  `deny.toml`, and it uses getrandom 0.4, as skein-sim does.
- **A probe** (rustls 0.23.49, rcgen 0.14.12, tokio-rustls 0.26.6, a CA and a P-256 leaf, TLS 1.3, no resumption,
  a 64-KiB response; cold release builds with tokio):

  | | rind | aws-lc-rs 1.20 | ring 0.17.14 |
  |---|---|---|---|
  | Build | rustc only | a C compiler (aws-lc) | a C compiler |
  | Cold release build of the probe | 13.9 s, 35 s of CPU | 15.8 s, 63 s of CPU | 9.6 s, 25 s of CPU |
  | Group and suite negotiated | X25519MLKEM768, AES-128-GCM | X25519MLKEM768, AES-256-GCM | no post-quantum group |
  | ClientHello | 1428 B: one segment | 1493 B: two | 263 B |
  | The server's first flight | 1701 B: two segments, the first full | 1811 B: two | 787 B: one |

- **Where packets show their size:** an EUD's own interface merges the segments it receives (GRO), so a capture there
  showed an 11 636-B "packet". On a node's radios, inside batman-adv's packets, each segment is as it crossed the
  air.
- **The lock file** lists ring, which rustls-webpki names only in its weak feature `ring?/alloc`. Cargo locks such a
  dependency without enabling it, so it is never built (`cargo tree -i ring --target all` prints nothing).
- **New crates** built for skein-sim on x86_64 Linux: rustls, rustls-pki-types, rustls-webpki, untrusted, subtle,
  once_cell, tokio-rustls, rcgen, time, time-core, deranged, powerfmt, num-conv, yasna, rind, rind-rustls,
  rind-rcgen, and memoffset (nix's `net` feature).

## Why
- **A transaction per session:** T25 asks that sessions complete; RFC 9411's transaction is the current way to measure
  TLS through a path, with its TTFB and TTLB. A full handshake each time is the case that carries the most: with
  resumption, later handshakes would send no certificate.
- **The period as the deadline:** sessions then never overlap, a session's count is exact, and its success needs no
  value the plan does not set.
- **A row per session:** S2.13 reads a session's outcome and times from one row.
- **The segment size:** 1448 B shows an MTU of 1500 end to end; a lower one shows that path MTU discovery cut it.
- **rind over aws-lc-rs:** both send the hybrid post-quantum key share current browsers and phones send, whose
  handshake flights fill full segments, the classic MTU trigger. rind builds with rustc alone, in half the CPU time.
  Its risks, unaudited code written by AI with one maintainer, weigh little here: the keys protect nothing, both
  ends are ours, rustls makes the protocol, and a wrong result would show as a failed session in our tests. The
  guardrails keep it out of the nodes, and the way back is two lines.
- **rind over ring:** ring has no post-quantum key exchange, so neither handshake flight fills a segment, and it
  brings a second getrandom.
- **A CA per flow:** no state shared between flows; the certificates are the same size.

## Rejected alternatives
- **aws-lc-rs now:** mature and FIPS-capable, but a C build at twice rind's CPU time. It is the fallback.
- **ring:** see *Why*.
- **openssl's `s_server` and `s_client` in the namespaces:** a process per session and parsed text, which ADR-110
  rejected for the other generators.
- **Resumption, as real clients do after their first session:** smaller later handshakes test the MTU less.
- **A required `timeout_s`, or back-to-back sessions:** a value the plan does not set, or a count that depends on
  the path.
- **Event rows, as the stream flows':** S2.13 would have to join them per session.
- **Wrapping the keys as secrets:** they protect nothing (item 5).

## Consequences
- **Code:**
  - `skein-sim-model`: `Traffic::TcpTls` holds `Sessions` (where, how often, `ResponseSize`).
  - `skein-sim`:
    - `testbed::traffic::tls`: the flow's CA, its certificate and the two ends' configurations;
    - `testbed::traffic::sessions`: the client's sessions and the server's answers;
    - the session rows and `SessionOutcome`;
    - the `Connection` port with its segment size;
    - the fake network's pacing both ways, stalls in cuts and segment size.
  - `deny.toml`: the bans of item 6.
- **Tests:**
  - unit tests of the handshakes, of a refused CA and address, of every step's timeout, of a truncated and a short
    response, of a refused connection and of the rows;
  - the new VM test `sim-tls`;
  - `sim-traffic`'s placeholder is a video source now.
- **Docs:** 08 §2.4, §2.6, §4; 12 §5 (S2.10c, S2.14's dependencies); ADR-110 is marked.
