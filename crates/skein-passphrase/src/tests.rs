// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the mesh passphrase: its file's content, its secrecy, and its file's read.

use std::path::Path;

use proptest::prelude::*;
use rstest::rstest;

use super::*;

/// The passphrase `content` makes, as its text's bytes.
fn passphrase_of(content: &[u8]) -> Result<Vec<u8>, PassphraseError> {
    Passphrase::from_file_content(content).map(|p| p.expose_secret().as_bytes().to_vec())
}

/// `n` times the byte `b`, then `ending`.
fn repeated(b: u8, n: usize, ending: &[u8]) -> Vec<u8> {
    let mut content = vec![b; n];
    content.extend_from_slice(ending);
    content
}

/// ADR-076: 8–63 printable ASCII characters (0x20–0x7E); ADR-077: one trailing `\n` or `\r\n`
/// removed, everything else counts. Each boundary has a case on either side, so a range that
/// loses its last value fails one.
#[rstest]
#[case::no_newline(b"correct horse".to_vec(), Ok(b"correct horse".to_vec()))]
#[case::one_newline(b"correct horse\n".to_vec(), Ok(b"correct horse".to_vec()))]
#[case::one_crlf(b"correct horse\r\n".to_vec(), Ok(b"correct horse".to_vec()))]
#[case::spaces_count(b" spaced  ".to_vec(), Ok(b" spaced  ".to_vec()))]
#[case::a_second_newline(b"correct horse\n\n".to_vec(), Err(PassphraseError::NotPrintableAscii))]
#[case::a_lone_cr(b"correct horse\r".to_vec(), Err(PassphraseError::NotPrintableAscii))]
#[case::short(b"short".to_vec(), Err(PassphraseError::WrongLength(5)))]
#[case::not_ascii("pässphrase".as_bytes().to_vec(), Err(PassphraseError::NotPrintableAscii))]
#[case::empty(Vec::new(), Err(PassphraseError::WrongLength(0)))]
#[case::a_newline_alone(b"\n".to_vec(), Err(PassphraseError::WrongLength(0)))]
#[case::seven_characters(repeated(b'a', 7, b""), Err(PassphraseError::WrongLength(7)))]
#[case::eight_characters(repeated(b'a', 8, b""), Ok(repeated(b'a', 8, b"")))]
#[case::sixty_three_characters(repeated(b'a', 63, b""), Ok(repeated(b'a', 63, b"")))]
#[case::sixty_four_characters(repeated(b'a', 64, b""), Err(PassphraseError::WrongLength(64)))]
#[case::seven_characters_and_a_newline(
    repeated(b'a', 7, b"\n"),
    Err(PassphraseError::WrongLength(7))
)]
#[case::sixty_three_characters_and_crlf(repeated(b'a', 63, b"\r\n"), Ok(repeated(b'a', 63, b"")))]
#[case::sixty_four_characters_and_a_newline(
    repeated(b'a', 64, b"\n"),
    Err(PassphraseError::WrongLength(64))
)]
#[case::sixty_five_characters(repeated(b'a', 65, b""), Err(PassphraseError::WrongLength(65)))]
#[case::sixty_four_characters_and_crlf(repeated(b'a', 64, b"\r\n"), Err(PassphraseError::TooLong))]
#[case::longer_than_a_file_with_a_byte_outside(
    repeated(0x7f, 66, b""),
    Err(PassphraseError::TooLong)
)]
#[case::byte_0x1f(b"correct\x1fhorse".to_vec(), Err(PassphraseError::NotPrintableAscii))]
#[case::byte_0x20(b"correct\x20horse".to_vec(), Ok(b"correct horse".to_vec()))]
#[case::byte_0x7e(b"correct\x7ehorse".to_vec(), Ok(b"correct~horse".to_vec()))]
#[case::byte_0x7f(b"correct\x7fhorse".to_vec(), Err(PassphraseError::NotPrintableAscii))]
fn a_file_content_is_a_passphrase_of_8_to_63_printable_characters_and_at_most_one_line_ending(
    #[case] content: Vec<u8>,
    #[case] expected: Result<Vec<u8>, PassphraseError>,
) {
    assert_eq!(passphrase_of(&content), expected);
}

