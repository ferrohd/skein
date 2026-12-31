// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a scenario's tables name (ADR-195): a `[[nodes]]` entry by its ID, or a member of a named
//! group, by its place in the group (`{ group, member }`) or by the run's draw (`{ group, drawn }`);
//! a list of senders also a whole group (`{ group }`). The tables keep them as written, and each
//! run resolves them against its own members ([`Roster`]), so a table can follow `--nodes`.
//!
//! A group's members are in ID order, which is their placement's order: a chain's `first` is at its
//! start. Its draw ranks them by each node's score from `sim-rng-v1`'s purpose `draw`, keyed by the
//! node's ID, the highest first and the lower ID first on a tie: `drawn = n` is the member ranked
//! n-th. One `n` is one node in every table of a run, and two are two nodes; a run of another size
//! keeps a member's rank among the members both runs have.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU8;

use serde::Deserialize;
use serde::de::{self, MapAccess, Unexpected, Visitor};
use skein_common::identity::NodeId;
use thiserror::Error;

use super::values::{NAME_MAX_BYTES, is_word_list};
use crate::ids::Seed;
use crate::random::{Purpose, Stream};

/// A group's name (`[[groups]] name`), which a table's targets use: lowercase letters and digits in
/// words joined by single hyphens, at most 255 bytes, as a scenario's name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct GroupName(String);

impl TryFrom<String> for GroupName {
    type Error = GroupNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= NAME_MAX_BYTES && is_word_list(&name) {
            Ok(Self(name))
        } else {
            Err(GroupNameError(name))
        }
    }
}

impl fmt::Display for GroupName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A group name that is not a lowercase, hyphenated word list of at most 255 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a group name is lowercase letters and digits in words joined by single hyphens, at most \
     {NAME_MAX_BYTES} bytes: {0:?}"
)]
pub(crate) struct GroupNameError(String);

/// The most members a group can have: one per node ID (04 §9).
const MAX_MEMBERS: u8 = *NodeId::RANGE.end();

/// Where in its group a member is, in ID order: the first, the last, or the one at an index from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Member {
    /// The lowest ID: a chain's start.
    First,
    /// The highest ID.
    Last,
    /// The member at this index from 0, below the most members a group can have.
    At(u8),
}

impl Member {
    /// The member's index among `members`, if the group has it.
    fn index(self, members: usize) -> Option<usize> {
        match self {
            Self::First => (members > 0).then_some(0),
            Self::Last => members.checked_sub(1),
            Self::At(index) => Some(usize::from(index)).filter(|&i| i < members),
        }
    }
}

impl fmt::Display for Member {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::First => f.write_str("first"),
            Self::Last => f.write_str("last"),
            Self::At(index) => write!(f, "{index}"),
        }
    }
}

impl<'de> Deserialize<'de> for Member {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MemberVisitor;

        impl Visitor<'_> for MemberVisitor {
            type Value = Member;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "\"first\", \"last\", or an index from 0 to {}",
                    MAX_MEMBERS.saturating_sub(1)
                )
            }

            fn visit_i64<E: de::Error>(self, n: i64) -> Result<Member, E> {
                u8::try_from(n)
                    .ok()
                    .filter(|&index| index < MAX_MEMBERS)
                    .map(Member::At)
                    .ok_or_else(|| E::invalid_value(Unexpected::Signed(n), &self))
            }

            fn visit_u64<E: de::Error>(self, n: u64) -> Result<Member, E> {
                match i64::try_from(n) {
                    Ok(n) => self.visit_i64(n),
                    Err(_) => Err(E::invalid_value(Unexpected::Unsigned(n), &self)),
                }
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<Member, E> {
                match s {
                    "first" => Ok(Member::First),
                    "last" => Ok(Member::Last),
                    _ => Err(E::invalid_value(Unexpected::Str(s), &self)),
                }
            }
        }

        deserializer.deserialize_any(MemberVisitor)
    }
}

/// A rank in a group's draw, 1 for the member drawn first, at most the most members a group can
/// have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "i64")]
pub(crate) struct Rank(NonZeroU8);

impl Rank {
    /// The member's index in the group's draw, from 0.
    fn index(self) -> usize {
        usize::from(self.0.get()).saturating_sub(1)
    }
}

