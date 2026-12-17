//! Throwaway OpenPGP keys made in a test, which sign as a release key does (v4 keys, detached v4
//! signatures of binary documents): lists signed in a test without any key kept on disk. Ed25519
//! (legacy EdDSA, the form GnuPG makes and the release key has) as in Mister Download Manager's
//! tests, plus RSA, self-signatures (key flags, key expiry), revocation and subkeys, so every
//! rule [`super::verify`] honours is checked against a key that says it.

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::KeyPair as _;
use aws_lc_rs::{digest, rsa, signature};
use base64::Engine;

use super::{
    ED25519_OID, EDDSA_LEGACY, FLAG_SIGN, RSA, SHA256, SHA512, SIG_KEY_REVOCATION,
    SIG_SUBKEY_BINDING, SUB_CREATED, SUB_EXPIRES, SUB_ISSUER, SUB_ISSUER_FINGERPRINT,
    SUB_KEY_EXPIRES, SUB_KEY_FLAGS, TAG_PUBLIC_KEY, TAG_PUBLIC_SUBKEY, TAG_SIGNATURE, crc24,
};

/// A user ID packet's tag (RFC 9580 §5.11).
const TAG_USER_ID: u8 = 13;
/// A positive certification of a user ID (§5.2.1.4): GnuPG's self-signature.
const SIG_POSITIVE: u8 = 0x13;
/// When every test key was made (2023-11-14), in the past for every signature made now.
pub(crate) const CREATED: u32 = 1_700_000_000;

enum Pair {
    Ed25519(signature::Ed25519KeyPair),
    Rsa(rsa::KeyPair),
}

pub(crate) struct TestKey {
    pair: Pair,
    /// The public key packet's body.
    body: Vec<u8>,
    pub(crate) fingerprint: [u8; 20],
}

/// How a signature is made: when, until when, over which hash, and what else it says.
pub(crate) struct Sig {
    pub(crate) created: u32,
    /// Seconds after `created` it stops holding.
    pub(crate) expires: Option<u32>,
    pub(crate) hash: u8,
    /// More hashed subpackets, as [`sub`] makes them.
    pub(crate) extra: Vec<u8>,
    /// The issuer's key ID in the unhashed area too, as GnuPG writes it.
    pub(crate) unhashed_issuer: bool,
}

impl Default for Sig {
    fn default() -> Self {
        Sig {
            created: now(),
            expires: None,
            hash: SHA256,
            extra: Vec::new(),
            unhashed_issuer: false,
        }
    }
}

/// What a key's self-signature (or a subkey's binding signature) says of it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Says {
    pub(crate) flags: Option<u8>,
    /// Seconds after the key's creation it expires.
    pub(crate) expires: Option<u32>,
    pub(crate) revoked: bool,
}

/// Seconds since 1970, now.
pub(crate) fn now() -> u32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    u32::try_from(secs).unwrap()
}

/// A subpacket (§5.2.3.7) of `kind` holding `data`.
pub(crate) fn sub(kind: u8, data: &[u8]) -> Vec<u8> {
    let len = u8::try_from(data.len() + 1).unwrap();
    assert!(len < 192);
    let mut out = vec![len, kind];
    out.extend_from_slice(data);
    out
}

/// An MPI (§3.2): its length in bits, then the bytes without leading zeros.
pub(crate) fn mpi(bytes: &[u8]) -> Vec<u8> {
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
    let bytes = &bytes[start..];
    let bits = bytes.first().map_or(0, |b| {
        (bytes.len() - 1) * 8 + (8 - b.leading_zeros() as usize)
    });
    let mut out = u16::try_from(bits).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

/// A packet of the current format with its tag.
pub(crate) fn packet(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xc0 | tag];
    match body.len() {
        n @ 0..192 => out.push(u8::try_from(n).unwrap()),
        n => {
            out.push(255);
            out.extend_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
        }
    }
    out.extend_from_slice(body);
    out
}

/// `packets` in ASCII armor of `kind` ("PUBLIC KEY BLOCK", "SIGNATURE"), with its checksum.
pub(crate) fn armor(kind: &str, packets: &[u8]) -> String {
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let body = b64(packets);
    let lines: Vec<&str> = (0..body.len())
        .step_by(64)
        .map(|at| &body[at..(at + 64).min(body.len())])
        .collect();
    format!(
        "-----BEGIN PGP {kind}-----\n\n{}\n={}\n-----END PGP {kind}-----\n",
        lines.join("\n"),
        b64(&crc24(packets).to_be_bytes()[1..])
    )
}

