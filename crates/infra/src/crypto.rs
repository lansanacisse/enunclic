//! Chiffrement des données personnelles.
//!
//! Chaque compte possède sa clé (DEK), elle-même chiffrée par une clé maître (KEK).
//! Format d'un contenu chiffré : version (1 octet), nonce (24 octets), XChaCha20-Poly1305.
//! Le compte, la colonne et la ligne sont authentifiés : un contenu déplacé devient illisible.

use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hmac::{Hmac, Mac};
use secrecy::{ExposeSecret, SecretString};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("clé absente ou mal formée")]
    InvalidKey,
    #[error("clé maître inconnue")]
    UnknownMasterKey,
    #[error("contenu altéré ou clé incorrecte")]
    Decrypt,
    #[error("chiffrement impossible")]
    Encrypt,
    #[error("contenu déchiffré illisible")]
    Format,
    #[error("aléa système indisponible")]
    Random,
}

type Key = Zeroizing<[u8; 32]>;

pub fn random<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| CryptoError::Random)?;
    Ok(bytes)
}

/// Emplacement d'une donnée chiffrée.
#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub user: Uuid,
    pub column: &'static str,
    /// Identifiant de la ligne, ou celui du compte s'il n'y a qu'une ligne par compte.
    pub row: Uuid,
}

impl Slot {
    fn aad(&self) -> Vec<u8> {
        // Longueurs fixes, sauf la colonne placée à la fin : aucune ambiguïté possible.
        [
            self.user.as_bytes().as_slice(),
            self.row.as_bytes(),
            self.column.as_bytes(),
        ]
        .concat()
    }
}

fn seal(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::InvalidKey)?;
    let nonce: [u8; NONCE_LEN] = random()?;
    let body = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encrypt)?;
    let mut out = Vec::with_capacity(1 + NONCE_LEN + body.len());
    out.push(VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let (version, rest) = sealed.split_first().ok_or(CryptoError::Decrypt)?;
    let (nonce, body) = rest
        .split_first_chunk::<NONCE_LEN>()
        .ok_or(CryptoError::Decrypt)?;
    if *version != VERSION {
        return Err(CryptoError::Decrypt);
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::InvalidKey)?;
    cipher
        .decrypt(&XNonce::from(*nonce), Payload { msg: body, aad })
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::Decrypt)
}

/// Clé d'un compte, effacée de la mémoire à la fin de son usage.
pub struct UserKey(Key);

impl UserKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Ok(Self(Zeroizing::new(random()?)))
    }

    pub fn seal(&self, slot: Slot, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        seal(&self.0, &slot.aad(), plaintext)
    }

    pub fn open(&self, slot: Slot, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        open(&self.0, &slot.aad(), sealed)
    }

    pub fn seal_json<T: Serialize>(&self, slot: Slot, value: &T) -> Result<Vec<u8>, CryptoError> {
        let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| CryptoError::Format)?);
        self.seal(slot, &json)
    }

    pub fn open_json<T: DeserializeOwned>(
        &self,
        slot: Slot,
        sealed: &[u8],
    ) -> Result<T, CryptoError> {
        serde_json::from_slice(&self.open(slot, sealed)?).map_err(|_| CryptoError::Format)
    }
}

pub struct WrappedKey {
    pub kek_id: String,
    pub bytes: Vec<u8>,
}

/// Clés maîtres. La première chiffre, toutes déchiffrent, ce qui permet d'en changer.
pub struct Keyring {
    masters: Vec<(String, Key)>,
    email_key: Key,
}

impl Keyring {
    /// `masters` : liste « identifiant:clé en base64 » séparée par des virgules.
    pub fn new(masters: &SecretString, email_key: &SecretString) -> Result<Self, CryptoError> {
        let masters = masters
            .expose_secret()
            .split(',')
            .map(|entry| {
                let (id, key) = entry
                    .trim()
                    .split_once(':')
                    .ok_or(CryptoError::InvalidKey)?;
                if id.is_empty() {
                    return Err(CryptoError::InvalidKey);
                }
                Ok((id.to_owned(), decode_key(key)?))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            masters,
            email_key: decode_key(email_key.expose_secret())?,
        })
    }

    pub fn wrap(&self, user: Uuid, key: &UserKey) -> Result<WrappedKey, CryptoError> {
        let (id, master) = self.masters.first().ok_or(CryptoError::UnknownMasterKey)?;
        Ok(WrappedKey {
            kek_id: id.clone(),
            bytes: seal(master, user.as_bytes(), key.0.as_slice())?,
        })
    }

