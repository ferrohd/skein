// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A scenario's `[[events]]`, `[[traffic]]` and `[[assert]]` tables as written ([`Script`]), and the
//! tables of one of its runs: each table's targets resolved in the run (ADR-195), then checked as
//! the events' (ADR-092), the flows' (ADR-110) and the asserts' (ADR-127) checks say. `parse`
//! checks the default run's when the scenario loads, at each table's line; a run of another size
//! is checked when it is built, and fails with [`TableError`].

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::{NonEmpty, both};
use thiserror::Error;

use super::asserts::Assert;
use super::asserts::check::{AssertProblem, check_asserts};
use super::events::check::{Capabilities, EventProblem, Sorted, check_timeline};
use super::events::{Event, Timeline};
use super::raw::asserts::RawAssert;
use super::raw::events::RawEvent;
use super::raw::traffic::RawTraffic;
use super::targets::{NodeRef, Resolver, Roster, SenderRef, TargetProblem};
use super::traffic::Flow;
use super::traffic::check::{Gateways, TrafficProblem, check_traffic};
use crate::ids::Seed;

/// Which of a scenario's tables a table is among.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    /// `[[events]]`.
    Event,
    /// `[[traffic]]`.
    Traffic,
    /// `[[assert]]`.
    Assert,
}

impl fmt::Display for TableKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Event => "[[events]]",
            Self::Traffic => "[[traffic]]",
            Self::Assert => "[[assert]]",
        })
    }
}

/// A table of a scenario: its kind, and its number among its kind's, from 1 in file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    kind: TableKind,
    number: NonZeroUsize,
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} table {}", self.kind, self.number)
    }
}

/// Where a table is: its place in the scenario's text, and which table it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) span: Range<usize>,
    pub(super) table: Table,
}

/// Why a table names nothing, or names something that cannot be, in a run.
#[derive(Debug, Clone, PartialEq, Error)]
pub(super) enum TableProblem {
    /// A target that names no node of the run.
    #[error(transparent)]
    Target(TargetProblem),
    /// An event that cannot happen where and when the run puts it.
    #[error(transparent)]
    Event(EventProblem),
    /// A flow that cannot run as the run has it.
    #[error(transparent)]
    Traffic(TrafficProblem),
    /// An assert that cannot be judged as the run has it.
    #[error(transparent)]
    Assert(AssertProblem),
}

/// A table of a scenario that names nothing, or something that cannot be, in a run of a size other
/// than the default: its targets resolve to another node, or to none (ADR-195).
#[derive(Debug, Clone, PartialEq, Error)]
#[error("the {table}")]
pub struct TableError {
    table: Table,
    #[source]
    problem: TableProblem,
}

impl TableError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match &self.problem {
            TableProblem::Target(problem) => problem.kind(),
            TableProblem::Event(problem) => problem.kind(),
            TableProblem::Traffic(problem) => problem.kind(),
            TableProblem::Assert(problem) => problem.kind(),
        }
    }
}

/// A run's table problems, each at its table's site.
pub(super) type Problems = NonEmpty<(Site, TableProblem)>;

/// The tables as written, each at its site: their targets resolve in each run.
#[derive(Debug, Clone)]
pub(super) struct Script {
    events: Vec<(Site, RawEvent<NodeRef>)>,
    traffic: Vec<(Site, RawTraffic<NodeRef, SenderRef>)>,
    asserts: Vec<(Site, RawAssert<NodeRef>)>,
}

/// What a run of the scenario does: its events, its flows and its asserts, every target a node ID,
/// and each group member a table names, with its node, once: the events' tables first, then the
/// flows', then the asserts', each in file order.
#[derive(Debug, Clone)]
pub(super) struct Tables {
    pub(super) events: Timeline,
    pub(super) traffic: Vec<Flow>,
    pub(super) asserts: Vec<Assert>,
    pub(super) named: Vec<(NodeRef, NodeId)>,
}

/// Each of `tables` of `kind` at its site, numbered in their order.
fn sited<T>(kind: TableKind, tables: Vec<toml::Spanned<T>>) -> Vec<(Site, T)> {
    let numbers = std::iter::successors(Some(NonZeroUsize::MIN), |n| n.checked_add(1));
    tables
        .into_iter()
        .zip(numbers)
        .map(|(table, number)| {
            let site = Site {
                span: table.span(),
                table: Table { kind, number },
            };
            (site, table.into_inner())
        })
        .collect()
}

impl Script {
    /// The tables as the scenario file has them.
    pub(super) fn new(
        events: Vec<toml::Spanned<RawEvent<NodeRef>>>,
        traffic: Vec<toml::Spanned<RawTraffic<NodeRef, SenderRef>>>,
        asserts: Vec<toml::Spanned<RawAssert<NodeRef>>>,
    ) -> Self {
        Self {
            events: sited(TableKind::Event, events),
            traffic: sited(TableKind::Traffic, traffic),
            asserts: sited(TableKind::Assert, asserts),
        }
    }

