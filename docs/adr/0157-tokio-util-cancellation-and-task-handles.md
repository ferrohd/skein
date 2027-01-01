# ADR-157 tokio-util for stop signals and task handles, in skein-sim and skein-runtime; a recorder's runtime on a thread of its own **[Amended by ADR-206: item 2, skein-runtime supervises with `Task` and a `JoinSet`, no `TaskTracker`; ADR-219: item 1, the `join-map` feature]**

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** — (adds tokio-util to the workspace's dependencies, 07 §6.2; keeps ADR-110 item 2 and
  ADR-111 item 5)
- **Issue / PR:** #478 (S2.46)

## Decision
Owner decisions of 2026-12-25: tokio-util is adopted, with an ADR (ADR-081 item 4: part of the async runtime), and a
recorder keeps a `current_thread` runtime of its own (item 3), chosen in the review of #510.
1. **tokio-util 0.7.20** joins `[workspace.dependencies]` with `default-features = false, features = ["rt"]`.
   skein-sim depends on it from S2.47 (#479), and skein-runtime from S3.01. Its `sync` module (`CancellationToken`,
   `DropGuard`) needs no feature, and its `task` module (`AbortOnDropHandle`, `TaskTracker`) needs `rt`
   (its `src/lib.rs:50-57`). `rt` enables tokio's `rt` and `sync`, which skein-sim has, and futures-util. No other
   feature is enabled.
2. **What is used, and for what:**
   - **`CancellationToken` for every stop signal:** a recorder's stop (S2.48) and the medium watch (S2.47). A work
     waits with `cancelled()`, or with `cancelled_owned()` where the wait owns its token (the spike's `Stop`). Both
     are cancel-safe, so a `select!` loop may make either anew on each turn.
   - **`DropGuard` where dropping the holder must stop the work as telling it would.** A `Threaded` dropped without
     its stop stops its work. `MediumWatch` holds the token and `MediumAlarm` its guard: rung or dropped, the watch
     stops.
   - **`AbortOnDropHandle` for every task that must not outlive what holds it:** the netlink connections of `genl`,
     `links` and `metrics/netlink`, and the medium's watcher of wmediumd's socket (`medium`, S2.47). Its drop only
     schedules the abort (*Findings*). Where a function must return only once the task's future is gone, it aborts
     the task and awaits it: `genl`'s close, since hwsim destroys the radios only once the socket closes (ADR-093).
   - **`TaskTracker`: not in skein-sim.** A recorder's runtime runs one task, whose end its thread sees through a
     `DropGuard` (item 3). skein-runtime may use it for its shutdown (S3.01), with the same feature.
   - Its types stay inside Skein's own (`Threaded`, the netlink adapters, `MediumWatch`), as ADR-081 item 2 asks.
3. **A recorder's runtime is a `current_thread` runtime on a `std::thread` of its own,** named after the recorder,
   as now (ADR-110 item 2, ADR-111 item 5, ADR-112 item 7):
   - the runtime is built before the thread; a build that fails is the recorder's start failure;
   - the work is spawned onto it, and skein-sim's runtime awaits its `tokio::task::JoinHandle`, so a panic is the
     task's `JoinError` (`is_panic`);
   - the thread runs the runtime until the work's task has ended: the task holds a `DropGuard` of a token the thread
     waits for;
   - the thread then drops the runtime, which waits for the runtime's blocking tasks (the flows' sockets, made by
     threads in the namespaces);
   - the stop joins the thread and the files' writer, as now;
   - **the work's future is `Send`:** it is spawned from outside its runtime. The flows' work is not `Send` today, and
     S2.48 makes it so (*Findings*).
4. **The rules:**
   - **No async task runs detached.** A `JoinHandle` is not dropped while its task runs, unless the task is held in
     an `AbortOnDropHandle` or ends when a `DropGuard` dropped with the handle cancels its token. A blocking task
     (`spawn_blocking`) cannot be aborted; it runs to its end, and the runtime it is on waits for it where that
     runtime is dropped on its own thread (item 3).
   - **A runtime is never dropped in async code:** tokio panics there. In async code a runtime is shut down with
     `shutdown_background`, as a recorder's is if its thread cannot start. A recorder's runtime is otherwise dropped
     on its own thread.
