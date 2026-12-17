//! Just enough OpenPGP (RFC 9580, and RFC 4880 before it) to check a detached signature by
//! Mister Cleaner's release key (Ed25519, in its legacy EdDSA form, algorithm 22; RSA keys are
//! read too). The release signs its checksum list as a binary document with a v4 signature;
//! that, with SHA-256 or SHA-512, is all this understands, and anything else fails.
//! The key is built into the program, so its self-signatures aren't checked cryptographically,
//! but what they say is honoured: a key or subkey signs only when its newest self-signature (or
//! subkey binding signature) gives it the "sign data" key flag (a primary key without key flags
//! at all, as older keys are made, may sign), only signatures made before the key expired count,
//! and a revoked key signs nothing. The cryptography is aws-lc-rs's, the library rustls already
//! brings.
//!
//! The input is untrusted: every read is bounds-checked, and a malformed byte only makes a
//! check fail.
//!
//! Ported from Mister Download Manager's `crates/tools/src/openpgp.rs` (ATTRIBUTION.md); the
//! parser and the checks are unchanged, the tests sign with keys made at test time.

use aws_lc_rs::digest::{self, Digest};
use aws_lc_rs::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use base64::Engine;

// Packet tags (RFC 9580 §5).
const TAG_SIGNATURE: u8 = 2;
const TAG_PUBLIC_KEY: u8 = 6;
const TAG_PUBLIC_SUBKEY: u8 = 14;

// Public-key algorithms (§9.1).
const RSA: u8 = 1;
const EDDSA_LEGACY: u8 = 22;

// Hash algorithms (§9.5).
const SHA256: u8 = 8;
const SHA512: u8 = 10;

// Signature subpackets (§5.2.3.7).
const SUB_CREATED: u8 = 2;
const SUB_EXPIRES: u8 = 3;
const SUB_KEY_EXPIRES: u8 = 9;
const SUB_KEY_FLAGS: u8 = 27;

// Key flags (§5.2.3.29): may sign data.
const FLAG_SIGN: u8 = 0x02;

// Signature types (§5.2.1) of self-signatures.
const SIG_CERTIFICATIONS: std::ops::RangeInclusive<u8> = 0x10..=0x13;
const SIG_SUBKEY_BINDING: u8 = 0x18;
const SIG_DIRECT_KEY: u8 = 0x1f;
const SIG_KEY_REVOCATION: u8 = 0x20;
const SIG_SUBKEY_REVOCATION: u8 = 0x28;
const SUB_ISSUER: u8 = 16;
const SUB_ISSUER_FINGERPRINT: u8 = 33;

/// Ed25519's curve OID as legacy EdDSA keys carry it (1.3.6.1.4.1.11591.15.1, §9.2).
const ED25519_OID: &[u8] = &[0x2b, 0x06, 0x01, 0x04, 0x01, 0xda, 0x47, 0x0f, 0x01];

/// Whether `sig` (one signature packet, binary or ASCII-armored) is a valid signature of `data`
/// by the public key `key` (binary or ASCII-armored) or one of its subkeys.
pub fn verify(key: &[u8], data: &[u8], sig: &[u8]) -> bool {
    let (Some(key), Some(sig)) = (unarmor(key, "PUBLIC KEY BLOCK"), unarmor(sig, "SIGNATURE"))
    else {
        return false;
    };
    let (Some(keys), Some(sig)) = (public_keys(&key), Signature::parse(&sig)) else {
        return false;
    };
    keys.iter().any(|key| sig.verifies(key, data))
}

/// The packets of `armored` if it's an ASCII-armored block of `kind` ("SIGNATURE", ...), or
/// `armored` itself if it's binary.
pub(crate) fn unarmor(armored: &[u8], kind: &str) -> Option<Vec<u8>> {
    // A binary packet starts with a byte whose top bit is set, which no armor does.
    if armored.first().is_some_and(|b| b & 0x80 != 0) {
        return Some(armored.to_vec());
    }
    let text = std::str::from_utf8(armored).ok()?;
    let mut lines = text.lines().map(str::trim_end);
    let begin = format!("-----BEGIN PGP {kind}-----");
    let end = format!("-----END PGP {kind}-----");
    lines.find(|line| *line == begin)?;
    // Headers ("Version: ..."), up to the blank line before the data.
    for line in lines.by_ref() {
        if line.is_empty() {
            break;
        }
        if !line.contains(": ") {
            return None;
        }
    }
    let mut body = String::new();
    let mut crc = None;
    loop {
        let line = lines.next()?;
        if line == end {
            break;
        }
        if let Some(sum) = line.strip_prefix('=') {
            // The optional checksum comes last, just before the end line.
            let sum = base64::engine::general_purpose::STANDARD.decode(sum).ok()?;
            let [a, b, c] = sum[..] else {
                return None;
            };
            crc = Some(u32::from_be_bytes([0, a, b, c]));
            if lines.next()? != end {
                return None;
            }
            break;
        }
        body.push_str(line);
    }
    let packets = base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()?;
    if crc.is_some_and(|crc| crc != crc24(&packets)) {
        return None;
    }
    Some(packets)
}

