# ADR-129 wmediumd's socket to hwsim: a 16 MiB receive buffer without auto-ACK, so no frame is lost before the medium

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-087 (a seventh patch); 08 §2.3, §4
- **Issue / PR:** #381

## Decision
Owner decision on #381 (2026-12-24): "Yes, but measure the size first."
1. **Skein's patch 0007** (`nix/pkgs/wmediumd/patches/0007-Raise-the-netlink-receive-buffer-without-auto-ACK.patch`)
   changes wmediumd's generic netlink socket to hwsim:
   - **Receive buffer:** 16 MiB (`NL_RCVBUF`), set with `SO_RCVBUFFORCE` past `net.core.rmem_max`. The kernel doubles
     it to 32 MiB, against which it counts each queued message's whole socket buffer. Without `CAP_NET_ADMIN` in the
     initial user namespace, `SO_RCVBUF` sets it up to `rmem_max`, and wmediumd logs a warning.
   - **No auto-ACK:** once the family is resolved, the socket no longer asks for an ACK of each message wmediumd sends
     (`nl_socket_disable_auto_ack`). The kernel still answers every error (`netlink_rcv_skb`). Without auto-ACK, libnl
     skips its strict sequence check (`recvmsgs`, `lib/nl.c`), so `nl_err_cb` logs every error for the whole run;
     `nl_socket_disable_seq_check` is not needed.
   - **An overrun is logged:** "nl: receive buffer overrun, frames lost", once each time one happens (the kernel's
     `ENOBUFS`, which libnl returns as `NLE_NOMEM`); any other receive error with libnl's text.
   - **Not set:** `NETLINK_NO_ENOBUFS` (see *Rejected alternatives*).
2. **The size, from the measured peak** (*Why*): 16 MiB, 32 MiB as the kernel counts it, holds the queue of 38 radios
   whose every frame waits at once, over 40 times the peak of the busiest run measured. It is the size of the frame
   records' send buffer (ADR-112).
3. **Upstream:** one commit on `63e9fc9`, the fork's branch `netlink-buffer` (`ferrohd/wmediumd`), offered to the fork
   as each patch is (ADR-087): ramonfontes/wmediumd#27.