5. **skein-runtime** (S3.01, 07 §6.3 "task supervision and shutdown") uses the same crate, features and rules for
   its daemons' tasks and their shutdown.
6. **Behaviour stays as ADR-110, ADR-111 and ADR-112 fix it** (S2.47, S2.48):
   - each recorder has a thread and a runtime of its own, and a writer thread;
   - every file gets its header before the first row;
   - a failure is kept when the wait for it is cancelled (#374);
   - a recorder stops before the testbed is removed.

## Findings (2026-12-25)
The spike is branch `478-spike` at 38ae3a6, on 283de1c, and is not merged. It replaced `Threaded`'s two oneshots
with item 3's runtime, and `MediumWatch`'s oneshot with a token.
- **Fit, the recorders** (`testbed/recorder/tests.rs`, 11 tests):
  - 8 pass unchanged, the cancelled join of a writer gone among them (#374). The file gains only an import of tokio's
    oneshot, which `recorder.rs` no longer brings.
  - 3 failed on their precondition, "the join waits for the blocking thread". They held the join that a panicked
    work's failure waited for. A panic now comes with the task's `JoinError` at once, and nothing is joined to learn
    it.
    - Two of them hold a writer gone's join instead, the failure that still needs one.
    - The third cancels a wait before the panic, which the stop then reports; a new test has the next wait report it.
  - Four new tests pin what is relied on:
    - a stopped work's rows are all written;
    - `AbortOnDropHandle` (below);
    - a runtime dropped in async code panics, and one shut down in the background does not.
  - The workspace's tests: 671 before, 676 with the spike, all pass. 30 runs of the 58 tests of the recorders, the
    ports, the airtime, the session and the medium are all green, and clippy is clean as CI runs it.
- **The works must be `Send`** to be spawned onto their runtime (item 3, and `multi_thread(1)` alike):
  - the metrics' and the airtime's are;
  - the flows' are not: a stream flow shares its byte counter as a `Cell<u64>` across awaits (`traffic/mod.rs`,
    `accept_all` and `count_each_second`);
  - an `AtomicU64` (`Relaxed`: one counter, which orders nothing else) makes it `Send`, with the same counts.
- **Code size:** in the spike `recorder.rs` grows from 483 to 505 lines:
  - gone: `Failure::Panicked`, the result's channel and its "closed without a result" case;
  - new: the runtime on its way to its thread (`Moved`, shut down in the background if dropped before it gets
    there) and the thread's wait;
  - the shrink is S2.48's: one error type, one start, the writer's join.
- **A connection left running ends by itself** once all its handles are dropped, as a future dropped between the
  spawn and the abort drops them, **provided the receiver of its unsolicited messages is gone too**:
  - netlink-proto 0.14.1's `Connection::should_shut_down` (`src/connection.rs:319-323`) needs both its request
    channel closed and its unsolicited messages' sender gone, which it drops only once that receiver is closed
    (`:243-249`);
  - every site drops that receiver at once, the third value of `new_connection` (`let (connection, handle, _)` in
    `genl`, `links` and `metrics/netlink`);
  - a site that keeps the receiver keeps its connection running until it is aborted;
  - so `links.rs`'s hand-written aborts leak no task for long: the abort on drop makes it end where its holder is
    dropped, not at the connection's next poll.
- **Fit, the medium watch** (`ports.rs`):
  - its test passes, but its last line read the oneshot (`watch.0.is_none()`, "the alarm is let go") and now reads
    the token (`is_cancelled()`);
  - the session's and the medium's tests of the watch pass unchanged.
- **Guarantees** (tokio-util 0.7.20, tokio 1.54.2):
  - `cancelled()` and `cancelled_owned()`: of each, "This method is cancel safe", and each completes at once on a
    token already cancelled (`sync/cancellation_token.rs:237-242` and `:258-266`). A `DropGuard` cancels its token
    when dropped, unless disarmed (`cancellation_token/guard.rs:30-36`).
  - `AbortOnDropHandle`'s `Drop` calls `abort` (`task/abort_on_drop.rs:23-27`). `abort` only schedules: it "will
    return before the cancellation has completed", and awaiting the handle waits for it (tokio, `src/task/mod.rs`,
    *Cancellation*). The spike's test sees the task's future alive right after the drop, on a `current_thread`
    runtime, and gone once the runtime has run. Its `must_use` text says "Dropping the handle aborts the task
    immediately".
  - tokio's `JoinHandle` (`src/runtime/task/join.rs:25-33`):
    - "the destructor of the spawned task has finished before task completion is observed": a stopped work's rows'
      sink is dropped, and its writer ends, before the stop sees the work end; `genl`'s socket is closed once its
      close's await returns;
    - awaiting `&mut JoinHandle` is cancel safe, and "the output of the task is not lost": the #374 case.
  - A runtime dropped in async code panics: "Cannot drop a runtime in a context where blocking is not allowed"
    (`src/runtime/blocking/shutdown.rs:37-52`). `shutdown_background` does not panic, and waits for nothing
    (`src/runtime/runtime.rs:463-496`). The spike's tests show both.
  - 21 releases since 0.7.0 (2022-02-10), all in one semver-compatible line.