/// The INTEGERs of a DER SEQUENCE (an RSAPublicKey, RFC 8017: n, then e), without their sign
/// bytes.
fn der_integers(der: &[u8]) -> Vec<Vec<u8>> {
    fn len(der: &[u8], at: &mut usize) -> usize {
        let first = der[*at];
        *at += 1;
        if first < 0x80 {
            return usize::from(first);
        }
        let n = usize::from(first & 0x7f);
        let mut len = 0;
        for _ in 0..n {
            len = (len << 8) | usize::from(der[*at]);
            *at += 1;
        }
        len
    }
    let mut at = 0;
    assert_eq!(der[at], 0x30, "a SEQUENCE");
    at += 1;
    let end = len(der, &mut at) + at;
    let mut out = Vec::new();
    while at < end {
        assert_eq!(der[at], 0x02, "an INTEGER");
        at += 1;
        let n = len(der, &mut at);
        let int = &der[at..at + n];
        let start = int.iter().position(|b| *b != 0).unwrap_or(int.len());
        out.push(int[start..].to_vec());
        at += n;
    }
    out
}

impl TestKey {
    /// A new Ed25519 key.
    pub(crate) fn ed25519() -> Self {
        let pkcs8 = signature::Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut body = vec![4];
        body.extend_from_slice(&CREATED.to_be_bytes());
        body.push(EDDSA_LEGACY);
        body.push(u8::try_from(ED25519_OID.len()).unwrap());
        body.extend_from_slice(ED25519_OID);
        let mut point = vec![0x40];
        point.extend_from_slice(pair.public_key().as_ref());
        body.extend_from_slice(&mpi(&point));
        Self::from(Pair::Ed25519(pair), body)
    }

    /// A new RSA key of 2048 bits.
    pub(crate) fn rsa() -> Self {
        let pair = rsa::KeyPair::generate(rsa::KeySize::Rsa2048).unwrap();
        let ints = der_integers(pair.public_key().as_ref());
        let [n, e] = &ints[..] else {
            panic!("an RSA public key is n and e");
        };
        let mut body = vec![4];
        body.extend_from_slice(&CREATED.to_be_bytes());
        body.push(RSA);
        body.extend_from_slice(&mpi(n));
        body.extend_from_slice(&mpi(e));
        Self::from(Pair::Rsa(pair), body)
    }

    fn from(pair: Pair, body: Vec<u8>) -> Self {
        let fingerprint = super::PublicKey::parse(&body).unwrap().fingerprint;
        TestKey {
            pair,
            body,
            fingerprint,
        }
    }

    fn algorithm(&self) -> u8 {
        match self.pair {
            Pair::Ed25519(_) => EDDSA_LEGACY,
            Pair::Rsa(_) => RSA,
        }
    }

    /// The key as its key packet hashes into a signature over it (§5.2.4).
    fn hashed_key(&self) -> Vec<u8> {
        let mut out = vec![0x99];
        out.extend_from_slice(&u16::try_from(self.body.len()).unwrap().to_be_bytes());
        out.extend_from_slice(&self.body);
        out
    }

    /// The public key alone, ASCII-armored: no user ID, no self-signature (a primary key that
    /// says nothing of itself may sign).
    pub(crate) fn public_armored(&self) -> String {
        armor("PUBLIC KEY BLOCK", &packet(TAG_PUBLIC_KEY, &self.body))
    }