    /// The tables of a run whose group members `roster` holds, whose nodes can do what
    /// `capabilities` says, where `gateways` says whether every run has a gateway, and which lasts
    /// `end`. An event whose targets do not resolve is left out of the timeline's check, as one
    /// that is refused; a flow or an assert whose targets do not resolve leaves its part unchecked,
    /// as the others' default names count every table.
    ///
    /// # Errors
    /// Every problem, each at its table's site: the events', then the flows', then the asserts'.
    pub(super) fn tables(
        &self,
        roster: &Roster<'_>,
        capabilities: &BTreeMap<NodeId, Capabilities>,
        gateways: Gateways,
        end: Duration,
    ) -> Result<Tables, Problems> {
        let mut resolver = Resolver::new(roster);
        let mut unread = Vec::new();
        let mut events = Vec::with_capacity(self.events.len());
        for (site, raw) in &self.events {
            let event = raw
                .resolve(&mut resolver)
                .map_err(TableProblem::Target)
                .and_then(|raw| Event::read(raw, capabilities).map_err(TableProblem::Event));
            match event {
                Ok(event) => events.push((site.clone(), event)),
                Err(problem) => unread.push((site.clone(), problem)),
            }
        }
        let unread = NonEmpty::try_from_vec(unread).map_or(Ok(()), Err);
        let timeline = check_timeline(Sorted::new(events), end, capabilities)
            .map_err(|problems| problems.mapped(|(site, p)| (site, TableProblem::Event(p))));
        let events = both(unread, timeline).map(|((), timeline)| timeline);

        let flows = resolved(&self.traffic, |raw| raw.resolve(&mut resolver)).and_then(|raw| {
            check_traffic(raw, capabilities, gateways, end)
                .map_err(|problems| problems.mapped(|(site, p)| (site, TableProblem::Traffic(p))))
        });
        // Asserts name flows: they are checked once the flows are, against them.
        let asserts = match &flows {
            Ok(flows) => {
                let nodes = capabilities.keys().copied().collect();
                resolved(&self.asserts, |raw| raw.resolve(&mut resolver)).and_then(|raw| {
                    check_asserts(raw, flows, &nodes, end).map_err(|problems| {
                        problems.mapped(|(site, p)| (site, TableProblem::Assert(p)))
                    })
                })
            }
            Err(_) => Ok(Vec::new()),
        };
        let ((events, traffic), asserts) = both(both(events, flows), asserts)?;
        Ok(Tables {
            events,
            traffic,
            asserts,
            named: resolver.into_named(),
        })
    }

    /// Whether a table names a group or its members: checking it then needs the groups' members.
    /// A table that names none resolves in a run without groups, where a node ID is left as it is;
    /// one that does names a group that run does not have.
    pub(super) fn names_groups(&self) -> bool {
        let roster = Roster::new([], [], Seed::from(0));
        let mut resolver = Resolver::new(&roster);
        let events = self
            .events
            .iter()
            .any(|(_, raw)| raw.resolve(&mut resolver).is_err());
        let traffic = self
            .traffic
            .iter()
            .any(|(_, raw)| raw.resolve(&mut resolver).is_err());
        let asserts = self
            .asserts
            .iter()
            .any(|(_, raw)| raw.resolve(&mut resolver).is_err());
        events || traffic || asserts
    }
}

/// Each of `tables` resolved by `resolve`, at its site, if every one is.
///
/// # Errors
/// Each table that does not resolve, at its site.
fn resolved<T, R>(
    tables: &[(Site, T)],
    mut resolve: impl FnMut(&T) -> Result<R, TargetProblem>,
) -> Result<Vec<(Site, R)>, Problems> {
    let mut done = Vec::with_capacity(tables.len());
    let mut problems = Vec::new();
    for (site, raw) in tables {
        match resolve(raw) {
            Ok(raw) => done.push((site.clone(), raw)),
            Err(problem) => problems.push((site.clone(), TableProblem::Target(problem))),
        }
    }
    NonEmpty::try_from_vec(problems).map_or(Ok(done), Err)
}

impl TableError {
    /// The first of a run's `problems` in file order, as an error of the run's size.
    pub(super) fn first(mut problems: Problems) -> Self {
        // A stable sort keeps the order of the checks among problems at one table.
        problems.sort_by_key(|(site, _)| site.span.start);
        let ((site, problem), _) = problems.split_off_first();
        Self {
            table: site.table,
            problem,
        }
    }
}

#[cfg(test)]
mod tests;