impl TryFrom<i64> for Rank {
    type Error = RankError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|&n| n <= MAX_MEMBERS)
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or(RankError(value))
    }
}

impl fmt::Display for Rank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A rank outside 1 to the most members a group can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("drawn is a rank from 1 to {MAX_MEMBERS}, got {0}")]
pub(crate) struct RankError(i64);

/// A node a table names, as the scenario writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NodeRef {
    /// A `[[nodes]]` entry, by its ID.
    Node(NodeId),
    /// A named group's member, by its place in the group.
    Member {
        /// The group.
        group: GroupName,
        /// Its place.
        member: Member,
    },
    /// A named group's member, by its rank in the run's draw.
    Drawn {
        /// The group.
        group: GroupName,
        /// Its rank.
        rank: Rank,
    },
}

impl fmt::Display for NodeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(node) => write!(f, "node {node}"),
            Self::Member { group, member } => write!(f, "{group} member {member}"),
            Self::Drawn { group, rank } => write!(f, "{group} drawn {rank}"),
        }
    }
}

/// An entry of a list of senders, as the scenario writes it: one node, or every member of a named
/// group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SenderRef {
    /// One node.
    One(NodeRef),
    /// Every member of the group, in ID order.
    Every(GroupName),
}

/// A table of a target as serde reads it: its group, and its place or rank, if any.
struct GroupTable {
    group: GroupName,
    which: Option<Which>,
}

/// A member of a group by its place or its rank.
enum Which {
    Member(Member),
    Drawn(Rank),
}

/// Reads `{ group, member }`, `{ group, drawn }` or `{ group }`: each key once, no other key, and
/// `member` and `drawn` not both.
fn group_table<'de, A: MapAccess<'de>>(mut map: A) -> Result<GroupTable, A::Error> {
    let mut group = None;
    let mut which = None;
    while let Some(key) = map.next_key::<String>()? {
        match key.as_str() {
            "group" if group.is_none() => group = Some(map.next_value::<GroupName>()?),
            "member" if which.is_none() => which = Some(Which::Member(map.next_value()?)),
            "drawn" if which.is_none() => which = Some(Which::Drawn(map.next_value()?)),
            "group" => return Err(de::Error::duplicate_field("group")),
            "member" | "drawn" => {
                return Err(de::Error::custom(
                    "a target names a member or a draw, not both",
                ));
            }
            other => {
                return Err(de::Error::unknown_field(
                    other,
                    &["group", "member", "drawn"],
                ));
            }
        }
    }
    let group = group.ok_or_else(|| de::Error::missing_field("group"))?;
    Ok(GroupTable { group, which })
}

/// The member `{ group, member }` or `{ group, drawn }` names, read from its table.
///
/// # Errors
/// The table's error: an unknown or repeated key, no group, both a member and a draw, or neither.
pub(crate) fn member_of_table<'de, A: MapAccess<'de>>(map: A) -> Result<NodeRef, A::Error> {
    group_table(map)?.member()
}

impl GroupTable {
    /// The member it names.
    fn member<E: de::Error>(self) -> Result<NodeRef, E> {
        let Self { group, which } = self;
        match which {
            Some(Which::Member(member)) => Ok(NodeRef::Member { group, member }),
            Some(Which::Drawn(rank)) => Ok(NodeRef::Drawn { group, rank }),
            None => Err(E::custom(format!(
                "{{ group = \"{group}\" }} is every member, only in a list of senders: one node \
                 is {{ group, member }} or {{ group, drawn }}"
            ))),
        }
    }
}

/// The serde visitor of a [`NodeRef`] or a [`SenderRef`].
struct RefVisitor<T>(PhantomData<T>);

/// What [`RefVisitor`] reads into: a node, or a sender.
trait FromRef: Sized {
    /// What its errors say it takes.
    const EXPECTING: &'static str;

    /// The value of a node ID.
    fn of_node(node: NodeId) -> Self;

    /// The value of a group's table.
    fn of_table<E: de::Error>(table: GroupTable) -> Result<Self, E>;
}

impl FromRef for NodeRef {
    const EXPECTING: &'static str =
        "a node ID, or a group's member as { group, member } or { group, drawn }";

