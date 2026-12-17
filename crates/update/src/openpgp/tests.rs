//! Mister Download Manager's tests of the verifier, on keys made at test time instead of real
//! release keys: Ed25519 (the release key's kind) and RSA, valid signatures, any change to the
//! data or the signature, another key, expired signatures and keys, key flags, revocation,
//! subkeys, armor, and garbage.

use super::test_key::{CREATED, SIGNS, Says, Sig, TestKey, armor, now, sub};
use super::*;

/// Where the unhashed subpackets of the signature packet `sig` are: the one part no signature
/// covers.
fn unhashed(sig: &[u8]) -> std::ops::Range<usize> {
    let header = if sig[0] & 0x40 != 0 {
        // The current format: a one-byte or a five-byte length.
        if sig[1] == 255 { 6 } else { 2 }
    } else {
        1 + [1, 2, 4][usize::from(sig[0] & 0x03)]
    };
    let hashed = usize::from(u16::from_be_bytes([sig[header + 4], sig[header + 5]]));
    let at = header + 6 + hashed;
    let len = usize::from(u16::from_be_bytes([sig[at], sig[at + 1]]));
    at + 2..at + 2 + len
}

/// The fingerprints of the keys in `armored` that may sign at `when`.
fn signers(armored: &str, when: u32) -> Vec<[u8; 20]> {
    public_keys(&unarmor(armored.as_bytes(), "PUBLIC KEY BLOCK").unwrap())
        .unwrap()
        .iter()
        .filter(|k| k.signs_at(when))
        .map(|k| k.fingerprint)
        .collect()
}

/// One key of each kind the verifier reads.
fn both() -> [TestKey; 2] {
    [TestKey::ed25519(), TestKey::rsa()]
}

/// A key made in the test signs, its signature verifies against its armored public key (and
/// its key with a self-signature that lets it sign), and nothing else does: another key's, or
/// the data changed.
#[test]
fn a_test_key_signs_and_nothing_else_verifies() {
    let [ed, rsa] = both();
    let data = b"0123  MisterCleaner-9.9.9-setup.exe\n";
    for (key, other) in [(&ed, &rsa), (&rsa, &ed)] {
        let sig = key.sign(data);
        assert!(verify(key.public_armored().as_bytes(), data, &sig));
        let says = Says {
            flags: Some(SIGNS),
            ..Says::default()
        };
        assert!(verify(key.public_saying(says, None).as_bytes(), data, &sig));
        assert!(!verify(other.public_armored().as_bytes(), data, &sig));
        assert!(!verify(
            TestKey::ed25519().public_armored().as_bytes(),
            data,
            &sig
        ));
        assert!(!verify(
            key.public_armored().as_bytes(),
            b"0123  MisterCleaner-9.9.9-setup.exe.\n",
            &sig
        ));
    }
}

/// SHA-512 signatures verify as SHA-256 ones do; any other hash (SHA-1 here) fails.
#[test]
fn sha_512_verifies_and_other_hashes_fail() {
    for key in both() {
        let data = b"a list\n";
        let public = key.public_armored();
        let sha512 = Sig {
            hash: SHA512,
            ..Sig::default()
        };
        assert!(verify(
            public.as_bytes(),
            data,
            &key.sign_with(data, &sha512)
        ));
        let sha1 = Sig {
            hash: 2,
            ..Sig::default()
        };
        assert!(!verify(
            public.as_bytes(),
            data,
            &key.sign_with(data, &sha1)
        ));
    }
}

/// Every byte of the data and of the signature counts, but the unhashed subpackets (the
/// issuer, which only names the key); a signature cut short, with a byte more, or twice fails.
#[test]
fn signatures_verify_and_any_change_fails_them() {
    let sums = b"aaaa  MisterCleaner-9.9.9-x64.zip\nbbbb  MisterCleaner-9.9.9-setup.exe\n";
    for key in both() {
        let public = key.public_armored();
        let key_bytes = public.as_bytes();
        let sig = key.sign_with(
            sums,
            &Sig {
                unhashed_issuer: true,
                ..Sig::default()
            },
        );
        assert!(verify(key_bytes, sums, &sig));
        for at in [0, sums.len() / 2, sums.len() - 1] {
            let mut data = sums.to_vec();
            data[at] ^= 1;
            assert!(!verify(key_bytes, &data, &sig), "data byte {at} changed");
        }
        let unhashed = unhashed(&sig);
        assert!(!unhashed.is_empty());
        for at in (0..sig.len()).filter(|at| !unhashed.contains(at)) {
            for flip in [0x01, 0x10, 0x80] {
                let mut forged = sig.clone();
                forged[at] ^= flip;
                assert!(
                    !verify(key_bytes, sums, &forged),
                    "signature byte {at} changed"
                );
            }
        }
        for len in 0..sig.len() {
            assert!(!verify(key_bytes, sums, &sig[..len]), "cut to {len} bytes");
        }
        assert!(!verify(key_bytes, sums, &[&sig[..], &[0]].concat()));
        assert!(
            !verify(key_bytes, sums, &[&sig[..], &sig[..]].concat()),
            "two signatures"
        );
    }
}

