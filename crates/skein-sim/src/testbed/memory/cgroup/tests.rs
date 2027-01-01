// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the memory's reads, from files the kernel wrote on simhost.

use rstest::rstest;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::memory::AccountErrorKind;

/// Node 1's container's `memory.current`, `memory.peak` and `memory.stat`, and simhost's
/// `/proc/meminfo`, as the kernel wrote them: recorded in the experiment `sim-scale` (Linux 7.4.0,
/// 2027-01-01) at 100 s of `typical` at 5 nodes, in a simhost of 4 vCPU and 11444 MiB.
const CURRENT_TEXT: &str = "27316224\n";
const PEAK_TEXT: &str = "33488896\n";
const STAT_TEXT: &str = "\
anon 12029952\n\
file 10248192\n\
kernel 4894720\n\
kernel_stack 327680\n\
pagetables 864256\n\
sec_pagetables 0\n\
percpu 268296\n\
sock 0\n\
vmalloc 397312\n\
shmem 995328\n\
zswap 0\n\
zswapped 0\n\
zswap_incomp 0\n\
file_mapped 3084288\n\
file_dirty 8192\n\
file_writeback 0\n\
swapcached 0\n\
anon_thp 0\n\
file_thp 0\n\
shmem_thp 0\n\
inactive_anon 0\n\
active_anon 12996608\n\
inactive_file 9281536\n\
active_file 0\n\
unevictable 0\n\
slab_reclaimable 1491136\n\
slab_unreclaimable 1458520\n\
slab 2949656\n\
hugetlb 0\n\
workingset_refault_anon 0\n\
workingset_refault_file 0\n\
workingset_activate_anon 0\n\
workingset_activate_file 0\n\
workingset_restore_anon 0\n\
workingset_restore_file 0\n\
workingset_nodereclaim 0\n\
pgdemote_kswapd 0\n\
pgdemote_direct 0\n\
pgdemote_khugepaged 0\n\
pgdemote_proactive 0\n\
pgsteal_kswapd 0\n\
pgsteal_direct 0\n\
pgsteal_khugepaged 0\n\
pgsteal_proactive 0\n\
pgscan_kswapd 0\n\
pgscan_direct 0\n\
pgscan_khugepaged 0\n\
pgscan_proactive 0\n\
pgrefill 0\n\
pgpromote_success 0\n\
pgscan 0\n\
pgsteal 0\n\
pswpin 0\n\
pswpout 0\n\
pgfault 146860\n\
pgmajfault 7\n\
pgactivate 0\n\
pgdeactivate 0\n\
pglazyfree 0\n\
pglazyfreed 0\n\
swpin_zero 0\n\
swpout_zero 0\n\
zswpin 0\n\
zswpout 0\n\
zswpwb 0\n\
thp_fault_alloc 0\n\
thp_collapse_alloc 0\n\
thp_swpout 0\n\
thp_swpout_fallback 0\n\
numa_pages_migrated 0\n\
numa_pte_updates 0\n\
numa_hint_faults 0\n";
const MEMINFO_TEXT: &str = "\
MemTotal:       11390144 kB\n\
MemFree:        10884632 kB\n\
MemAvailable:   10839952 kB\n\
Buffers:            3972 kB\n\
Cached:           191128 kB\n\
SwapCached:            0 kB\n\
Active:            84984 kB\n\
Inactive:         181748 kB\n\
Active(anon):      84984 kB\n\
Inactive(anon):        0 kB\n\
Active(file):          0 kB\n\
Inactive(file):   181748 kB\n\
Unevictable:        4000 kB\n\
Mlocked:               0 kB\n\
SwapTotal:             0 kB\n\
SwapFree:              0 kB\n\
Zswap:                 0 kB\n\
Zswapped:              0 kB\n\
Dirty:               284 kB\n\
Writeback:             0 kB\n\
AnonPages:         75672 kB\n\
Mapped:            64240 kB\n\
Shmem:             13488 kB\n\
KReclaimable:      22616 kB\n\
Slab:              91276 kB\n\
SReclaimable:      22616 kB\n\
SUnreclaim:        68660 kB\n\
KernelStack:        4560 kB\n\
PageTables:         6148 kB\n\
SecPageTables:         0 kB\n\
NFS_Unstable:          0 kB\n\
Bounce:                0 kB\n\
WritebackTmp:          0 kB\n\
CommitLimit:     5695072 kB\n\
Committed_AS:     370492 kB\n\
VmallocTotal:   34359738367 kB\n\
VmallocUsed:       28468 kB\n\
VmallocChunk:          0 kB\n\
Percpu:             4400 kB\n\
HardwareCorrupted:     0 kB\n\
AnonHugePages:         0 kB\n\
ShmemHugePages:        0 kB\n\
ShmemPmdMapped:        0 kB\n\
FileHugePages:         0 kB\n\
FilePmdMapped:         0 kB\n\
CmaTotal:              0 kB\n\
CmaFree:               0 kB\n\
Unaccepted:            0 kB\n\
Balloon:               0 kB\n\
GPUActive:             0 kB\n\
GPUReclaim:            0 kB\n\
HugePages_Total:       0\n\
HugePages_Free:        0\n\
HugePages_Rsvd:        0\n\
HugePages_Surp:        0\n\
Hugepagesize:       2048 kB\n\
Hugetlb:               0 kB\n\
DirectMap4k:      112480 kB\n\
DirectMap2M:     4265984 kB\n\
DirectMap1G:     8388608 kB\n";

