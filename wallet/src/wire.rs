//! How secrets travel to programs: "plain", or encrypted with a key both sides agree on, as the Secret Service standard says.
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use num_bigint::BigUint;
use sha2::Sha256;
use zeroize::Zeroizing;

/// The 1024 bit group of RFC 2409, which the standard asks for.
const PRIME: &[u8] = b"FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";
pub const DH: &str = "dh-ietf1024-sha256-aes128-cbc-pkcs7";

/// `None`: secrets travel as they are.
pub type Key = Option<Zeroizing<[u8; 16]>>;

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("the system gives no random numbers");
    b
}

/// Agrees on a key with a program, from its public number. Gives ours and the key.
pub fn agree(theirs: &[u8]) -> Option<(Vec<u8>, Key)> {
    let prime = BigUint::parse_bytes(PRIME, 16)?;
    let theirs = BigUint::from_bytes_be(theirs);
    let one = BigUint::from(1u8);
    // 0, 1 and p-1 would make the key known to everybody.
    if theirs <= one || theirs >= &prime - &one {
        return None;
    }
    let mine = BigUint::from_bytes_be(&*Zeroizing::new(random::<128>()));
    let shared = Zeroizing::new(theirs.modpow(&mine, &prime).to_bytes_be());
    let mut full = Zeroizing::new([0; 128]);
    full[128 - shared.len()..].copy_from_slice(&shared);
    let mut key = Zeroizing::new([0; 16]);
    hkdf::Hkdf::<Sha256>::new(None, &*full).expand(&[], &mut *key).ok()?;
    Some((BigUint::from(2u8).modpow(&mine, &prime).to_bytes_be(), Some(key)))
}

/// Gives the start value and the packed secret.
pub fn pack(key: &Key, secret: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let Some(k) = key else { return (vec![], secret.into()) };
    let iv = random::<16>();
    (iv.into(), cbc::Encryptor::<aes::Aes128>::new((&**k).into(), &iv.into()).encrypt_padded_vec_mut::<Pkcs7>(secret))
}
pub fn unpack(key: &Key, iv: &[u8], secret: &[u8]) -> Option<Vec<u8>> {
    let Some(k) = key else { return Some(secret.into()) };
    let iv: [u8; 16] = iv.try_into().ok()?;
    cbc::Decryptor::<aes::Aes128>::new((&**k).into(), &iv.into()).decrypt_padded_vec_mut::<Pkcs7>(secret).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks() {
        let (_, key) = agree(&BigUint::from(2u8).pow(900).to_bytes_be()).unwrap();
        for (k, s) in [(&key, &b"hunter2"[..]), (&key, b""), (&None, b"plain")] {
            let (iv, p) = pack(k, s);
            assert_eq!(unpack(k, &iv, &p).as_deref(), Some(s));
        }
        assert!(unpack(&key, b"short", b"x").is_none());
        for weak in [&[][..], &[0], &[1], &[255; 128]] {
            assert!(agree(weak).is_none());
        }
    }
}