/// The issuer in the unhashed area names the key: naming another one fails.
#[test]
fn an_issuer_that_names_another_key_fails() {
    for key in both() {
        let data = b"list\n";
        let sig = key.sign_with(
            data,
            &Sig {
                unhashed_issuer: true,
                ..Sig::default()
            },
        );
        let public = key.public_armored();
        assert!(verify(public.as_bytes(), data, &sig));
        let mut forged = sig.clone();
        forged[unhashed(&sig).end - 1] ^= 1;
        assert!(!verify(public.as_bytes(), data, &forged));
    }
}

/// A key, a list and a signature in the wrong places never verify.
#[test]
fn each_key_signs_for_itself_only() {
    let [ed, rsa] = both();
    let data = b"list\n";
    let (ed_sig, rsa_sig) = (ed.sign(data), rsa.sign(data));
    let (ed_key, rsa_key) = (ed.public_armored(), rsa.public_armored());
    assert!(!verify(rsa_key.as_bytes(), data, &ed_sig));
    assert!(!verify(ed_key.as_bytes(), data, &rsa_sig));
    assert!(!verify(ed_key.as_bytes(), data, ed_key.as_bytes()));
    assert!(!verify(&ed_sig, data, &ed_sig));
    assert!(!verify(b"", data, &ed_sig));
    assert!(!verify(ed_key.as_bytes(), data, b""));
}

/// A signature that says it expires counts until then, never after.
#[test]
fn an_expired_signature_fails() {
    for key in both() {
        let data = b"list\n";
        let public = key.public_armored();
        let made = now() - 1000;
        let lasting = Sig {
            created: made,
            expires: Some(100_000),
            ..Sig::default()
        };
        assert!(verify(
            public.as_bytes(),
            data,
            &key.sign_with(data, &lasting)
        ));
        let expired = Sig {
            created: made,
            expires: Some(500),
            ..Sig::default()
        };
        assert!(!verify(
            public.as_bytes(),
            data,
            &key.sign_with(data, &expired)
        ));
        // Zero is "never".
        let forever = Sig {
            created: made,
            expires: Some(0),
            ..Sig::default()
        };
        assert!(verify(
            public.as_bytes(),
            data,
            &key.sign_with(data, &forever)
        ));
    }
}

/// What a key's self-signature says decides: the "sign" flag, its expiry at the signature's
/// time (not now), and a revocation.
#[test]
fn key_flags_expiry_and_revocation_are_honoured() {
    for key in both() {
        let data = b"list\n";
        let made = now() - 1000;
        let sig = key.sign_with(
            data,
            &Sig {
                created: made,
                ..Sig::default()
            },
        );
        let with = |says: Says| verify(key.public_saying(says, None).as_bytes(), data, &sig);
        let signs = Says {
            flags: Some(SIGNS),
            ..Says::default()
        };
        assert!(with(signs));
        // No key flags at all: a primary key may sign, as keys were made before key flags.
        assert!(with(Says::default()));
        // Certify and encrypt only.
        assert!(!with(Says {
            flags: Some(0x0d),
            ..signs
        }));
        // Expired as it signed, or before; or a second after.
        let at_signing = made - CREATED;
        assert!(!with(Says {
            expires: Some(at_signing),
            ..signs
        }));
        assert!(!with(Says {
            expires: Some(at_signing - 1),
            ..signs
        }));
        assert!(with(Says {
            expires: Some(at_signing + 1),
            ..signs
        }));
        // Expired now, but not when it signed: the signature still counts.
        assert!(with(Says {
            expires: Some(at_signing + 10),
            ..signs
        }));
        // Zero is "never".
        assert!(with(Says {
            expires: Some(0),
            ..signs
        }));
        assert!(!with(Says {
            revoked: true,
            ..signs
        }));
        // A signature made before the key was is no signature of it.
        let early = key.sign_with(
            data,
            &Sig {
                created: CREATED - 1,
                ..Sig::default()
            },
        );
        assert!(!verify(
            key.public_saying(signs, None).as_bytes(),
            data,
            &early
        ));
    }
}