    fn of_node(node: NodeId) -> Self {
        Self::Node(node)
    }

    fn of_table<E: de::Error>(table: GroupTable) -> Result<Self, E> {
        table.member()
    }
}

impl FromRef for SenderRef {
    const EXPECTING: &'static str = "a node ID, a group's member as { group, member } or \
         { group, drawn }, or every member as { group }";

    fn of_node(node: NodeId) -> Self {
        Self::One(NodeRef::Node(node))
    }

    fn of_table<E: de::Error>(table: GroupTable) -> Result<Self, E> {
        match table.which {
            None => Ok(Self::Every(table.group)),
            Some(_) => table.member().map(Self::One),
        }
    }
}

impl<'de, T: FromRef> Visitor<'de> for RefVisitor<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(T::EXPECTING)
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<T, E> {
        NodeId::try_from(n)
            .ok()
            .map(T::of_node)
            .ok_or_else(|| E::invalid_value(Unexpected::Signed(n), &self))
    }

    fn visit_u64<E: de::Error>(self, n: u64) -> Result<T, E> {
        match i64::try_from(n) {
            Ok(n) => self.visit_i64(n),
            Err(_) => Err(E::invalid_value(Unexpected::Unsigned(n), &self)),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::of_table(group_table(map)?)
    }
}

impl<'de> Deserialize<'de> for NodeRef {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(RefVisitor(PhantomData))
    }
}

impl<'de> Deserialize<'de> for SenderRef {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(RefVisitor(PhantomData))
    }
}

/// Why a table's target names no node of a run.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum TargetProblem {
    /// A node ID that is not one of the `[[nodes]]`.
    #[error(
        "node {0} is not one of the [[nodes]]: a group's member is {{ group, member }} or \
         {{ group, drawn }}"
    )]
    NotANode(NodeId),
    /// A group the scenario does not name.
    #[error("no group is named {0}")]
    NotAGroup(GroupName),
    /// A place the group has no member at, in this run.
    #[error("group {group} has {members} member(s): none is member {member}")]
    NoMember {
        /// The group.
        group: GroupName,
        /// The place.
        member: Member,
        /// Its members in the run.
        members: usize,
    },
    /// A rank beyond the group's members, in this run.
    #[error("group {group} has {members} member(s): none is drawn {rank}")]
    TooFewToDraw {
        /// The group.
        group: GroupName,
        /// The rank.
        rank: Rank,
        /// Its members in the run.
        members: usize,
    },
}

impl TargetProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotANode(_) => "not-a-node",
            Self::NotAGroup(_) => "not-a-group",
            Self::NoMember { .. } => "no-member",
            Self::TooFewToDraw { .. } => "too-few-to-draw",
        }
    }
}

/// `members` in their group's draw in the run of `seed`: by each node's score, the highest first,
/// the lower ID first on a tie.
pub(crate) fn drawn(seed: Seed, members: &[NodeId]) -> Vec<NodeId> {
    let mut scored: Vec<(u64, NodeId)> = members
        .iter()
        .map(|&node| (Stream::new(seed, Purpose::Draw(node)).score(), node))
        .collect();
    rank_by_score(&mut scored);
    scored.into_iter().map(|(_, node)| node).collect()
}

/// Puts `scored` nodes in their draw's order: the highest score first, the lower ID first on a tie.
fn rank_by_score(scored: &mut [(u64, NodeId)]) {
    scored.sort_by_key(|&(score, node)| (Reverse(score), node));
}

/// What resolves a table's targets in a run.
pub(crate) trait Resolve {
    /// The node `target` names.
    ///
    /// # Errors
    /// [`TargetProblem`] when it names none.
    fn node(&mut self, target: &NodeRef) -> Result<NodeId, TargetProblem>;

    /// The nodes `senders` name, in their order.
    ///
    /// # Errors
    /// [`TargetProblem`] for the first that names none.
    fn senders(&mut self, senders: &[SenderRef]) -> Result<Vec<NodeId>, TargetProblem>;
}