/// `cgroup.events` of a cgroup that holds a live process, as Linux 6.18 writes it (a workstation's
/// `system.slice/acpid.service`, 2027-01-01), and of one that holds none.
const POPULATED_TEXT: &str = "populated 1\nfrozen 0\n";
const EMPTY_TEXT: &str = "populated 0\nfrozen 0\n";

/// What the recorded files hold.
const RECORDED: ContainerMemory = ContainerMemory {
    current: Bytes::new(27_316_224),
    peak: Bytes::new(33_488_896),
    anon: Bytes::new(12_029_952),
    file: Bytes::new(10_248_192),
    shmem: Bytes::new(995_328),
    kernel: Bytes::new(4_894_720),
};
/// What the recorded `meminfo` holds, in bytes: its KiB times 1024.
const RECORDED_HOST: HostMemory = HostMemory {
    total: Bytes::new(11_663_507_456),
    available: Bytes::new(11_100_110_848),
};

/// A slice under `root` with node `n`'s container's cgroup holding the recorded files, and
/// simhost's recorded `meminfo` beside it.
fn simhost(root: &Path, nodes: &[u8]) -> Cgroups {
    let slice = root.join("machine.slice");
    for &n in nodes {
        let cgroup = slice.join(format!("container@skein-{n}.service"));
        fs::create_dir_all(&cgroup).expect("a cgroup");
        for (name, text) in [
            (EVENTS, POPULATED_TEXT),
            (CURRENT, CURRENT_TEXT),
            (PEAK, PEAK_TEXT),
            (STAT, STAT_TEXT),
        ] {
            fs::write(cgroup.join(name), text).expect("a file");
        }
    }
    let meminfo = root.join("meminfo");
    fs::write(&meminfo, MEMINFO_TEXT).expect("meminfo");
    Cgroups::new(&slice, &meminfo)
}

#[tokio::test]
async fn a_containers_memory_is_read_from_its_units_cgroup_and_simhosts_from_meminfo() {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    assert_eq!(
        cgroups.container(node_id(4)).await.expect("read"),
        Some(RECORDED)
    );
    assert_eq!(cgroups.host().await.expect("read"), RECORDED_HOST);
    cgroups.check(&[node_id(4)]).expect("node 4's cgroup");
}

#[tokio::test]
async fn a_container_without_a_cgroup_has_no_memory_and_fails_the_check() {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    assert_eq!(cgroups.container(node_id(7)).await.expect("read"), None);
    let failed = cgroups.check(&[node_id(4), node_id(7), node_id(9)]);
    let Err(MemoryError::NoCgroup { node, path }) = &failed else {
        panic!("node 7 has no cgroup: {failed:?}");
    };
    assert_eq!(
        (*node, path.as_path()),
        (
            node_id(7),
            root.path()
                .join("machine.slice/container@skein-7.service")
                .as_path()
        ),
        "the first node without one"
    );
    assert_eq!(
        failed.map_err(|e| e.to_string()),
        Err(format!(
            "node 7's container has no cgroup with a live process at {}/machine.slice/\
             container@skein-7.service",
            root.path().display()
        ))
    );
}

#[rstest]
#[case::its_events(EVENTS)]
#[case::its_current(CURRENT)]
#[case::its_peak(PEAK)]
#[case::its_stat(STAT)]
#[tokio::test]
async fn a_cgroup_that_goes_away_between_its_reads_has_no_memory(#[case] gone: &str) {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    fs::remove_file(cgroups.cgroup(node_id(4)).join(gone)).expect("removed");
    assert_eq!(cgroups.container(node_id(4)).await.expect("read"), None);
}

