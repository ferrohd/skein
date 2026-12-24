// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Frames recorded in a probe run of the VM test `sim-airtime` (2026-12-23, S2.12b): nodes 1 and 4
//! in their SAE mesh on both bands, captured on `hwsim0`, each frame's first 512 bytes as a record
//! carries them; and the four radios' keys, read from mac80211's debugfs at the end of the run. The
//! run's mesh passphrase was random (ADR-098), so the keys protect nothing. Every frame's MIC
//! checked with its key when recorded (Python's `cryptography`, AES-CCM).

use skein_common::regulatory::Band;

use crate::testbed::airtime::frame::Category;

/// Each radio's keys: node, band, Key ID, peer, key.
pub(super) const KEYS: [(u8, Band, u8, Option<&str>, &str); 12] = [
    (1, Band::Mesh24, 1, None, "8248149cf7c1846b603645ef975f21ce"),
    (
        1,
        Band::Mesh24,
        0,
        Some("02:73:00:04:00:24"),
        "3a4963f5d12a45179f3562ea6144b45b",
    ),
    (
        1,
        Band::Mesh24,
        1,
        Some("02:73:00:04:00:24"),
        "7c3c3b1a40fff43698fcfbb8711f80b8",
    ),
    (
        1,
        Band::Mesh5,
        0,
        Some("02:73:00:04:00:05"),
        "adef680a212d305897aa326816f05657",
    ),
    (
        1,
        Band::Mesh5,
        1,
        Some("02:73:00:04:00:05"),
        "30fc8a543e2d11ca97bae7e3275175c5",
    ),
    (1, Band::Mesh5, 1, None, "2c7a48bcb3ad6d1899b51310b252e4dd"),
    (4, Band::Mesh24, 1, None, "7c3c3b1a40fff43698fcfbb8711f80b8"),
    (
        4,
        Band::Mesh24,
        0,
        Some("02:73:00:01:00:24"),
        "3a4963f5d12a45179f3562ea6144b45b",
    ),
    (
        4,
        Band::Mesh24,
        1,
        Some("02:73:00:01:00:24"),
        "8248149cf7c1846b603645ef975f21ce",
    ),
    (4, Band::Mesh5, 1, None, "30fc8a543e2d11ca97bae7e3275175c5"),
    (
        4,
        Band::Mesh5,
        0,
        Some("02:73:00:01:00:05"),
        "adef680a212d305897aa326816f05657",
    ),
    (
        4,
        Band::Mesh5,
        1,
        Some("02:73:00:01:00:05"),
        "2c7a48bcb3ad6d1899b51310b252e4dd",
    ),
];