/// A content near a passphrase file's: printable ASCII, its ends more often than the rest, perhaps
/// one byte replaced by one next to its range, a line ending's or any, then an ending that
/// is stripped or is not. Its length reaches past the longest file, 63 characters and `\r\n`.
fn near_a_passphrase() -> impl Strategy<Value = Vec<u8>> {
    let printable = prop_oneof![6 => b' '..=b'~', 1 => prop::sample::select(vec![0x20_u8, 0x7e])];
    let replacement = prop_oneof![
        prop::sample::select(vec![0x1f_u8, 0x7f, b'\r', b'\n']),
        any::<u8>(),
    ];
    (
        prop::collection::vec(printable, 0..=70),
        prop::option::of((any::<prop::sample::Index>(), replacement)),
        prop::sample::select(vec![&b""[..], b"\n", b"\r\n", b"\r", b"\n\n", b"\n\r"]),
    )
        .prop_map(|(mut content, replaced, ending)| {
            if let Some((at, byte)) = replaced
                && !content.is_empty()
            {
                let i = at.index(content.len());
                content[i] = byte;
            }
            content.extend_from_slice(ending);
            content
        })
}

/// Whether `text` is a passphrase's by ADR-076 alone: 8–63 printable ASCII characters.
fn is_passphrase_text(text: &[u8]) -> bool {
    (8..=63).contains(&text.len()) && text.iter().all(|&b| b == b' ' || b.is_ascii_graphic())
}

proptest! {
    /// ADR-076 and ADR-077: a content is a passphrase exactly when it is a passphrase's text
    /// followed by nothing, `\n` or `\r\n`, and the passphrase is that text.
    #[test]
    fn a_content_is_a_passphrase_exactly_when_it_is_its_text_and_at_most_one_line_ending(
        content in near_a_passphrase(),
    ) {
        let text = [&b""[..], b"\n", b"\r\n"]
            .into_iter()
            .filter_map(|newline| content.strip_suffix(newline))
            .find(|text| is_passphrase_text(text));
        let passphrase = passphrase_of(&content).ok();
        prop_assert_eq!(passphrase.as_deref(), text);
    }

    /// The read's bound cannot be seen (ADR-224): a file, read no further than one byte past the
    /// longest passphrase file, gives what its whole content gives. Its two halves are near a
    /// passphrase's, so a file longer than the bound is mostly printable, and a bound that showed
    /// (a count of the bytes read, a byte past it that decides) would fail it.
    #[test]
    fn a_file_read_to_its_bound_gives_what_its_whole_content_gives(
        (head, tail) in (near_a_passphrase(), near_a_passphrase()),
    ) {
        let file = [head, tail].concat();
        let content = FileContent::read_from(file.as_slice()).expect("an in-memory read");
        prop_assert_eq!(passphrase_of(content.as_bytes()), passphrase_of(&file));
    }
}

#[test]
fn passphrase_debug_output_hides_the_secret() {
    let p = Passphrase::from_file_content(b"correct horse").expect("valid");
    assert_eq!(format!("{p:?}"), "Passphrase(<redacted>)");
}

#[rstest]
#[case::the_same_text(b"correct horse", b"correct horse\n", true)]
#[case::another_text(b"correct horse", b"correct mouse", false)]
#[case::a_longer_text(b"correct horse", b"correct horses", false)]
#[case::a_different_case(b"correct horse", b"Correct horse", false)]
fn passphrases_are_the_same_when_their_texts_are(
    #[case] a: &[u8],
    #[case] b: &[u8],
    #[case] same: bool,
) {
    let read = |content| Passphrase::from_file_content(content).expect("valid");
    let (a, b) = (read(a), read(b));
    assert_eq!((a.is_same_as(&b), b.is_same_as(&a)), (same, same));
    assert!(a.is_same_as(&a));
}

#[test]
fn a_passphrase_is_wiped_as_it_is_dropped() {
    let mut p = Passphrase::from_file_content(b"correct horse\n").expect("valid");
    assert_eq!(
        p.0.capacity(),
        "correct horse".len(),
        "filled without growing"
    );
    p.wipe();
    assert_eq!(p.expose_secret(), "");
}

/// `$t` is never copied: it is not `Clone`. This does not compile if it is: both impls would
/// apply. A macro, as the ambiguity needs the concrete type.
macro_rules! assert_not_clone {
    ($t:ty) => {
        const _: () = {
            trait AmbiguousIfClone<A> {
                const NEVER_COPIED: () = ();
            }
            impl<T> AmbiguousIfClone<()> for T {}
            impl<T: Clone> AmbiguousIfClone<u8> for T {}
            let () = <$t as AmbiguousIfClone<_>>::NEVER_COPIED;
        };
    };
}

assert_not_clone!(Passphrase);
assert_not_clone!(FileContent);

#[test]
fn a_file_contents_debug_output_hides_it() {
    let content = FileContent::read_from(&b"correct horse\n"[..]).expect("read");
    assert_eq!(format!("{content:?}"), "FileContent(<redacted>)");
}

