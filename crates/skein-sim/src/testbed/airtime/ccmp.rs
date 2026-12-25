// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! CCMP-128's counter mode (IEEE 802.11-2020 12.5.3), to read the first bytes of a protected frame
//! (ADR-113). A record carries a frame's first bytes only, so its MIC cannot be checked: the bytes
//! are decrypted, not verified, and [`super::payload`] checks what they say.

use std::fmt;

use aes::Aes128;
use ctr::Ctr128BE;
use ctr::cipher::{KeyIvInit, StreamCipher};
use skein_common::identity::MacAddress;
use thiserror::Error;
use zerocopy::byteorder::network_endian::U16;
use zerocopy::{IntoBytes, transmute};
use zeroize::{Zeroize as _, ZeroizeOnDrop};

use crate::testbed::wire::ETH_ALEN;

/// The bytes of a CCMP-128 temporal key.
const KEY_BYTES: usize = 16;
/// The CCMP header (12.5.3.2): PN0, PN1, a reserved byte, the Key ID octet, PN2 to PN5.
pub(crate) const CCMP_HEADER: usize = 8;
/// The Key ID octet's Ext IV bit, set in every CCMP header (12.5.3.2).
const EXT_IV: u8 = 1 << 5;
/// The Key ID's shift in its octet.
const KEY_ID_SHIFT: u8 = 6;
/// A packet number's bytes (12.5.3.2).
const PN_BYTES: usize = 6;
/// A CCM nonce's bytes (12.5.3.3.4): Nonce Flags, A2 and the PN.
const NONCE_BYTES: usize = 13;
/// An AES block, a counter block's bytes (RFC 3610 2.3).
const BLOCK_BYTES: usize = 16;
/// The counter blocks' Flags: L' = L − 1 for a 2-byte counter, and nothing else (12.5.3.3.4,
/// RFC 3610 2.3).
const COUNTER_FLAGS: u8 = 1;
/// The first counter of the payload's keystream; counter 0 encrypts the MIC (RFC 3610 2.3).
const FIRST_COUNTER: u16 = 1;

/// A CCMP-128 temporal key. It is never printed: its `Debug` is redacted, and it has no `Display`
/// or `Serialize`. Its bytes are wiped when it is dropped (ADR-115); they stay in one place on the
/// heap, so moving the key, or a list of keys that grows, copies only a pointer. Only tests clone
/// keys, which a fake hands out at each read, and compare them.
#[cfg_attr(test, derive(Clone, PartialEq, Eq))]
pub(crate) struct TemporalKey(Box<[u8; KEY_BYTES]>);

impl Drop for TemporalKey {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl ZeroizeOnDrop for TemporalKey {}

impl fmt::Debug for TemporalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TemporalKey(redacted)")
    }
}

/// Text that is no CCMP-128 key in hex. It holds the text's length only, never the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{length} characters, not 16 bytes in hex")]
pub(crate) struct NotAKey {
    length: usize,
}

impl TemporalKey {
    /// The key whose bytes `text` holds in hex, as mac80211's debugfs `key` file does: two digits a
    /// byte, then a newline (`key_key_read`).
    ///
    /// # Errors
    /// [`NotAKey`] for anything but 32 hex digits.
    pub(crate) fn from_hex(text: &str) -> Result<Self, NotAKey> {
        let digits = text.trim_end_matches('\n');
        let not_a_key = NotAKey {
            length: digits.len(),
        };
        // `from_str_radix` alone would also take a sign ("+f").
        if digits.len() != KEY_BYTES.saturating_mul(2)
            || !digits.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(not_a_key);
        }
        // Filled in place, so a key refused halfway is wiped too.
        let mut key = Self(Box::new([0; KEY_BYTES]));
        for (byte, pair) in key.0.iter_mut().zip(digits.as_bytes().as_chunks::<2>().0) {
            *byte = std::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or(not_a_key)?;
        }
        Ok(key)
    }

    /// Overwrites the bytes with zeros.
    fn wipe(&mut self) {
        self.0.zeroize();
    }
}

/// A key's ID: the CCMP header's Key ID, mac80211's `keyidx`; 0 to 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct KeyId(u8);

impl KeyId {
    /// The highest Key ID: the field has 2 bits.
    const MAX: u8 = 3;

    /// Key ID `id`; `None` past 3, as an IGTK's 4 and 5 (12.6.1.1.9).
    #[must_use]
    pub(crate) const fn new(id: u8) -> Option<Self> {
        if id <= Self::MAX {
            Some(Self(id))
        } else {
            None
        }
    }
}

/// A CCMP packet number (12.5.3.2): 48 bits, PN0 the lowest byte and PN5 the highest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PacketNumber([u8; PN_BYTES]);

