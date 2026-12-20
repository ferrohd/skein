// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A list with at least one element. The first element is stored apart from the rest, so an
//! empty list cannot be represented and [`NonEmpty::first`] needs no `Option`.

use std::iter::{Chain, Once, once};
use std::num::NonZeroUsize;
use std::{slice, vec};

/// A list with at least one element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NonEmpty<T> {
    head: T,
    tail: Vec<T>,
}

impl<T> NonEmpty<T> {
    /// A list of `head` followed by `tail`.
    pub const fn new(head: T, tail: Vec<T>) -> Self {
        Self { head, tail }
    }

    /// The list of one element.
    pub const fn one(head: T) -> Self {
        Self::new(head, Vec::new())
    }

    /// The list, if `items` has an element.
    pub fn from_vec(items: Vec<T>) -> Option<Self> {
        let mut items = items.into_iter();
        let head = items.next()?;
        Some(Self {
            head,
            tail: items.collect(),
        })
    }

    /// The first element.
    pub const fn first(&self) -> &T {
        &self.head
    }

    /// The elements after the first.
    pub fn rest(&self) -> &[T] {
        &self.tail
    }

    /// The number of elements.
    pub const fn count(&self) -> NonZeroUsize {
        NonZeroUsize::MIN.saturating_add(self.tail.len())
    }

    /// The elements in order.
    pub fn iter(&self) -> Iter<'_, T> {
        once(&self.head).chain(&self.tail)
    }

    /// Swaps the elements at positions `a` and `b` (0 is the first element).
    ///
    /// # Panics
    /// If a position is not below [`Self::count`].
    pub fn swap(&mut self, a: usize, b: usize) {
        let (low, high) = (a.min(b), a.max(b));
        assert!(
            high < self.count().get(),
            "position {high} outside a list of {}",
            self.count()
        );
        // Position 0 is `head`; position n > 0 is `tail[n - 1]`.
        match (low.checked_sub(1), high.checked_sub(1)) {
            _ if low == high => {}
            (None, Some(high)) => std::mem::swap(&mut self.head, &mut self.tail[high]),
            (Some(low), Some(high)) => self.tail.swap(low, high),
            // `high` is 0 only when `low` is too, which the first arm takes.
            (_, None) => {}
        }
    }
}

/// Both values, or every error of the two in order: checks that report all their failures at once.
///
/// # Errors
/// The errors of `a` followed by those of `b`, if either failed.
pub fn both<A, B, E>(
    a: Result<A, NonEmpty<E>>,
    b: Result<B, NonEmpty<E>>,
) -> Result<(A, B), NonEmpty<E>> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(errors), Ok(_)) | (Ok(_), Err(errors)) => Err(errors),
        (Err(mut errors), Err(more)) => {
            errors.tail.extend(more);
            Err(errors)
        }
    }
}

/// Borrowing iterator of a [`NonEmpty`].
pub type Iter<'a, T> = Chain<Once<&'a T>, slice::Iter<'a, T>>;

impl<'a, T> IntoIterator for &'a NonEmpty<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> IntoIterator for NonEmpty<T> {
    type Item = T;
    type IntoIter = Chain<Once<T>, vec::IntoIter<T>>;

    fn into_iter(self) -> Self::IntoIter {
        once(self.head).chain(self.tail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_vec_is_not_a_list() {
        assert_eq!(NonEmpty::<u8>::from_vec(Vec::new()), None);
    }

    #[test]
    fn elements_keep_their_order() {
        let list = NonEmpty::from_vec(vec![3, 1, 2]).expect("non-empty");
        assert_eq!(*list.first(), 3);
        assert_eq!(list.rest(), [1, 2]);
        assert_eq!(list.count().get(), 3);
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!(list.into_iter().collect::<Vec<_>>(), [3, 1, 2]);
    }

    #[test]
    fn swaps_work_across_the_first_element() {
        for (a, b, expected) in [
            (0, 0, [0, 1, 2]),
            (0, 2, [2, 1, 0]),
            (2, 0, [2, 1, 0]),
            (1, 2, [0, 2, 1]),
            (1, 1, [0, 1, 2]),
        ] {
            let mut list = NonEmpty::new(0, vec![1, 2]);
            list.swap(a, b);
            assert_eq!(
                list.iter().copied().collect::<Vec<_>>(),
                expected,
                "swap({a}, {b})"
            );
        }
    }

    #[test]
    fn both_keeps_every_error_in_order() {
        type Checked = Result<u8, NonEmpty<char>>;
        let ok = |n| -> Checked { Ok(n) };
        let err =
            |e: &[char]| -> Checked { Err(NonEmpty::from_vec(e.to_vec()).expect("non-empty")) };
        for (a, b, expected) in [
            (ok(1), ok(2), Ok((1, 2))),
            (err(&['a']), ok(2), Err(vec!['a'])),
            (ok(1), err(&['b', 'c']), Err(vec!['b', 'c'])),
            (err(&['a', 'b']), err(&['c']), Err(vec!['a', 'b', 'c'])),
        ] {
            let case = format!("{a:?} and {b:?}");
            let errors = |e: NonEmpty<char>| e.into_iter().collect::<Vec<_>>();
            assert_eq!(both(a, b).map_err(errors), expected, "{case}");
        }
    }

    #[test]
    #[should_panic(expected = "outside a list of 3")]
    fn a_swap_outside_the_list_panics() {
        NonEmpty::new(0, vec![1, 2]).swap(0, 3);
    }
}
