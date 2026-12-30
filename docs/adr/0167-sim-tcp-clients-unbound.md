# ADR-167 TCP clients in the simulator connect unbound: the kernel picks their port at connect(), as for a phone's app

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-110 item 2 (*Sockets*: a TCP client's socket is no longer bound); 08 §4
- **Issue / PR:** #452

## Decision
Owner decisions while planning #452.
1. **A TCP client's socket is not bound.** It is made in its EUD's namespace, by a thread that enters it, as every
   flow's socket (ADR-110 item 2), and connects from the runtime without `bind()`: the TLS sessions' clients
   (ADR-126) and TCP `bulk`'s, which share it.
   - **Its port** is the kernel's choice at `connect()`, from the namespace's range.
   - **Its address** is the route's: a node has one EUD, whose namespace holds one address, `10.73.N.100` (ADR-110
     item 3), which the route picks. It is the address the bind gave.
2. **Every other socket stays bound** (ADR-110 item 2, ADR-121, ADR-140): a listener's or a receiver's port must be
   there before its sender is told it; a datagram sender's is read (a broadcast goes to its own port); a group's
   receiver is bound to the group.
3. **Tests:** a unit test checks that the client's socket is made unbound; the VM test `sim-tls` checks that every
   client port is even, in EUD 1's default range and in EUD 7's four ports, which tcp-tls-2's sessions still reuse.

## Why
- **As a phone does:** an app connects without binding. Android's `Socket.connect` calls `connect(2)` alone (libcore
  `IoBridge.connect`), and so do OkHttp (`ConnectPlan.connectSocket`) and ATAK's streaming connections (its `commo`
  library's `TcpSocket`). iOS differs: XNU counts TCP ports up from one counter by default (`in_pcbbind` in
  `bsd/netinet/in_pcb.c`), so this is an Android phone's behaviour, the one an EUD on Linux gives.
- **What the kernel picks** (Linux 7.3.9):
  - at `connect()` without a bind (`__inet_hash_connect`, `net/ipv4/inet_hashtables.c`): RFC 6056's Algorithm 4, an
    offset per source, destination and destination port (`secure_ipv4_port_ephemeral`, re-salted every 10 s) into a
    table of 65 536 counters, each advanced by 2 to 16 after a connection; the ports of the range's low end's parity
    first, so even ones by default (32768–60999); never a port a socket bound;
  - at `bind()` to port 0 (`inet_csk_find_open_port`, `net/ipv4/inet_connection_sock.c`): an odd port at random,
    whatever the destination ("We do the opposite to not pollute connect() users").
- **The bind let a flow repeat ports:** with 14 116 odd ports, two of a flow's 8 sessions shared one about 0.2 % of the
  time; CI run 51649584713 had 7 distinct ports for 8 sessions (#403). That is legal TCP, and the test now tells
  connections apart by their SYN (#403), but a phone would step through ports.
- **Nothing else changes:** the socket's namespace is fixed when it is made (`sock_net`), so routing and the port
  range are still the EUD's; the route's source is the address the bind gave.
- **EUD 7's four ports** (`sim-tls`, #403): `connect()` takes the two even ones, never the listener's bound port, and
  the server closes first, so no client socket lingers in TIME_WAIT to hold one (`tcp_tw_reuse` 2 reuses TIME_WAIT on
  loopback only).
- **Not all different:** the kernel's choice per destination starts afresh every 10 s, and closed connections leave
  nothing behind, so two sessions of a 40-s window may still share a port; only the parity is checked.

## Findings (`sim-tls`, three runs, 2026-12-30)
- **tcp-tls-1** (EUD 1, the default range): every port even, in pairs such as 39460 and 39468, 41752 and 41760: two
  sessions in each 10-s period of the kernel's salt, the second 2 to 16 above the first, then a new start.
- **tcp-tls-2** (EUD 7's four ports): 40000 and 40002 in every run, never the listener's 40001.

## Rejected alternatives
- **Keeping the bind with `IP_BIND_ADDRESS_NO_PORT`:** the same port at `connect()`, the address pinned; nix's
  `sockopt::IpBindAddressNoPort` sets it without `unsafe` (the issue thought it needed `unsafe`). One more option for
  the same port, while an EUD's namespace has one address.
- **A client type in the port** (`Sockets::client`, unbound, whose only operation is `connect`): it documents the
  intent in the types but cannot stop the real implementation binding, and changes both callers and the fake.
- **The VM test alone:** the unit test fails at once if a bind comes back.

## Consequences
- **Code:** `testbed::traffic::sockets`: `client_socket`, which `connect` makes in the namespace; the docs of
  `Sockets`, `connect` and `Endpoint`.
- **Tests:** the unit test of the client's socket; `sim-tls`'s even ports; `sim-tls` and `sim-traffic` (TCP `bulk`)
  pass.
- **Docs:** 08 §4 (`sim-tls`); ADR-110 is marked.