/// The armor's checksum (RFC 9580 §6.1.1).
fn crc24(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xb7_04ce;
    for &byte in bytes {
        crc ^= u32::from(byte) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x100_0000 != 0 {
                crc ^= 0x186_4cfb;
            }
        }
    }
    crc & 0xff_ffff
}

/// Reads through a packet or subpacket, failing at its end instead of panicking.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A multiprecision integer (§3.2): big-endian, no leading zeros, its length in bits
    /// counted from its first set bit. Any other length fails.
    fn mpi(&mut self) -> Option<&'a [u8]> {
        let bits = usize::from(self.u16()?);
        let bytes = self.take(bits.div_ceil(8))?;
        let top = bytes.first().map_or(0, |&b| 8 - b.leading_zeros() as usize);
        (bits == (bytes.len().saturating_sub(1)) * 8 + top).then_some(bytes)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `bytes`, split into its packets as (tag, body); none if any packet is malformed.
fn packets(bytes: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut r = Reader(bytes);
    let mut packets = Vec::new();
    while !r.is_empty() {
        let first = r.u8()?;
        if first & 0x80 == 0 {
            return None;
        }
        let (tag, len) = if first & 0x40 != 0 {
            // The current format (§4.2.1). Partial lengths are only for data packets.
            let len = match r.u8()? {
                n @ 0..192 => usize::from(n),
                n @ 192..224 => (usize::from(n - 192) << 8) + usize::from(r.u8()?) + 192,
                255 => usize::try_from(r.u32()?).ok()?,
                _ => return None,
            };
            (first & 0x3f, len)
        } else {
            // The legacy format (§4.2.2), which gpg still writes; never of indeterminate length.
            let len = match first & 0x03 {
                0 => usize::from(r.u8()?),
                1 => usize::from(r.u16()?),
                2 => usize::try_from(r.u32()?).ok()?,
                _ => return None,
            };
            ((first >> 2) & 0x0f, len)
        };
        packets.push((tag, r.take(len)?));
    }
    Some(packets)
}

/// A v4 public key or subkey this can check signatures with.
pub(crate) struct PublicKey {
    /// SHA-1 over the key packet (§5.5.4.2); its last 8 bytes are the key ID.
    fingerprint: [u8; 20],
    material: KeyMaterial,
    /// When it was made (seconds since 1970).
    created: u32,
    /// What its self-signatures say: whether it may sign data, when it expires (seconds since
    /// 1970; none: never) and whether it was revoked.
    can_sign: bool,
    expires: Option<u64>,
    revoked: bool,
}

enum KeyMaterial {
    /// The modulus and the public exponent, big-endian, no leading zeros.
    Rsa {
        n: Vec<u8>,
        e: Vec<u8>,
    },
    Ed25519([u8; 32]),
}

impl PublicKey {
    fn algorithm(&self) -> u8 {
        match self.material {
            KeyMaterial::Rsa { .. } => RSA,
            KeyMaterial::Ed25519(_) => EDDSA_LEGACY,
        }
    }

    fn key_id(&self) -> &[u8] {
        &self.fingerprint[12..]
    }