/// Each frame: what it is, its category, its first bytes.
pub(super) const FRAMES: [(&str, Category, &str); 18] = [
    (
        "a unicast TVLV (a translation table request), mesh24, node 1 (106 bytes)",
        Category::BatmanOther,
        "88430000027300040024027300010024027300040024e00002730001002400011100002000000000d6257791\
         a5fe2b33e6f9475b6fe34e4cc727d79b716e1eb1e276749f8dbbb119acbb647a64ca618fba5956b34088d7c2\
         d4d3d04edcc7e59ae3521a42e37d393cad9b",
    ),
    (
        "a flooded IGMP report, mesh24, node 4 (124 bytes)",
        Category::Flood,
        "88420000ffffffffffff027300040024027300040024901620013201006000000000f413bb64d7b3a41756ea\
         abd14b68f64f0f3402df0a65e9e563c4762169691900fb032683e3584cef227b9e2a3040f784dd580ec8c214\
         715e445549e47eb8e2dc043b68017fe666311e3e14d845fad085365c77fa33a23ef1f113",
    ),
    (
        "a flooded broadcast ping, mesh24, node 1 (168 bytes)",
        Category::Flood,
        "88420000ffffffffffff027300010024027300010024701420011001006000000000cc6789b3910bbc769f82\
         dd20e673bc6e62a518f7a83a12d52cd7565dfd1b633af63527e53c427a117b0a816dda2dbc33c3e07e3e7e6c\
         b4c062a08895e22d8d97f7de6f88dee9f366a81e3cf9a928125e41eab46305fbec4e915d4aeb9d98d9a0c05a\
         d5fe7d4cbe8544779a6a7e49d53be8aa3e458456339c2858d3254340e26bc7309dc6120e",
    ),
    (
        "a flooded IGMP report, mesh5, node 4 (124 bytes)",
        Category::Flood,
        "88420000ffffffffffff027300040005027300040005a00b20018300006000000000ad3ca1d82c44aa3ca9c7\
         ed34b703e255e121542ecda496d21b7dc863ab7a58b59f0b744a43785509640d412582477afb67362e78bae6\
         5e3e233692ff0aac9ee701755bc8cc29eb7840a1658cddb2ce6675cd21793c2754b12102",
    ),
    (
        "a flooded broadcast ping, mesh5, node 1 (168 bytes)",
        Category::Flood,
        "88420000ffffffffffff027300010005027300010005400920015d00006000000000ec2ca3dc5467beae99b2\
         0e1318047c25de9f809a3816a37d8ff43adc90fd8f023ddb88d24fd3064209e349401acdc7b3f50b9bc7566d\
         f07f957172db62bc59194397782b184a6223a4507c258cccf87116962e609ba5a598ea1ec95ee2c852ce18c2\
         1c6f65fc55df2b9cd8c2d1d37b8d125dbad25e04ad7c0f9a3ccda5c6f499b631e18dc6b2",
    ),
    (
        "ELP, mesh24, node 1 (76 bytes)",
        Category::Elp,
        "88420000ffffffffffff02730001002402730001002480032001030000600000000029b6c1f0ec84d750103c\
         bdf0a9bc317859927a0c1789394a4c6fb8c448eb8345cf5e1eaa60dc8c40bc29",
    ),
    (
        "ELP, mesh5, node 4 (76 bytes)",
        Category::Elp,
        "88420000ffffffffffff02730004000502730004000540032001030000600000000025fda4dc298ae67ce141\
         4312fdf457f9bdd88f9ce2abbd50ff356b69962f4b92d798998bb9f687cd35d5",
    ),
    (
        "an ELP probe, mesh24, node 4 (262 bytes)",
        Category::ElpProbe,
        "884300000273000100240273000400240273000100240000027300040024000101000020000000001e42efd8\
         a9fd9a2c1b1f7425ea16f60e370cf959a5a23c4b4545757a90a15113b27275f35b67be9bbb854fd8dd312d17\
         a8b80b37fc3414aee9b55a80c66923deca4246740ef960fb72ee72d7811f46fa9a4131722f5519c909fc4ebc\
         4c5b6158d51ba05a65af6275deefcb9599d54b80489dced49f1d9b51886953094af3b298a0f7a633097a81f5\
         a3c601603461291107626f6b4b177022d4a452830a021f23171c3b983ec40dace84ec88f8808b1d4062c45a1\
         6168ab34dd1b8437d840d2d3cd2cb4e04c327d108eb2ce9bae8192c8cd9232cc59083a813f326c469645",
    ),
    (
        "an ELP probe, mesh5, node 4 (262 bytes)",
        Category::ElpProbe,
        "8843000002730001000502730004000502730001000500000273000400050001010000200000000068cfee12\
         5d5ae05a7a9160037ded584bae5f35a30d80b53957ce4800b07bd203f2c772f03e50a5b7d08e36f1aee6a30d\
         ebdfef0f720e1a0f6d32dfa1f0af3e0192d808471892a7906ed209ef0f0a060ae2a1b0d84580dcb6b3d0ab7c\
         22049d1b6f035fec28cfc1e216080914782b3afd5d3be8e4b16ab35fc9278cb20c1333a4062fa4d15cb83555\
         77fcdcdeec3f781df80c852bff3f21b218bec4ccf677679c534d44615695420f64f0266ca7c8297000f5c0b9\
         4ffe1ea93a146e04d9d45ecb09d2512126d3c297b43b8469c686ddeca29681cac270029633d9b0e43de4",
    ),
    (
        "gossip in a multicast packet, mesh24, node 1 (129 bytes)",
        Category::Gossip,
        "88430000027300040024027300010024027300040024001902730001002400019301002000000000b663d6aa\
         1a0d935cf2ffd1c2a025a183b61369a862afe0fc87926df75a2eb858badb2aa68568da6beafe1b668e517101\
         b52fbf328499ac49ef0afb858f5b73f6ebbca0c41e48792d548d630496799a8ab28c1f5045e78a0ebb",
    ),
    (
        "ICMPv6 to all routers (ff02::2) in a multicast packet, mesh24, node 1 (150 bytes)",
        Category::Multicast,
        "8843000002730004002402730001002402730004002440060273000100240001670000200000000045292412\
         35cbf7fec052f7dcb14c0a384f537784bc06366afbfe65f1b89f273b6e3c2520a33245b0306a033b0e940e07\
         46189abe3ae288493554d67fa35c3c7fe516ccee0214e55e740ad298fde1c0e386e31091385125082978d867\
         6ec5db74dc07fd8dcb5e2fd907ce13af0118",
    ),
    (
        "an MLD report sent on the mesh interface itself, mesh24, node 4 (132 bytes)",
        Category::NonBatman,
        "8842000033330000001602730004002402730004002420032001010000600000000084feb66b2bd6919eb556\
         46f9760bb3ca4fc238c8ef445b966e8749ac71e13fc6114f26e963fecfc852960f228b0c169bf86b0b6a3b42\
         d6edb2d72c2434512d7c2bb62f9530b5ae5c1500acc5f8ec028c1b7937fc0a7ff05f7225c5b543b4b0713ded",
    ),
    (
        "an MLD report sent on the mesh interface itself, mesh5, node 4 (132 bytes)",
        Category::NonBatman,
        "88420000333300000016027300040005027300040005200320010100006000000000eaf12c97c35163cb3ae6\
         bb1383fd9fc3573c97d9a5f6ef98826d65628f586de456c3a53d29cbf4c1b2be6ac893a385d81276fc959aca\
         64e2b0596af11676e1b87983bcdac7cfb35f830f928fa81371085d4e0b256f242d1e210f58ae166f0685b64b",
    ),
    (
        "an OGM2, mesh24, node 4 (112 bytes)",
        Category::Ogm,
        "88420000ffffffffffff027300040024027300040024c00320010500006000000000f048c517ee06211e2866\
         6f5b61f1e84eea21e9ec8af14e1fe7b2027aa764e4bdbdbac301861e8c1daaa1678ac29a5f449d5dc49dfce8\
         67df94515aed38232b49e9e1b3460c3369b4791e7f399cb6",
    ),
    (
        "an OGM2, mesh5, node 4 (112 bytes)",
        Category::Ogm,
        "88420000ffffffffffff027300040005027300040005d00320010600006000000000f80872c4b78afaff0179\
         e537ad9d4ebcb651fd25737c558c20a737e35eb5c17689d46290688d31ed96e7520316e6f2c1e3b3d88f2231\
         a64513e274a031e49d40aa795342f8890eb219e1f2eab035",
    ),
    (
        "a unicast copy of a 1300-byte multicast, mesh24, node 1 (1414 bytes)",
        Category::MulticastCopy,
        "88430000027300040024027300010024027300040024e01a0273000100240001b1010020000000004023ea7c\
         b3757fd0d4a1b65d7cf69fa96233aa531c479eec23fbc18ae2e5ce90eb62b437a147f24cb6f004b20f6c1ce9\
         c29b108e517678593f1ca0416f7c7254c8a96a436448c9de9e1d6b883c49466d00db70dbf86cd1852802f5d8\
         59ca7c561c64c541e46ddd93ea39954bf2cd2159cf9593e429d6903ede955a22709425e492953d717f4e357a\
         c6ad1f76322f8f46b98a54a7536edee493265c5de9ebc2d95d238f1c3b3906bc10ea367c29125e145e4be0e7\
         ebeaba6eb4f7c53398770e70408127da4b325d13aca7f5e300a3fa8427536422023237443b2eb0a5185098c8\
         c8c65a9c325ceee6de23443716b885470c1608e13f9286457c90831d3635e6d4322758a4577580ab28e19f61\
         69421be10bf34720fc0e122c1f49ad59c8c053d7c17133fa7d47add899cc5963db56b9f2fa4dbaa97e5f42a9\
         f4c23ed6cbecc7c51295785ddc1d8eb3d2f5c586daa6e2a7dceb75d5da4a0e888e523039d3b11ab180ae1f54\
         658dcc6b83618863e6cc84fa5ec661c611e3303f7240ba3aaa094c3cdbcb2327288a18a12adef24bd9757938\
         77ff4747e13e4b5de2c814bc891b05d7a33f6ec0430119af10790ddce810eb177274c68101c49b34a65b4d75\
         330f9f27da474e4bc8f685cdd66bdcd8695523f8698f4c0a300b1485",
    ),
    (
        "ARP to an EUD, mesh24, node 4 (114 bytes)",
        Category::Data,
        "88430000027300010024027300040024027300010024501b0273000400240001b80100200000000046467a58\
         293baad6b6a01204b947ee8c67c66bb6b3672c3ef6b8a2049e62caa24618b22a5d216549e6e3fd2b073f3c1e\
         b23cfc1d49b0d29357501f11db0e9f82271979eeb688e759a065",
    ),
    (
        "DAT's DHT_GET in a 4-address packet, mesh24, node 1 (122 bytes)",
        Category::BatmanOther,
        "88430000027300040024027300010024027300040024301c0273000100240001c601002000000000dc7d92fe\
         d04ead2ef1eb5f015751f63aa888c4891c65afeb8d55e2c462613e7beba7cb234c71bf9ab181b61d49c97644\
         5b8386e4737fd178694b71d9ebb4466166e752e7038a2e8cef318ff351a4f5b539db",
    ),
];