/// Where the bytes of a freed heap block start that glibc's `free` leaves alone: it writes its
/// free-list links over the block's first two words (`tcache_entry`'s `next` and `key`, or a bin's
/// `fd` and `bk`; `malloc/malloc.c`).
const UNTOUCHED_FROM: usize = 16;
/// How many: up to the last word of [`FileContent`]'s block, 72 usable bytes for its 66, which may
/// become the next block's `prev_size` (`malloc/malloc.c`).
const UNTOUCHED_LEN: usize = 48;

#[test]
fn a_file_contents_buffer_holds_zeros_once_the_content_is_dropped() {
    let content = FileContent::read_from(&[b'a'; 66][..]).expect("read");
    let block = content.as_bytes().as_ptr().addr();
    // On the stack, and the file below opens without the heap, so nothing takes the freed block
    // before it is read.
    let mut freed = [0xff_u8; UNTOUCHED_LEN];
    drop(content);
    // Memory the allocator took back, which no safe Rust reads: through the kernel's view of it.
    let mem = std::fs::File::open("/proc/self/mem").expect("this process's memory");
    let at = block
        .checked_add(UNTOUCHED_FROM)
        .and_then(|at| u64::try_from(at).ok())
        .expect("an address");
    std::os::unix::fs::FileExt::read_exact_at(&mem, &mut freed, at).expect("the freed block");
    assert_eq!(freed, [0; UNTOUCHED_LEN]);
}

/// A source that gives one byte a read, after a read interrupted by a signal (`EINTR`), as a pipe
/// or a slow file system may.
struct Trickle<'a> {
    rest: &'a [u8],
    interrupted: bool,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.interrupted = !self.interrupted;
        if self.interrupted {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let (Some(first), Some(slot)) = (self.rest.split_off_first(), buf.first_mut()) else {
            return Ok(0);
        };
        *slot = *first;
        Ok(1)
    }
}

/// The longest passphrase file is 65 bytes, 63 characters (ADR-076) and `\r\n` (ADR-077): a read
/// stops one byte past it, at 66.
#[rstest]
#[case::empty(0, 0)]
#[case::a_passphrase_and_a_newline(14, 14)]
#[case::the_longest_file(65, 65)]
#[case::one_byte_more(66, 66)]
#[case::a_mebibyte(1 << 20, 66)]
fn a_source_is_read_until_its_end_or_the_bound(#[case] length: usize, #[case] read: usize) {
    let mut source = io::repeat(b'a').take(u64::try_from(length).expect("small"));
    let content = FileContent::read_from(&mut source).expect("read");
    assert_eq!(content.as_bytes(), vec![b'a'; read]);
    assert_eq!(
        source.limit(),
        u64::try_from(length.saturating_sub(read)).expect("small"),
        "nothing read past the bound"
    );
}

/// A source that claims to have given one byte more than the buffer holds, against `Read`'s
/// contract.
struct Overclaiming;

impl Read for Overclaiming {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        buf.fill(b'a');
        Ok(buf.len().saturating_add(1))
    }
}

#[test]
fn a_source_that_claims_more_than_the_buffer_fills_it_and_no_more() {
    let content = FileContent::read_from(Overclaiming).expect("read");
    assert_eq!(content.as_bytes(), [b'a'; 66]);
}

#[test]
fn a_source_that_gives_a_byte_a_read_and_is_interrupted_is_read_whole() {
    let source = Trickle {
        rest: b"correct horse\n",
        interrupted: false,
    };
    let content = FileContent::read_from(source).expect("read");
    assert_eq!(content.as_bytes(), b"correct horse\n");
}

#[test]
fn the_file_is_read_as_it_is_none_is_no_file_and_any_other_failure_an_error() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    let path = dir.join("mesh-passphrase");
    let read_back = |path: &Path| {
        read(path)
            .map(|content| content.map(|content| content.as_bytes().to_vec()))
            .map_err(|e| e.kind())
    };
    assert_eq!(read_back(&path), Ok(None), "no file: a fresh node");
    std::fs::write(&path, "correct horse\n").expect("write");
    assert_eq!(
        read_back(&path),
        Ok(Some(b"correct horse\n".to_vec())),
        "the content, newline and all"
    );
    assert_eq!(read_back(dir), Err(io::ErrorKind::IsADirectory));
}

#[test]
fn a_file_longer_than_any_passphrase_file_is_read_to_its_bound_and_refused_on_its_length() {
    let tmp = tempfile::tempdir().expect("a directory");
    let path = tmp.path().join("mesh-passphrase");
    // 67 bytes: the read keeps 66 and leaves the last unread.
    let file = repeated(b'a', 67, b"");
    std::fs::write(&path, &file).expect("write");
    let content = read(&path).expect("read").expect("a file");
    assert_eq!(content.as_bytes(), repeated(b'a', 66, b""));
    assert_eq!(
        Passphrase::from_file_content(content.as_bytes()).map(|_| ()),
        Err(PassphraseError::TooLong)
    );
}
