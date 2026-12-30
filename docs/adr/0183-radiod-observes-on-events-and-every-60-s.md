# ADR-183 radiod observes and plans again on events, after a lost event, and every 60 s

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends 05 §5.2 ("re-applies after drift"); settles ADR-175 item 4's trigger
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01i

## Decision
Owner decisions of 2026-12-30.
1. **At start,** radiod subscribes to its event sources first, then observes everything (netlink dumps, each
   wpa_supplicant's state), then plans. An event that comes during the dump is therefore not lost.
2. **Events wake it.** These are:
   - a change of the desired state: `/apply` (ADR-182), gossip's RadarEvent (S4.01b), linkd's health and hang reports,
     the gateway choice;
   - a kernel or wpa_supplicant event: rtnetlink's link and address events, nl80211's radar and CAC events,
     batman-adv's, wpa_supplicant's control-socket events;
   - its own actions (observe again and verify, ADR-175 item 4);
   - its core's deadlines (the end of a CAC, of a non-occupancy period, the uplink check).

   Events are wake-ups, not data: a reader coalesces a burst into one "observe again", so the bounded channel never
   stalls a socket, and the planner always compares the whole desired and observed state (ADR-175).
3. **A full observe follows a loss:** a netlink overrun (`ENOBUFS`), a netlink connection that ended (ADR-168), a lost
   wpa_supplicant control socket or its `CTRL-EVENT-TERMINATING`, and a driver reload. `NETLINK_NO_ENOBUFS` is never
   set (ADR-129).
4. **And every 60 s:** a periodic full observe, the same path as at start, its timer one of the core's deadlines
   (`next_deadline()`). The value is T27's radio recovery limit (07 §8.1: "radio ≤ 60 s"; 08 §4 T27): drift that
   announces nothing, such as a TX power an outside tool changed, is corrected within the time a radio recovery may
   take.
5. **The comparison is exact:** observed values are compared in their units' own rounding (ADR-116). A value that
   never reads back as set would otherwise show as a plan difference every 60 s.

## Why
- 05 §5.2's two examples of drift (a driver reload after a firmware crash, a watchdog recovery) are events. Events react
  at once (RadarEvent: "immediately", 07 §7.5) and cost nothing while nothing changes.
- Events alone miss state that announces nothing, and a missed subscription (a bug) is never corrected. A periodic
  reconcile is the usual insurance: controller-runtime's `SyncPeriod` ("To insure against a bug in the controller",
  https://pkg.go.dev/sigs.k8s.io/controller-runtime/pkg/cache#Options) and kube-rs's "infrequent periodic reconcile"
  (https://kube.rs/controllers/reconciler/).
- **60 s:** T27 bounds a radio's recovery at 60 s, so a periodic observe at the same bound keeps a wrong radio within
  the plan's own limit. A full observe at most once a minute keeps its cost (dumps and control-socket calls on the SoM)
  small; 5 s (the uplink check) or 10 s (the watchdog) would pay it six to twelve times as often, for state that
  rarely drifts.
- A netlink multicast socket can overflow: the kernel reports `ENOBUFS` (netlink(7),
  https://man7.org/linux/man-pages/man7/netlink.7.html) and the lost events are unknown, so only a full observe
  restores the view.

## Rejected alternatives
- **Events only:** state that announces nothing stays wrong until the next trigger, and a missed subscription is never
  corrected.
- **Periodic only:** RadarEvent and the end of a CAC would wait up to an interval, against "immediately" (07 §7.5).
- **5 s or 10 s:** the same insurance at six to twelve times the cost. **10 h** (controller-runtime's default): bug
  insurance with no radio basis.
- **Measure first, events only until then:** the owner chose T27's bound now; a measurement on WPR or the SoM may
  revisit it with a new ADR.

## Consequences
- 05 §5.2: the triggers and the 60 s observe.
- S3.01j (radio core): the triggers as inputs, the 60 s deadline, the exact comparison. S3.01m (the shell): the
  subscriptions before the first dump, the coalescing readers.