    /// The public key with a user ID and its self-signature saying `says` (a revocation first
    /// when it is revoked), and `subkey` bound to it saying what its pair says, as GnuPG
    /// exports one; ASCII-armored.
    pub(crate) fn public_saying(&self, says: Says, subkey: Option<(&TestKey, Says)>) -> String {
        let mut out = packet(TAG_PUBLIC_KEY, &self.body);
        if says.revoked {
            let sig = self.signature(SIG_KEY_REVOCATION, &self.hashed_key(), &Sig::default());
            out.extend_from_slice(&sig);
        }
        let uid = b"Mister Cleaner test key <test@example.invalid>";
        out.extend_from_slice(&packet(TAG_USER_ID, uid));
        let mut certified = self.hashed_key();
        certified.push(0xb4);
        certified.extend_from_slice(&u32::try_from(uid.len()).unwrap().to_be_bytes());
        certified.extend_from_slice(uid);
        out.extend_from_slice(&self.signature(SIG_POSITIVE, &certified, &self_sig(says)));
        if let Some((subkey, says)) = subkey {
            out.extend_from_slice(&packet(TAG_PUBLIC_SUBKEY, &subkey.body));
            let mut bound = self.hashed_key();
            bound.extend_from_slice(&subkey.hashed_key());
            out.extend_from_slice(&self.signature(SIG_SUBKEY_BINDING, &bound, &self_sig(says)));
        }
        armor("PUBLIC KEY BLOCK", &out)
    }

    /// A detached signature of `data` (one binary signature packet), made now over SHA-256.
    pub(crate) fn sign(&self, data: &[u8]) -> Vec<u8> {
        self.sign_with(data, &Sig::default())
    }

    /// A detached signature of `data` made as `how` says.
    pub(crate) fn sign_with(&self, data: &[u8], how: &Sig) -> Vec<u8> {
        self.signature(0x00, data, how)
    }

    /// A v4 signature packet of `kind` over `signed` (§5.2.4).
    fn signature(&self, kind: u8, signed: &[u8], how: &Sig) -> Vec<u8> {
        let mut hashed_area = sub(SUB_CREATED, &how.created.to_be_bytes());
        if let Some(expires) = how.expires {
            hashed_area.extend_from_slice(&sub(SUB_EXPIRES, &expires.to_be_bytes()));
        }
        let mut issuer = vec![4];
        issuer.extend_from_slice(&self.fingerprint);
        hashed_area.extend_from_slice(&sub(SUB_ISSUER_FINGERPRINT, &issuer));
        hashed_area.extend_from_slice(&how.extra);
        let mut body = vec![4, kind, self.algorithm(), how.hash];
        body.extend_from_slice(&u16::try_from(hashed_area.len()).unwrap().to_be_bytes());
        body.extend_from_slice(&hashed_area);
        let mut message = signed.to_vec();
        message.extend_from_slice(&body);
        message.extend_from_slice(&[4, 0xff]);
        message.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        let algorithm = match how.hash {
            SHA256 => &digest::SHA256,
            SHA512 => &digest::SHA512,
            _ => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        };
        let digest = digest::digest(algorithm, &message);
        let unhashed = if how.unhashed_issuer {
            sub(SUB_ISSUER, &self.fingerprint[12..])
        } else {
            Vec::new()
        };
        body.extend_from_slice(&u16::try_from(unhashed.len()).unwrap().to_be_bytes());
        body.extend_from_slice(&unhashed);
        body.extend_from_slice(&digest.as_ref()[..2]);
        match &self.pair {
            Pair::Ed25519(pair) => {
                // Legacy EdDSA signs the hash; R and S are 32 bytes each.
                let sig = pair.sign(digest.as_ref());
                let (r, s) = sig.as_ref().split_at(32);
                body.extend_from_slice(&mpi(r));
                body.extend_from_slice(&mpi(s));
            }
            Pair::Rsa(pair) => {
                let padding = match how.hash {
                    SHA512 => &signature::RSA_PKCS1_SHA512,
                    _ => &signature::RSA_PKCS1_SHA256,
                };
                let mut sig = vec![0; pair.public_modulus_len()];
                pair.sign(padding, &SystemRandom::new(), &message, &mut sig)
                    .unwrap();
                body.extend_from_slice(&mpi(&sig));
            }
        }
        packet(TAG_SIGNATURE, &body)
    }
}

/// How a self-signature saying `says` is made.
fn self_sig(says: Says) -> Sig {
    let mut extra = Vec::new();
    if let Some(flags) = says.flags {
        extra.extend_from_slice(&sub(SUB_KEY_FLAGS, &[flags]));
    }
    if let Some(expires) = says.expires {
        extra.extend_from_slice(&sub(SUB_KEY_EXPIRES, &expires.to_be_bytes()));
    }
    Sig {
        created: CREATED,
        extra,
        ..Sig::default()
    }
}

/// A key's flags that let it sign data.
pub(crate) const SIGNS: u8 = FLAG_SIGN;