4. **`sim-traffic` asserts that nothing is lost before the medium:** after the flows, wmediumd's socket has dropped
   nothing (`/proc/net/netlink`'s `Drops`), and no radio of either node has a frame hwsim could not hand wmediumd
   (`d_tx_failed` in `ethtool -S`). Both start at 0 with the run's wmediumd and radios (ADR-096).

## Why
- **The mechanism** (7.3.9 kernel, libnl 3.12.0):
  - hwsim sends wmediumd each frame (`mac80211_hwsim_tx_frame_nl`) with `MSG_DONTWAIT`. A frame that does not fit the
    receive buffer is freed and counted in `tx_failed` (`d_tx_failed`).
  - **The buffer:** the fork kept libnl's default, 32 KiB, which the kernel doubles to 64 KiB. A frame's message takes
    up to 4,352 B of it (a `GENLMSG_DEFAULT_SIZE` socket buffer's `truesize`), so about 15 fit.
  - **The ACKs:** libnl asks for an ACK of each message wmediumd sends, the tx status of each frame and each copy
    delivered, into the same buffer.
  - **After an overrun** the socket stays congested, and the kernel drops everything sent to it, until wmediumd has
    read its queue empty (`netlink_overrun`, `netlink_rcv_wake`). One lost ACK puts libnl's sequence check out of
    step for good, so wmediumd logged no error after the first overrun (#377).
- **Measured** in `sim-traffic`'s scenario (two nodes 100 m apart; a TCP download from 4 to 1 at 40–70 s, a 2-Mb/s
  UDP upload from 1 to 4 at 40–60 s, the probe), with a temporary build that set the buffer and auto-ACK from its
  environment (2026-12-24, `/tmp` scripts, not kept):
  - wmediumd's socket's `Rmem` from `/proc/net/netlink`, every 10 ms (median interval 10.0 ms, at most 21 ms), and
    the counters at 38 s and 71 s;
  - **alone**, and **loaded:** four busy loops on simhost's two vCPUs during the flows.

  | wmediumd's socket | Run | `Rmem` peak (B) | Dropped | `d_tx_failed` (node 1 + 4) | Upload delivered | Download (Mb/s) |
  |---|---|---|---|---|---|---|
  | 64 KiB, auto-ACK (before) | alone | 64,192 | 4,800 | 722 + 609 | 94.5 % | 10.7 |
  | 64 KiB, auto-ACK (before) | loaded | 63,616 | 3,857 | 427 + 488 | 93.9 % | 9.1 |
  | 16 MiB, auto-ACK | alone | 482,816 | 0 | 0 | 97.3 % | 45.4 |
  | 16 MiB, auto-ACK | loaded | 478,080 | 0 | 0 | 98.2 % | 28.1 |
  | 16 MiB, no auto-ACK (0007) | alone | 785,280 | 0 | 0 | 96.0 % | 55.2 |
  | 16 MiB, no auto-ACK (0007) | loaded | 604,800 | 0 | 0 | 97.7 % | 45.8 |

  - **Before:** hwsim lost 2.7 % of the frames before the medium (1,331 of 49,757), and the socket dropped 3,469
    other messages, ACKs and errors. The download carried a fifth of what it carried later.
  - **With the buffer,** nothing was dropped. Without auto-ACK wmediumd reads a third of the messages here (one per
    frame, not one plus an ACK for its status and one for its copy), and the download carried more: its larger peak
    is that traffic.
  - **What was left of the upload's losses** fell in the flows' first second (74 to 167 datagrams): the start blackout,
    #381's other cause.
- **The VM test with the patch** (2026-12-24): nothing lost, the upload 97.0 % delivered, the download 55 Mb/s. The
  same test with the six earlier patches only failed: 5,224 messages dropped, `d_tx_failed` 859 and 573 on the
  `mesh24` radios, 3 on node 4's `mesh5`.
- **The size:**
  - **The queue is bounded by hwsim, not by the buffer.** hwsim keeps up to 200 frames of a radio waiting for their tx
    status (`MAX_QUEUE`, `mac80211_hwsim_main.c`); past that it drops them itself (`d_tx_dropped`), as a driver's
    queue does. So a radio's frames take at most 200 × 4,352 B, 0.83 MiB, of the buffer: about the measured peak,
    where one radio, node 4's `mesh24`, carried the download.
  - **16 MiB, 32 MiB as counted,** holds 38 such radios at once, over 40 times the measured peak. The plan's larger
    runs have more radios (08 §1: about 20 nodes nightly, 50 locally), and a two-node test cannot measure them, so
    the margin is in radios, not in a share of this run.
  - **Free until used:** the size is a limit, not an allocation, and adds no delay: hwsim's queue, not the buffer,
    bounds how many frames wait.
  - **The same as the records' buffer** (ADR-112, `FRAMES_SNDBUF`), set the same way.
  - A run that overflows it anyway shows: wmediumd logs the overrun, and the counters of item 4 count it.

## Rejected alternatives
- **Keep the fork's buffer and widen the test's bar:** the simulator would lose frames the mesh never sent badly, and
  TCP would carry a fifth of the medium's rate.
- **The measured peak with a small margin** (1 MiB): the peak grows with the radios that send at once, which this test
  cannot measure.
- **A size per run** from the stations (stations × 200 × 4,352 B): exact, but hwsim's queue limit and the kernel's
  buffer sizes are no interface, and wmediumd's dynamic mode adds stations at run time.
- **Keeping auto-ACK:** the ACKs take room and wmediumd's time, and one lost puts the sequence check out of step.
- **`nl_socket_disable_seq_check` alone:** errors logged again, but the ACKs still fill the buffer.
- **`NETLINK_NO_ENOBUFS`:** after an overrun the kernel would drop only what does not fit, not everything until the
  queue is read, but wmediumd would never learn of it. A buffer sized not to overflow should never latch; when it does,
  the log line is worth more.
- **A thread of its own reading hwsim's socket:** a larger change to the fork's single event loop, for a queue that a
  buffer holds.

## Consequences
- **wmediumd:** patch 0007 and its row in `nix/pkgs/wmediumd/patches.nix`; offered to the fork from the branch
  `netlink-buffer` (ramonfontes/wmediumd#27).
- **simhost:** unchanged. The unit's `CAP_NET_ADMIN`, which hwsim's commands need, lets `SO_RCVBUFFORCE` pass
  `rmem_max`.
- **Logs:** hwsim's refusals (#377) and the answers to the re-registration every 2 s (`EBUSY`) are logged for the whole
  run, no longer only until the first overrun.
- **Tests:** `sim-traffic` asserts item 4.
- **Docs:** 08 §2.3, §4; ADR-087 is marked.
