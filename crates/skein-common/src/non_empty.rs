// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A list with at least one element: [`NonEmpty`] is `vec1::Vec1` (ADR-095). It keeps at least one
//! element through every operation, so [`NonEmpty::first`] needs no `Option`, and it reads as a
//! slice. [`both`] combines the errors of two checks.

pub use vec1::Vec1 as NonEmpty;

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
            errors.extend(more);
            Err(errors)
        }
    }
}

/// Our cases for the crate (ADR-081): what the code that uses a [`NonEmpty`] relies on.
#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::*;

    fn list(items: &[u8]) -> NonEmpty<u8> {
        NonEmpty::try_from_vec(items.to_vec()).expect("non-empty")
    }

    #[test]
    fn an_empty_vec_is_not_a_list() {
        assert!(NonEmpty::<u8>::try_from_vec(Vec::new()).is_err());
    }

    #[test]
    fn elements_keep_their_order() {
        let list = list(&[3, 1, 2]);
        assert_eq!(*list.first(), 3);
        assert_eq!(list[1..], [1, 2]);
        assert_eq!(list.len_nonzero(), NonZeroUsize::new(3).expect("3"));
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!((&list).into_iter().copied().collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!(list.into_iter().collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!(NonEmpty::new(7).len_nonzero(), NonZeroUsize::MIN);
    }

    /// `chan-seq-v1`'s shuffle swaps positions (ADR-078), the first one included.
    #[test]
    fn swaps_work_across_the_first_element() {
        for (a, b, expected) in [
            (0, 0, [0, 1, 2]),
            (0, 2, [2, 1, 0]),
            (2, 0, [2, 1, 0]),
            (1, 2, [0, 2, 1]),
            (1, 1, [0, 1, 2]),
        ] {
            let mut list = list(&[0, 1, 2]);
            list.swap(a, b);
            assert_eq!(list.as_slice(), expected, "swap({a}, {b})");
        }
    }

    #[test]
    fn both_keeps_every_error_in_order() {
        type Checked = Result<u8, NonEmpty<char>>;
        let ok = |n| -> Checked { Ok(n) };
        let err =
            |e: &[char]| -> Checked { Err(NonEmpty::try_from_vec(e.to_vec()).expect("non-empty")) };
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
    #[should_panic(expected = "index out of bounds")]
    fn a_swap_outside_the_list_panics() {
        list(&[0, 1, 2]).swap(0, 3);
    }
}