- **Health:**
  - Maintained in the tokio repository (`tokio-util/`); 0.7.20 (2026-10-09) was published by Alice Ryhl, a tokio
    maintainer.
  - 1.12 B downloads, 9,771 dependents; MIT.
  - No RustSec advisory (no `crates/tokio-util` in rustsec/advisory-db), and `cargo deny` passes on the spike:
    bans, licences, sources and advisories.
  - Its minimum Rust is 1.85, below the pinned 1.100 (ADR-074).
  - `unsafe`: 29 sites in about 6,300 lines, and none on the paths used (`cancelled`, `DropGuard`,
    `AbortOnDropHandle`'s drop and await). `cancelled_owned`, which the spike's `Stop` uses, has three for its
    self-referential future, and two more in the `MaybeDangling` it holds; `detach` has one.
  - The cancellation token has loom tests (`src/sync/tests/loom_cancellation_token.rs`), which tokio's CI runs on
    every push to its master (`loom-util`, `.github/workflows/loom.yml`).
- **Cost** (`cargo tree`, `Cargo.lock`): one package, tokio-util.
  - `Cargo.lock` goes from 224 to 225 packages (`grep -c '^\[\[package\]\]' Cargo.lock`).
  - skein-sim's normal tree goes from 139 to 140 crates, itself and its path crates included
    (`cargo tree -p skein-sim -e normal --prefix none --no-dedupe | sort -u | wc -l`), and from 166 to 167 for every
    target (the same with `--target all`). Without `--no-dedupe` the count is of lines, and the 31 crates printed again
    as `(*)` count twice (170 to 171).
  - Its dependencies (bytes, futures-core, futures-sink, futures-util, pin-project-lite, tokio) are in the lock
    already.
  - The only feature it adds is futures-sink's `default`, which is futures-sink's `std`, already on.
  - It builds in about 0.4 s (dev profile).
- **Item 3's runtime against `multi_thread(1)`** (`Builder::new_multi_thread().worker_threads(1)`):
  - **Blocking pools:** every tokio runtime has one, item 3's included. The flows' sockets are made on it
    (`netns.rs`, `on_own_thread`), and the airtime reads its keys on it (`airtime/keys.rs`). In `multi_thread(1)` it
    also hosts the worker: a multi-thread runtime's workers are blocking-pool tasks
    (`src/runtime/scheduler/multi_thread/worker.rs`, `Launch::launch`).
  - **The stop:**
    - item 3's runtime is dropped on its own thread, which waits for those blocking tasks, as now;
    - skein-sim's async code can only shut `multi_thread(1)` down in the background, so a socket's thread may still
      be in a node's namespace when the stop returns.
  - **Paused time:** only a `current_thread` runtime can pause it (`src/runtime/builder.rs:1987-1988`).
  - **`rt-multi-thread`:** no crate of the workspace enables it (`cargo tree -e features`). It compiles in tokio's
    multi-thread scheduler, about 3,500 lines.

## Why
- **ADR-081's order:**
  - `std` has no cancellation token and no handle that aborts a task on drop.
  - The crates the workspace has: tokio has `JoinHandle::abort`, and `JoinSet`, which aborts its tasks on drop, but
    neither a single task's abort on drop nor a token. futures' `Abortable` aborts only when told, and its channels
    are oneshots again.
  - The own code that stands in exists six times: an abort on drop at five sites, and two set-once signals on
    oneshots, the medium's watch and a recorder's stop.
  - tokio-util is the tokio project's crate for exactly these.
- **The supervision is the recorders' most delicate code:** cancel safety kept by hand across two channels and two
  joins (#374). With a token and the work's `JoinHandle`, a panic needs no join, and tokio documents the cancel
  safety.
- **Item 3:** it keeps ADR-110 item 2 and ADR-111 item 5 as written: a thread of its own, with a runtime of its own.
  A recorder still stops before the testbed is removed, blocking tasks included (ADR-110 item 12, ADR-111 item 5). It
  needs no tokio feature, and a test may pause the recorder's runtime. It costs the thread's few lines, which
  `multi_thread(1)` would drop.

## Rejected alternatives
- **Own code, as now:** an abort on drop written at five sites, three of `links.rs`'s by hand after the work, which
  its code is arranged around (`let added = async { .. }.await`); and a cancel safety kept by hand.
- **tokio alone:**
  - a `JoinSet` per connection is a set of one, whose `join_next` says nothing of the one task;
  - `watch` or `Notify` as a stop signal keep the set-once and "sender gone" cases by hand, as the oneshots do.
- **futures' `Abortable`:** its `AbortHandle` aborts when told, not when dropped, so a dropped holder still leaves the
  task running.
- **`Builder::new_multi_thread().worker_threads(1).thread_name(..)`** (owner decision, 2026-12-25): its one worker
  would run the work, without the thread's lines, but (*Findings*):
  - the stop cannot wait for the recorder's blocking tasks: in skein-sim's async code it can only shut the runtime
    down with `shutdown_background` (item 4), which waits neither for the worker nor for them. Waiting would drop the
    runtime on a thread of its own again, which is item 3's thread back;
  - it needs tokio's `rt-multi-thread`, which no crate of the workspace enables;
  - it would amend ADR-110 item 12 and ADR-111 item 5: a recorder would no longer stop before the testbed is removed,
    blocking tasks included;
  - a test cannot pause its time.
- **The recorder's runtime on a blocking task of skein-sim's runtime** (`spawn_blocking` around `block_on`):
  - it needs no `Send`, and its `JoinHandle` ends after the runtime's drop;
  - but the thread is a pool thread of skein-sim's runtime, named `tokio-rt-worker` in panic messages and `ps`, not
    `flows`;
  - a test runtime with one blocking thread, as `recorder/tests.rs` uses to hold a join, hands that thread to the
    recorder.
- **`TaskTracker` for the recorders:** a set of one task. The spike waits for it through a `DropGuard`.

## Consequences
- **S2.47 (#479):**
  - tokio-util in `[workspace.dependencies]` and skein-sim;
  - `AbortOnDropHandle` at the five sites;
  - `MediumWatch` on a token: its test's last line reads the token (*Findings*).
- **S2.48 (#480):**
  - `Threaded` on a token and its work's `JoinHandle`, on item 3's runtime;
  - the flows' byte counter `Send`;
  - in `recorder/tests.rs`, two of the three tests that held a panic's join hold a writer gone's, and a panic's
    cancelled waits are tested without a join (the spike);
  - a runtime that cannot be built fails the recorder's start.
- **S3.01 (#44):** skein-runtime's task supervision and shutdown on the same crate and rules.
- **Docs:** 07 §6.2 (tokio-util in the common stack), 07 §6.3 (skein-runtime's row).
- **ADR-110 and ADR-111:** item 3 amends neither, so neither is marked.