/// A subkey signs only when its binding signature gives it the "sign" flag; one without a
/// binding signature isn't the key's. The primary key's flags speak for it alone.
#[test]
fn a_signing_subkey_signs_and_an_encryption_subkey_does_not() {
    let primary = TestKey::ed25519();
    let data = b"list\n";
    for subkey in both() {
        let sig = subkey.sign(data);
        let certify_only = Says {
            flags: Some(0x01),
            ..Says::default()
        };
        let signing = Says {
            flags: Some(SIGNS),
            ..Says::default()
        };
        let key = primary.public_saying(certify_only, Some((&subkey, signing)));
        assert!(verify(key.as_bytes(), data, &sig));
        assert_eq!(signers(&key, now()), [subkey.fingerprint]);
        // The primary key, which may only certify, doesn't sign.
        assert!(!verify(key.as_bytes(), data, &primary.sign(data)));
        let encrypting = Says {
            flags: Some(0x0c),
            ..Says::default()
        };
        let key = primary.public_saying(certify_only, Some((&subkey, encrypting)));
        assert!(!verify(key.as_bytes(), data, &sig));
        // No flags on a subkey's binding: it doesn't sign.
        let key = primary.public_saying(certify_only, Some((&subkey, Says::default())));
        assert!(!verify(key.as_bytes(), data, &sig));
        // An expired subkey doesn't either.
        let expired = Says {
            expires: Some(1),
            ..signing
        };
        let key = primary.public_saying(certify_only, Some((&subkey, expired)));
        assert!(!verify(key.as_bytes(), data, &sig));
    }
    // A subkey with no binding signature at all isn't part of the key.
    let subkey = TestKey::ed25519();
    let mut packets = unarmor(primary.public_armored().as_bytes(), "PUBLIC KEY BLOCK").unwrap();
    let sub_packets = unarmor(subkey.public_armored().as_bytes(), "PUBLIC KEY BLOCK").unwrap();
    // Its key packet, retagged as a subkey's (current format: the tag is the first byte's
    // low six bits).
    let mut as_subkey = sub_packets.clone();
    as_subkey[0] = 0xc0 | TAG_PUBLIC_SUBKEY;
    packets.extend_from_slice(&as_subkey);
    assert!(!verify(
        armor("PUBLIC KEY BLOCK", &packets).as_bytes(),
        data,
        &subkey.sign(data)
    ));
}

/// What a self-signature's subpackets say, read back, and applied as Mister Download Manager's
/// test does: an encryption subkey doesn't sign, nor one without a binding, nor one bound by
/// another key.
#[test]
fn self_signatures_are_read_and_applied() {
    let key = TestKey::ed25519();
    let raw = unarmor(key.public_armored().as_bytes(), "PUBLIC KEY BLOCK").unwrap();
    let flags_only = [
        4,
        SIG_SUBKEY_BINDING,
        22,
        8,
        0,
        9, //
        5,
        SUB_CREATED,
        0,
        0,
        0,
        100, //
        2,
        SUB_KEY_FLAGS,
        0x0c, // encrypt only
        0,
        0,
    ];
    let s = self_signature(&flags_only).unwrap();
    assert_eq!(
        (s.kind, s.created, s.flags),
        (SIG_SUBKEY_BINDING, 100, Some(0x0c))
    );
    let mut k = public_keys(&raw).unwrap().remove(0);
    let id: [u8; 8] = k.key_id().try_into().unwrap();
    apply_self_signatures(&mut k, &[s], false, &id);
    assert!(!k.can_sign, "an encryption subkey doesn't sign");
    apply_self_signatures(&mut k, &[], false, &id);
    assert!(
        !k.can_sign,
        "a subkey without a binding signature isn't the key's"
    );
    let mut other = flags_only;
    other[14] = FLAG_SIGN;
    let mut s = self_signature(&other).unwrap();
    s.issuer = Some([1; 8]);
    apply_self_signatures(&mut k, &[s], false, &id);
    assert!(!k.can_sign, "another key's signature binds nothing");
}

