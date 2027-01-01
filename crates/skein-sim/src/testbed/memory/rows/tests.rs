// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the memory's files.

use std::fs;

use skein_common::testing::node_id;

use super::*;
use crate::testbed::memory::Bytes;

#[tokio::test]
async fn each_file_has_its_header_and_rows_in_whole_bytes_at_their_times() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_micros(12_345_678);
    for row in [
        MemoryRow::Container {
            t,
            node: node_id(4),
            memory: ContainerMemory {
                current: Bytes::new(61_440_000),
                peak: Bytes::new(98_304_000),
                anon: Bytes::new(20_480_000),
                file: Bytes::new(30_720_000),
                shmem: Bytes::new(4_096),
                kernel: Bytes::new(10_240_000),
            },
        },
        MemoryRow::Host {
            t,
            memory: HostMemory {
                total: Bytes::new(12_000_000_000),
                available: Bytes::new(9_000_000_000),
            },
        },
    ] {
        rows.send(row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    let read = |name: &str| fs::read_to_string(dir.path().join(name)).expect("a file");
    assert_eq!(
        read("memory.csv"),
        "t_s,node,current_bytes,peak_bytes,anon_bytes,file_bytes,shmem_bytes,kernel_bytes\n\
         12.345678,4,61440000,98304000,20480000,30720000,4096,10240000\n"
    );
    assert_eq!(
        read("simhost.csv"),
        "t_s,mem_total_bytes,mem_available_bytes\n12.345678,12000000000,9000000000\n"
    );
}