/// A run's group members as its tables' targets see them: which IDs are members, and each named
/// group's members in ID order, with the run's seed for the draws.
#[derive(Debug, Clone)]
pub(crate) struct Roster<'a> {
    /// Every group's members, named or not, ascending.
    members: Vec<NodeId>,
    groups: BTreeMap<&'a GroupName, Vec<NodeId>>,
    seed: Seed,
}

impl<'a> Roster<'a> {
    /// The roster of a run whose groups have `members`, with each named group's in `groups`, in the
    /// run of `seed`.
    pub(crate) fn new(
        members: impl IntoIterator<Item = NodeId>,
        groups: impl IntoIterator<Item = (&'a GroupName, Vec<NodeId>)>,
        seed: Seed,
    ) -> Self {
        let sorted = |mut ids: Vec<NodeId>| {
            ids.sort_unstable();
            ids
        };
        Self {
            members: sorted(members.into_iter().collect()),
            groups: groups
                .into_iter()
                .map(|(name, members)| (name, sorted(members)))
                .collect(),
            seed,
        }
    }

    /// A group's members, in ID order.
    fn members(&self, group: &GroupName) -> Result<&[NodeId], TargetProblem> {
        self.groups
            .get(group)
            .map(Vec::as_slice)
            .ok_or_else(|| TargetProblem::NotAGroup(group.clone()))
    }

    /// The node `target` names in the run. A node ID is a `[[nodes]]` entry's, never a group
    /// member's; one that is no node of the run is left for the table's own check, which reports
    /// it with the table's other problems.
    ///
    /// # Errors
    /// [`TargetProblem`] when it names none: a member's ID, a group the scenario does not name, or
    /// a place or rank beyond the group's members.
    pub(crate) fn node(&self, target: &NodeRef) -> Result<NodeId, TargetProblem> {
        match target {
            NodeRef::Node(node) => {
                if self.members.binary_search(node).is_ok() {
                    Err(TargetProblem::NotANode(*node))
                } else {
                    Ok(*node)
                }
            }
            NodeRef::Member { group, member } => {
                let members = self.members(group)?;
                member
                    .index(members.len())
                    .and_then(|i| members.get(i).copied())
                    .ok_or_else(|| TargetProblem::NoMember {
                        group: group.clone(),
                        member: *member,
                        members: members.len(),
                    })
            }
            NodeRef::Drawn { group, rank } => {
                let members = self.members(group)?;
                drawn(self.seed, members)
                    .get(rank.index())
                    .copied()
                    .ok_or_else(|| TargetProblem::TooFewToDraw {
                        group: group.clone(),
                        rank: *rank,
                        members: members.len(),
                    })
            }
        }
    }
}

/// Resolves a run's tables in its [`Roster`], and records each group member a table names, in the
/// order the tables name them, once.
#[derive(Debug)]
pub(crate) struct Resolver<'r, 'a> {
    roster: &'r Roster<'a>,
    named: Vec<(NodeRef, NodeId)>,
}

impl<'r, 'a> Resolver<'r, 'a> {
    /// None named yet.
    pub(crate) const fn new(roster: &'r Roster<'a>) -> Self {
        Self {
            roster,
            named: Vec::new(),
        }
    }

    /// Each group member the tables named, with its node, in order.
    pub(crate) fn into_named(self) -> Vec<(NodeRef, NodeId)> {
        self.named
    }
}

impl Resolve for Resolver<'_, '_> {
    fn node(&mut self, target: &NodeRef) -> Result<NodeId, TargetProblem> {
        let node = self.roster.node(target)?;
        let member = match target {
            NodeRef::Node(_) => false,
            NodeRef::Member { .. } | NodeRef::Drawn { .. } => true,
        };
        if member && !self.named.iter().any(|(named, _)| named == target) {
            self.named.push((target.clone(), node));
        }
        Ok(node)
    }

    fn senders(&mut self, senders: &[SenderRef]) -> Result<Vec<NodeId>, TargetProblem> {
        let mut nodes = Vec::with_capacity(senders.len());
        for sender in senders {
            match sender {
                SenderRef::One(target) => nodes.push(self.node(target)?),
                SenderRef::Every(group) => {
                    nodes.extend_from_slice(self.roster.members(group)?);
                }
            }
        }
        Ok(nodes)
    }
}

#[cfg(test)]
mod tests;