    /// The key in a public key or subkey packet's `body`; none if it's of another version or
    /// algorithm.
    fn parse(body: &[u8]) -> Option<Self> {
        let mut r = Reader(body);
        if r.u8()? != 4 {
            return None;
        }
        let created = r.u32()?;
        let material = match r.u8()? {
            RSA => {
                let n = r.mpi()?.to_vec();
                let e = r.mpi()?.to_vec();
                KeyMaterial::Rsa { n, e }
            }
            EDDSA_LEGACY => {
                let oid_len = usize::from(r.u8()?);
                if r.take(oid_len)? != ED25519_OID {
                    return None;
                }
                // The point, prefixed with 0x40 (native encoding, §11.2.2).
                let point = r.mpi()?;
                let [0x40, point @ ..] = point else {
                    return None;
                };
                KeyMaterial::Ed25519(point.try_into().ok()?)
            }
            _ => return None,
        };
        if !r.is_empty() {
            return None;
        }
        let len = u16::try_from(body.len()).ok()?.to_be_bytes();
        let mut sha1 = digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY);
        sha1.update(&[0x99, len[0], len[1]]);
        sha1.update(body);
        let fingerprint = sha1.finish().as_ref().try_into().ok()?;
        Some(Self {
            fingerprint,
            material,
            created,
            can_sign: false,
            expires: None,
            revoked: false,
        })
    }

    /// Whether it may have made a signature at `when` (seconds since 1970): it signs, it was
    /// made by then, it hadn't expired, it isn't revoked.
    pub(crate) fn signs_at(&self, when: u32) -> bool {
        self.can_sign
            && !self.revoked
            && when >= self.created
            && self.expires.is_none_or(|e| u64::from(when) < e)
    }
}

/// What a self-signature says of its key ([`self_signature`]).
struct SelfSignature {
    kind: u8,
    created: u32,
    /// The key flags' first byte, if it has them.
    flags: Option<u8>,
    /// Seconds after the key's creation it expires (0: never), if it says.
    key_expires: Option<u32>,
    /// The key ID of the key that made it, if it says (others certify user IDs too).
    issuer: Option<[u8; 8]>,
}

/// The type, creation time, key flags and key expiry of a v4 signature packet's `body`, from its
/// hashed subpackets, and its issuer (hashed or not: it only names a key); none for another
/// version or a malformed one.
fn self_signature(body: &[u8]) -> Option<SelfSignature> {
    let mut r = Reader(body);
    let [4, kind, _algorithm, _hash] = *r.take(4)? else {
        return None;
    };
    let mut sig = SelfSignature {
        kind,
        created: 0,
        flags: None,
        key_expires: None,
        issuer: None,
    };
    for hashed in [true, false] {
        let len = usize::from(r.u16()?);
        let mut area = Reader(r.take(len)?);
        while !area.is_empty() {
            let len = match area.u8()? {
                n @ 0..192 => usize::from(n),
                n @ 192..255 => (usize::from(n - 192) << 8) + usize::from(area.u8()?) + 192,
                255 => usize::try_from(area.u32()?).ok()?,
            };
            let mut sub = Reader(area.take(len)?);
            match sub.u8()? & 0x7f {
                SUB_CREATED if hashed => sig.created = sub.u32()?,
                SUB_KEY_EXPIRES if hashed => sig.key_expires = Some(sub.u32()?),
                SUB_KEY_FLAGS if hashed => sig.flags = Some(sub.u8().unwrap_or(0)),
                SUB_ISSUER => sig.issuer = Some(sub.take(8)?.try_into().ok()?),
                SUB_ISSUER_FINGERPRINT if sub.u8()? == 4 => {
                    sig.issuer = Some(sub.take(20)?.get(12..)?.try_into().ok()?);
                }
                _ => {}
            }
        }
    }
    Some(sig)
}

/// Apply the newest of `sigs` (the signatures after one key's packet) made by the primary key
/// (`primary_id`) to `key`; a revocation among them revokes it. Without key flags, a primary key
/// may sign (as keys were made before key flags); a subkey may not. Signatures by other keys
/// (certifications of a user ID) say nothing of it.
fn apply_self_signatures(
    key: &mut PublicKey,
    sigs: &[SelfSignature],
    primary: bool,
    primary_id: &[u8],
) {
    let sigs: Vec<&SelfSignature> = sigs
        .iter()
        .filter(|s| s.issuer.is_none_or(|id| id == primary_id))
        .collect();
    key.revoked = sigs
        .iter()
        .any(|s| matches!(s.kind, SIG_KEY_REVOCATION | SIG_SUBKEY_REVOCATION));
    let binding = |s: &&&SelfSignature| {
        if primary {
            SIG_CERTIFICATIONS.contains(&s.kind) || s.kind == SIG_DIRECT_KEY
        } else {
            s.kind == SIG_SUBKEY_BINDING
        }
    };
    let Some(newest) = sigs.iter().filter(binding).max_by_key(|s| s.created) else {
        // Not bound to the key: a subkey without a binding signature isn't part of it.
        key.can_sign = primary;
        return;
    };
    key.can_sign = match newest.flags {
        Some(flags) => flags & FLAG_SIGN != 0,
        None => primary,
    };
    key.expires = newest
        .key_expires
        .filter(|&e| e != 0)
        .map(|e| u64::from(key.created) + u64::from(e));
}