    pub fn unwrap(&self, user: Uuid, wrapped: &WrappedKey) -> Result<UserKey, CryptoError> {
        let (_, master) = self
            .masters
            .iter()
            .find(|(id, _)| *id == wrapped.kek_id)
            .ok_or(CryptoError::UnknownMasterKey)?;
        let plain = open(master, user.as_bytes(), &wrapped.bytes)?;
        let key = <[u8; 32]>::try_from(plain.as_slice()).map_err(|_| CryptoError::Format)?;
        Ok(UserKey(Zeroizing::new(key)))
    }

    /// Empreinte servant à retrouver un compte sans stocker son e-mail en clair.
    pub fn email_hash(&self, email: &str) -> Result<[u8; 32], CryptoError> {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(self.email_key.as_slice())
            .map_err(|_| CryptoError::InvalidKey)?;
        mac.update(email.as_bytes());
        Ok(mac.finalize().into_bytes().into())
    }
}

fn decode_key(raw: &str) -> Result<Key, CryptoError> {
    let bytes = Zeroizing::new(
        STANDARD
            .decode(raw.trim())
            .map_err(|_| CryptoError::InvalidKey)?,
    );
    <[u8; 32]>::try_from(bytes.as_slice())
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::InvalidKey)
}

#[must_use]
pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyring(ids: &[(&str, u8)]) -> Keyring {
        let list: Vec<String> = ids
            .iter()
            .map(|(id, b)| format!("{id}:{}", STANDARD.encode([*b; 32])))
            .collect();
        Keyring::new(&list.join(",").into(), &STANDARD.encode([9u8; 32]).into()).unwrap()
    }

    fn slot(user: u128, row: u128) -> Slot {
        Slot {
            user: Uuid::from_u128(user),
            column: "test",
            row: Uuid::from_u128(row),
        }
    }

    #[test]
    fn content_is_bound_to_its_slot() {
        let key = UserKey::generate().unwrap();
        let sealed = key.seal(slot(1, 1), b"secret").unwrap();
        assert_eq!(key.open(slot(1, 1), &sealed).unwrap().as_slice(), b"secret");
        assert_eq!(
            key.open(slot(2, 1), &sealed).err(),
            Some(CryptoError::Decrypt)
        );
        assert_eq!(
            key.open(slot(1, 2), &sealed).err(),
            Some(CryptoError::Decrypt)
        );
        let other_column = Slot {
            column: "autre",
            ..slot(1, 1)
        };
        assert_eq!(
            key.open(other_column, &sealed).err(),
            Some(CryptoError::Decrypt)
        );
    }

    #[test]
    fn any_altered_byte_is_detected() {
        let key = UserKey::generate().unwrap();
        let sealed = key.seal(slot(1, 1), b"secret").unwrap();
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(key.open(slot(1, 1), &bad).is_err());
            assert!(key.open(slot(1, 1), &sealed[..i]).is_err());
        }
    }

    #[test]
    fn the_same_text_never_encrypts_twice_alike() {
        let key = UserKey::generate().unwrap();
        assert_ne!(
            key.seal(slot(1, 1), b"a").unwrap(),
            key.seal(slot(1, 1), b"a").unwrap()
        );
    }

    #[test]
    fn master_keys_can_be_rotated() {
        let user = Uuid::from_u128(1);
        let key = UserKey::generate().unwrap();
        let wrapped = keyring(&[("k1", 1)]).wrap(user, &key).unwrap();
        let sealed = key.seal(slot(1, 1), b"secret").unwrap();

        let rotated = keyring(&[("k2", 2), ("k1", 1)]);
        let reopened = rotated.unwrap(user, &wrapped).unwrap();
        assert_eq!(
            reopened.open(slot(1, 1), &sealed).unwrap().as_slice(),
            b"secret"
        );
        assert_eq!(rotated.wrap(user, &key).unwrap().kek_id, "k2");

        assert_eq!(
            keyring(&[("k2", 2)]).unwrap(user, &wrapped).err(),
            Some(CryptoError::UnknownMasterKey)
        );
        assert!(rotated.unwrap(Uuid::from_u128(2), &wrapped).is_err());
    }

    #[test]
    fn malformed_keys_are_refused() {
        let good: SecretString = STANDARD.encode([1u8; 32]).into();
        for bad in ["", "k1", "k1:abc", ":AAAA", "k1:AAAA"] {
            assert!(
                Keyring::new(&bad.to_owned().into(), &good).is_err(),
                "{bad}"
            );
        }
    }
}
