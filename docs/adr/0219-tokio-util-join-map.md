# ADR-219 tokio-util's `join-map` feature: the supervisor keeps task names in a `JoinMap`

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-157 item 1 (tokio-util's features) and ADR-206 item 4 (the supervisor on
  `JoinSet`)
- **Issue / PR:** #44 (S3.01)

## Decision
Owner decision of 2027-01-01. tokio-util is declared with the features `rt` and `join-map`, and a daemon's supervisor
keeps its tasks in a `tokio_util::task::JoinMap` keyed by their `TaskName`, in place of a `JoinSet` beside a map from
task id to name.

## Why
- **The name comes with the end:** `JoinMap::join_next` returns each task's key with its result
  (tokio-util 0.7.20 `src/task/join_map.rs:455`), so no second map has to be kept in step with the set.
- **The same guarantees:** a `JoinMap` is a `JoinSet` underneath (`:112-114`) and aborts every task when dropped
  (`:30`), so no task runs detached (ADR-157 item 4). It needs no `tokio_unstable`.
- **No new package:** `join-map` turns on tokio-util's `hashbrown` 0.15, already in `Cargo.lock` (prost-build's
  petgraph uses it; `cargo update` changes one dependency line, a scratch workspace on main, 2027-01-01).

## Rejected alternatives
- **`JoinSet` with a map from task id to name** (skein-runtime today, `src/supervisor.rs:34-35`): two structures to keep
  in step.

## Consequences
- A supervisor's task names must be unique: `JoinMap::spawn` under a key it holds aborts the task it replaces
  (`:253-256`). The PR that moves to `JoinMap` pins that with a test.
- `deny.toml`'s skip of `hashbrown` 0.15 names tokio-util's `join-map` beside petgraph in its reason; hashbrown 0.15
  joins skein-runtime's and the daemons' trees.
- ADR-157 and ADR-206 marked.