/// The keys in a transferable public key (§10.1) this can check signatures with: the primary key
/// and its subkeys, each with what its self-signatures say ([`apply_self_signatures`]). A key of
/// an algorithm this doesn't know is left out; the user IDs only carry the primary key's
/// self-signatures.
pub(crate) fn public_keys(bytes: &[u8]) -> Option<Vec<PublicKey>> {
    let packets = packets(bytes)?;
    if packets.first()?.0 != TAG_PUBLIC_KEY {
        return None;
    }
    // Each key packet with the self-signatures after it, up to the next key packet.
    let mut keys: Vec<(Option<PublicKey>, bool, Vec<SelfSignature>)> = Vec::new();
    for (tag, body) in &packets {
        match *tag {
            TAG_PUBLIC_KEY if keys.is_empty() => {
                keys.push((PublicKey::parse(body), true, Vec::new()))
            }
            TAG_PUBLIC_KEY => return None,
            TAG_PUBLIC_SUBKEY => keys.push((PublicKey::parse(body), false, Vec::new())),
            TAG_SIGNATURE => {
                if let (Some(last), Some(sig)) = (keys.last_mut(), self_signature(body)) {
                    last.2.push(sig);
                }
            }
            _ => {}
        }
    }
    let primary_id: [u8; 8] = keys.first()?.0.as_ref()?.key_id().try_into().ok()?;
    Some(
        keys.into_iter()
            .filter_map(|(key, primary, sigs)| {
                let mut key = key?;
                apply_self_signatures(&mut key, &sigs, primary, &primary_id);
                Some(key)
            })
            .collect(),
    )
}

/// A v4 signature of a binary document (type 0x00).
struct Signature<'a> {
    algorithm: u8,
    hash: u8,
    /// The signature's hashed part: version, type, algorithms and hashed subpackets.
    hashed: &'a [u8],
    left16: [u8; 2],
    /// Seconds since 1970 when made, and for how long it holds (0: forever).
    created: u32,
    expires: u32,
    issuer: Option<[u8; 8]>,
    issuer_fingerprint: Option<[u8; 20]>,
    /// RSA: the signature; Ed25519: R and S.
    mpis: Vec<&'a [u8]>,
}