impl PacketNumber {
    /// The packet number of `pn`; `None` from 2^48.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn new(pn: u64) -> Option<Self> {
        match pn.to_be_bytes() {
            [0, 0, high @ ..] => Some(Self(high)),
            _ => None,
        }
    }

    /// The packet number of a CCMP header's bytes PN0 to PN5, in their order.
    const fn of_header([pn0, pn1, pn2, pn3, pn4, pn5]: [u8; PN_BYTES]) -> Self {
        Self([pn5, pn4, pn3, pn2, pn1, pn0])
    }

    /// Its value, below 2^48.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn get(self) -> u64 {
        let [pn5, pn4, pn3, pn2, pn1, pn0] = self.0;
        u64::from_be_bytes([0, 0, pn5, pn4, pn3, pn2, pn1, pn0])
    }
}

/// A frame's CCMP header: its key's ID and its packet number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CcmpHeader {
    /// The key's ID.
    pub(crate) key_id: KeyId,
    /// The packet number.
    pub(crate) pn: PacketNumber,
}

/// Bytes that are no CCMP header: too few, or without the Ext IV bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("no CCMP header")]
pub(crate) struct NoCcmpHeader;

impl CcmpHeader {
    /// The CCMP header that `bytes` start with, and the bytes after it.
    ///
    /// # Errors
    /// [`NoCcmpHeader`] for fewer than 8 bytes, or a Key ID octet without its Ext IV bit.
    pub(crate) fn parse(bytes: &[u8]) -> Result<(Self, &[u8]), NoCcmpHeader> {
        let Some((&[pn0, pn1, _, key_id, pn2, pn3, pn4, pn5], rest)) =
            bytes.split_first_chunk::<CCMP_HEADER>()
        else {
            return Err(NoCcmpHeader);
        };
        if key_id & EXT_IV == 0 {
            return Err(NoCcmpHeader);
        }
        let key_id = KeyId::new(key_id >> KEY_ID_SHIFT).ok_or(NoCcmpHeader)?;
        let pn = PacketNumber::of_header([pn0, pn1, pn2, pn3, pn4, pn5]);
        Ok((Self { key_id, pn }, rest))
    }
}

/// What a frame's nonce is made of (12.5.3.3.4): its priority, its transmitter (its second
/// address) and its packet number. A data frame's Nonce Flags have the priority alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Nonce {
    /// The priority: a `QoS` data frame's TID, else 0.
    pub(crate) priority: Priority,
    /// The transmitter.
    pub(crate) transmitter: MacAddress,
    /// The packet number.
    pub(crate) pn: PacketNumber,
}

impl Nonce {
    /// Its 13 bytes, laid out (12.5.3.3.4).
    const fn layout(self) -> NonceLayout {
        NonceLayout {
            flags: self.priority.0,
            a2: self.transmitter.octets(),
            pn: self.pn.0,
        }
    }
}

/// A nonce's 13 bytes (12.5.3.3.4): Nonce Flags, A2, then the PN, PN5 first, as
/// [`PacketNumber`] holds it.
#[derive(IntoBytes)]
#[repr(C)]
struct NonceLayout {
    flags: u8,
    a2: [u8; ETH_ALEN],
    pn: [u8; PN_BYTES],
}

/// A counter block's 16 bytes (12.5.3.3.4, RFC 3610 2.3): Flags, the nonce, then the counter.
#[derive(IntoBytes)]
#[repr(C)]
struct CounterBlock {
    flags: u8,
    nonce: NonceLayout,
    counter: U16,
}

const _: () = assert!(size_of::<NonceLayout>() == NONCE_BYTES);
const _: () = assert!(size_of::<CounterBlock>() == BLOCK_BYTES);

/// A frame's priority in its nonce: a `QoS` data frame's TID (4 bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Priority(u8);

impl Priority {
    /// A frame without `QoS`: 0.
    pub(crate) const NONE: Self = Self(0);

    /// The TID in the first byte of a `QoS` Control field (9.2.4.5.2).
    #[must_use]
    pub(crate) const fn of_qos_control(first: u8) -> Self {
        Self(first & 0x0f)
    }
}

/// The first counter block of the payload's keystream.
const fn counter_block(nonce: Nonce) -> [u8; BLOCK_BYTES] {
    transmute!(CounterBlock {
        flags: COUNTER_FLAGS,
        nonce: nonce.layout(),
        counter: U16::new(FIRST_COUNTER),
    })
}

/// The plaintext of `ciphertext`, the start of a frame's data after its CCMP header, sent with
/// `nonce` under `key`. Bytes of the MIC decrypt to nothing that means anything.
#[must_use]
pub(crate) fn decrypt(key: &TemporalKey, nonce: Nonce, ciphertext: &[u8]) -> Vec<u8> {
    let mut plaintext = ciphertext.to_vec();
    // The key is borrowed where it is, not copied. The cipher wipes its key schedule and its
    // counter as it is dropped (aes's and ctr's `zeroize`, ADR-115). The counter blocks' 2-byte
    // counter never wraps: a frame's at most 2304 bytes take 144.
    Ctr128BE::<Aes128>::new((&*key.0).into(), &counter_block(nonce).into())
        .apply_keystream(&mut plaintext);
    plaintext
}

#[cfg(test)]
mod tests;