#[tokio::test]
async fn a_file_that_cannot_be_read_is_a_read_that_failed_and_fails_the_check() {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    let stat = cgroups.cgroup(node_id(4)).join(STAT);
    fs::remove_file(&stat).expect("removed");
    fs::create_dir(&stat).expect("a directory in its place");
    let read = cgroups.container(node_id(4)).await;
    assert!(
        matches!(&read, Err(AccountError::Read { path, .. }) if *path == stat),
        "{read:?}"
    );
    assert_eq!(read.map_err(|e| e.kind()), Err(AccountErrorKind::Read));
    let failed = cgroups.check(&[node_id(4)]);
    assert!(
        matches!(
            failed,
            Err(MemoryError::Unreadable { node, source: AccountError::Read { .. } })
                if node == node_id(4)
        ),
        "{failed:?}"
    );
}

#[tokio::test]
async fn simhosts_memory_that_cannot_be_read_is_a_read_that_failed() {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = Cgroups::new(root.path(), &root.path().join("no-meminfo"));
    let read = cgroups.host().await;
    assert!(matches!(read, Err(AccountError::Read { .. })), "{read:?}");
}

#[tokio::test]
async fn a_cgroup_without_a_live_process_has_no_memory_and_fails_the_check() {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    // Its unit is starting and runs nothing in it yet, or it stopped: its charges are 0, or what
    // its processes left.
    fs::write(cgroups.cgroup(node_id(4)).join(EVENTS), EMPTY_TEXT).expect("written");
    assert_eq!(cgroups.container(node_id(4)).await.expect("read"), None);
    let failed = cgroups.check(&[node_id(4)]);
    assert!(
        matches!(failed, Err(MemoryError::NoCgroup { node, .. }) if node == node_id(4)),
        "{failed:?}"
    );
}

#[rstest]
#[case::events_without_populated(EVENTS, "frozen 0\n", MemoryFileError::Missing("populated"))]
#[case::a_populated_of_2(EVENTS, "populated 2\nfrozen 0\n", MemoryFileError::Flag("2".to_owned()))]
#[case::a_current_of_words(CURRENT, "max\n", MemoryFileError::Number("max".to_owned()))]
#[case::a_negative_peak(PEAK, "-1\n", MemoryFileError::Number("-1".to_owned()))]
#[case::a_stat_without_shmem(STAT, "anon 1\nfile 2\nkernel 3\n", MemoryFileError::Missing("shmem"))]
#[case::a_stat_of_a_word(
    STAT,
    "anon 1\nfile lots\nshmem 2\nkernel 3\n",
    MemoryFileError::Number("lots".to_owned())
)]
#[tokio::test]
async fn a_file_that_holds_what_the_kernel_does_not_write_is_refused(
    #[case] file: &str,
    #[case] text: &str,
    #[case] refused: MemoryFileError,
) {
    let root = tempfile::tempdir().expect("a directory");
    let cgroups = simhost(root.path(), &[4]);
    let path = cgroups.cgroup(node_id(4)).join(file);
    fs::write(&path, text).expect("written");
    let read = cgroups.container(node_id(4)).await;
    let Err(AccountError::Parse { path: at, source }) = &read else {
        panic!("refused: {read:?}");
    };
    assert_eq!((at, source), (&path, &refused));
    assert_eq!(read.map_err(|e| e.kind()), Err(AccountErrorKind::Parse));
}

#[test]
fn memory_stat_is_read_by_its_keys_each_the_first_time_it_comes_whatever_the_others() {
    let stat = parse_stat("kernel_stack 9\nanon 1\nfile 2\nshmem 3\nkernel 4\nanon 100\nzswap x\n")
        .expect("read");
    assert_eq!(
        [stat.anon, stat.file, stat.shmem, stat.kernel].map(Bytes::get),
        [1, 2, 3, 4],
        "kernel_stack and zswap are not read; anon's first line is its value"
    );
}

#[rstest]
#[case::no_available(
    "MemTotal:       16315624 kB\nMemFree:  1 kB\n",
    Err(MemoryFileError::Missing("MemAvailable"))
)]
#[case::bytes_not_kib(
    "MemTotal:       16315624\nMemAvailable:   1 kB\n",
    Err(MemoryFileError::Number("16315624".to_owned()))
)]
#[case::beyond_u64_bytes(
    "MemTotal:       18014398509481984 kB\nMemAvailable:   1 kB\n",
    Err(MemoryFileError::Number("18014398509481984 kB".to_owned()))
)]
#[case::the_most_u64_bytes_hold(
    "MemAvailable:   1 kB\nMemTotal:       18014398509481983 kB\n",
    Ok((18_446_744_073_709_550_592, 1024))
)]
fn meminfo_is_read_in_kib_into_bytes_within_u64(
    #[case] text: &str,
    #[case] read: Result<(u64, u64), MemoryFileError>,
) {
    assert_eq!(
        parse_meminfo(text).map(|host| (host.total.get(), host.available.get())),
        read
    );
}
