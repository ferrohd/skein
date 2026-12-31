// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the datagrams' header.

use proptest::prelude::*;
use rstest::rstest;

use super::*;

proptest! {
    #[test]
    fn a_header_reads_back_as_written_whatever_follows_it(
        flow in any::<u32>(),
        seq in any::<u64>(),
        nanos in any::<u64>(),
        tail in proptest::collection::vec(any::<u8>(), 0..64),
    ) {
        let header = Header {
            flow: FlowIndex::from(flow),
            seq,
            sent: Duration::from_nanos(nanos),
        };
        let mut datagram = vec![0; HEADER];
        datagram.extend(&tail);
        header.write(datagram.first_chunk_mut().expect("the header's slot"));
        prop_assert_eq!(Header::read(&datagram), Some(header));
        prop_assert_eq!(&datagram[HEADER..], &tail[..]);
    }
}

#[test]
fn the_header_is_big_endian_after_the_magic() {
    let mut datagram = [0xff; 30];
    let header = Header {
        flow: FlowIndex::from(2),
        seq: 0x0102_0304_0506_0708,
        sent: Duration::from_millis(1500),
    };
    header.write(datagram.first_chunk_mut().expect("the header's slot"));
    assert_eq!(
        header.raw().as_bytes(),
        &datagram[..HEADER],
        "as its layout"
    );
    assert_eq!(
        datagram,
        [
            b'S', b'K', b'T', b'1', 0, 0, 0, 2, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 0x59, 0x68,
            0x2f, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff
        ]
    );
}

#[test]
fn a_datagram_too_short_or_without_the_magic_is_not_a_flows() {
    let mut datagram = [0; HEADER];
    Header {
        flow: FlowIndex::from(0),
        seq: 1,
        sent: Duration::ZERO,
    }
    .write(&mut datagram);
    assert!(Header::read(&datagram).is_some());
    assert_eq!(Header::read(&datagram[..HEADER - 1]), None, "too short");
    let mut other = datagram;
    other[0] = b'X';
    assert_eq!(Header::read(&other), None, "not the magic");
}

#[rstest]
#[case::the_smallest_just_the_header(24)]
#[case::the_probes(64)]
#[case::the_largest(1472)]
fn a_datagram_a_flow_sends_is_its_size_the_header_then_zeros(#[case] bytes: i64) {
    let size = DatagramSize::try_from(bytes).expect("a datagram size");
    let header = Header {
        flow: FlowIndex::from(3),
        seq: 7,
        sent: Duration::from_millis(250),
    };
    let mut datagram = Outgoing::new(size);
    let sent = datagram.with(header);
    assert_eq!(sent.len(), usize::from(size.get()));
    assert_eq!(Header::read(sent), Some(header));
    assert!(sent[HEADER..].iter().all(|&byte| byte == 0), "{sent:?}");
    // The next one's header replaces it.
    let next = Header { seq: 8, ..header };
    assert_eq!(Header::read(datagram.with(next)), Some(next));
}