impl<'a> Signature<'a> {
    /// The only packet in `bytes`, a signature this understands.
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        let [(TAG_SIGNATURE, body)] = packets(bytes)?[..] else {
            return None;
        };
        let mut r = Reader(body);
        let [4, 0x00, algorithm, hash] = *r.take(4)? else {
            return None;
        };
        let hashed_len = usize::from(r.u16()?);
        let hashed_area = r.take(hashed_len)?;
        let unhashed_len = usize::from(r.u16()?);
        let unhashed_area = r.take(unhashed_len)?;
        let left16 = r.take(2)?.try_into().ok()?;
        let mut sig = Signature {
            algorithm,
            hash,
            hashed: body.get(..6 + hashed_len)?,
            left16,
            created: 0,
            expires: 0,
            issuer: None,
            issuer_fingerprint: None,
            mpis: Vec::new(),
        };
        let mut created = None;
        sig.subpackets(hashed_area, true, &mut created)?;
        sig.subpackets(unhashed_area, false, &mut created)?;
        // The creation time must be there, and signed (§5.2.3.11).
        sig.created = created?;
        let count = match algorithm {
            RSA => 1,
            EDDSA_LEGACY => 2,
            _ => return None,
        };
        for _ in 0..count {
            sig.mpis.push(r.mpi()?);
        }
        if !r.is_empty() {
            return None;
        }
        Some(sig)
    }

    /// Reads the subpackets in `area` (§5.2.3.7). A critical one this doesn't know, or one
    /// that is malformed, fails the signature; times only count from the hashed area.
    fn subpackets(&mut self, area: &[u8], hashed: bool, created: &mut Option<u32>) -> Option<()> {
        let mut r = Reader(area);
        while !r.is_empty() {
            let len = match r.u8()? {
                n @ 0..192 => usize::from(n),
                n @ 192..255 => (usize::from(n - 192) << 8) + usize::from(r.u8()?) + 192,
                255 => usize::try_from(r.u32()?).ok()?,
            };
            let mut sub = Reader(r.take(len)?);
            let kind = sub.u8()?;
            let critical = kind & 0x80 != 0;
            match kind & 0x7f {
                SUB_CREATED if hashed => {
                    if created.replace(sub.u32()?).is_some() {
                        return None;
                    }
                }
                SUB_EXPIRES if hashed => self.expires = sub.u32()?,
                SUB_ISSUER => self.issuer = Some(sub.take(8)?.try_into().ok()?),
                SUB_ISSUER_FINGERPRINT => {
                    // A v4 key's fingerprint; any other version can't be one of ours.
                    if sub.u8()? != 4 {
                        return None;
                    }
                    self.issuer_fingerprint = Some(sub.take(20)?.try_into().ok()?);
                }
                _ if critical => return None,
                _ => continue,
            }
            if !sub.is_empty() {
                return None;
            }
        }
        Some(())
    }

    /// Whether this signs `data` with `key`.
    fn verifies(&self, key: &PublicKey, data: &[u8]) -> bool {
        if !key.signs_at(self.created)
            || self.algorithm != key.algorithm()
            || self.issuer.is_some_and(|id| id != key.key_id())
            || self
                .issuer_fingerprint
                .is_some_and(|fp| fp != key.fingerprint)
            || self.expired()
        {
            return false;
        }
        let Some(digest) = self.digest(data) else {
            return false;
        };
        // A quick check first (§5.2.4): the hash's first two bytes are in the packet.
        if digest.as_ref().get(..2) != Some(&self.left16[..]) {
            return false;
        }
        match (&key.material, &self.mpis[..]) {
            (KeyMaterial::Rsa { n, e }, [sig]) => {
                let params = match self.hash {
                    SHA256 => &signature::RSA_PKCS1_2048_8192_SHA256,
                    SHA512 => &signature::RSA_PKCS1_2048_8192_SHA512,
                    _ => return false,
                };
                // As long as the modulus (the MPI dropped the leading zeros).
                let Some(sig) = left_pad(sig, n.len()) else {
                    return false;
                };
                RsaPublicKeyComponents { n, e }
                    .to_parsed_public_key(params)
                    .is_ok_and(|key| key.verify_digest_sig(&digest, &sig).is_ok())
            }
            (KeyMaterial::Ed25519(point), [r, s]) => {
                // Legacy EdDSA signs the hash; R and S are 32 bytes each.
                let (Some(mut rs), Some(s)) = (left_pad(r, 32), left_pad(s, 32)) else {
                    return false;
                };
                rs.extend_from_slice(&s);
                UnparsedPublicKey::new(&signature::ED25519, point)
                    .verify(digest.as_ref(), &rs)
                    .is_ok()
            }
            _ => false,
        }
    }

    /// The hash the signature is over: the data, the signature's hashed part and the v4 trailer
    /// (§5.2.4).
    fn digest(&self, data: &[u8]) -> Option<Digest> {
        let algorithm = match self.hash {
            SHA256 => &digest::SHA256,
            SHA512 => &digest::SHA512,
            _ => return None,
        };
        let mut hash = digest::Context::new(algorithm);
        hash.update(data);
        hash.update(self.hashed);
        hash.update(&[4, 0xff]);
        hash.update(&u32::try_from(self.hashed.len()).ok()?.to_be_bytes());
        Some(hash.finish())
    }

    /// Whether the signature has run out. Most never do (no expiry); one made "in the future"
    /// by a clock ahead of this one still counts.
    fn expired(&self) -> bool {
        if self.expires == 0 {
            return false;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        now >= u64::from(self.created) + u64::from(self.expires)
    }
}

/// `bytes` with zeros in front up to `len` bytes; none if it's longer.
fn left_pad(bytes: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut padded = vec![0; len.checked_sub(bytes.len())?];
    padded.extend_from_slice(bytes);
    Some(padded)
}

#[cfg(test)]
pub(crate) mod test_key;
#[cfg(test)]
mod tests;