/// A signature of another kind than this reads fails: another version, another type (a text
/// document), no creation time, a critical subpacket it doesn't know. One it doesn't know that
/// isn't critical is ignored.
#[test]
fn what_this_does_not_read_fails() {
    let key = TestKey::ed25519();
    let public = key.public_armored();
    let data = b"list\n";
    let sig = key.sign(data);
    assert!(verify(public.as_bytes(), data, &sig));
    // The body starts after the two-byte header: version, then type.
    let mut v3 = sig.clone();
    v3[2] = 3;
    assert!(!verify(public.as_bytes(), data, &v3));
    let mut text = sig.clone();
    text[3] = 0x01;
    assert!(!verify(public.as_bytes(), data, &text));
    // Subpacket 100 (private use): ignored, unless critical.
    let quiet = Sig {
        extra: sub(100, b"x"),
        ..Sig::default()
    };
    assert!(verify(
        public.as_bytes(),
        data,
        &key.sign_with(data, &quiet)
    ));
    let critical = Sig {
        extra: sub(0x80 | 100, b"x"),
        ..Sig::default()
    };
    assert!(!verify(
        public.as_bytes(),
        data,
        &key.sign_with(data, &critical)
    ));
    // A second creation time.
    let twice = Sig {
        extra: sub(SUB_CREATED, &now().to_be_bytes()),
        ..Sig::default()
    };
    assert!(!verify(
        public.as_bytes(),
        data,
        &key.sign_with(data, &twice)
    ));
}

/// Armor is read with its checksum, which must match; a damaged armored key fails.
#[test]
fn armor_is_checked_by_its_checksum() {
    let key = TestKey::ed25519();
    let public = key.public_armored();
    let data = b"list\n";
    let sig = key.sign(data);
    let armored = armor("SIGNATURE", &sig);
    assert!(verify(public.as_bytes(), data, armored.as_bytes()));
    // With Windows' line ends, as a release's .asc may come.
    let crlf = armored.replace('\n', "\r\n");
    assert!(verify(public.as_bytes(), data, crlf.as_bytes()));
    let crc = armored
        .lines()
        .find(|l| l.starts_with('='))
        .unwrap()
        .to_owned();
    let wrong_crc = {
        let mut c: Vec<char> = crc.chars().collect();
        c[1] = if c[1] == 'A' { 'B' } else { 'A' };
        c.into_iter().collect::<String>()
    };
    let wrong = armored.replacen(&crc, &wrong_crc, 1);
    assert_ne!(wrong, armored);
    assert!(!verify(public.as_bytes(), data, wrong.as_bytes()));
    // A key of another kind of block isn't read as a key.
    let as_sig = public.replace("PUBLIC KEY BLOCK", "SIGNATURE");
    assert!(!verify(as_sig.as_bytes(), data, &sig));
    // A damaged key's base64 (its first line's tenth character) fails its checksum.
    let mut damaged: Vec<char> = public.chars().collect();
    let first = public.find("\n\n").unwrap() + 2 + 10;
    damaged[first] = if damaged[first] == 'A' { 'B' } else { 'A' };
    let damaged: String = damaged.into_iter().collect();
    assert!(!verify(damaged.as_bytes(), data, &sig));
}

#[test]
fn garbage_fails_without_panicking() {
    // xorshift64: the same "random" bytes on every run.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let keys = both();
    let data = b"list\n";
    let sigs: Vec<Vec<u8>> = keys.iter().map(|k| k.sign(data)).collect();
    let publics: Vec<String> = keys.iter().map(TestKey::public_armored).collect();
    for round in 0..20_000 {
        let len = usize::try_from(next() % 600).unwrap();
        let mut bytes: Vec<u8> = (0..len).map(|_| next().to_le_bytes()[0]).collect();
        // Half begin like a real signature, to get past the first checks.
        let k = round % 2;
        if round % 4 < 2 && len >= 6 {
            bytes[..6].copy_from_slice(&sigs[k][..6]);
        }
        assert!(!verify(publics[k].as_bytes(), data, &bytes));
        assert!(!verify(&bytes, data, &sigs[k]));
        let text: String = bytes.iter().map(|&b| char::from(b'+' + b % 80)).collect();
        let armored = format!("-----BEGIN PGP SIGNATURE-----\n\n{text}\n=");
        assert!(!verify(publics[k].as_bytes(), data, armored.as_bytes()));
    }
    // The keys and signatures, each byte damaged in turn, and cut short.
    for (public, sig) in publics.iter().zip(&sigs) {
        let key = unarmor(public.as_bytes(), "PUBLIC KEY BLOCK").unwrap();
        for at in 0..key.len() {
            let mut bad = key.clone();
            bad[at] = next().to_le_bytes()[0];
            let _ = verify(&bad, data, sig);
            let _ = verify(&key[..at], data, sig);
        }
        for at in 0..sig.len() {
            let mut bad = sig.clone();
            bad[at] = 0xff;
            let _ = verify(&key, data, &bad);
        }
    }
}
