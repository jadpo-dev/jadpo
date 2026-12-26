//! Signing in to a broker with SASL (chunk L2g): PLAIN (RFC 4616), the
//! username and password as they are, sent only over TLS or to this
//! machine; and SCRAM-SHA-256 and SCRAM-SHA-512 (RFC 5802 and 7677), where
//! the password never leaves the server and the server proves it holds
//! it too. Nothing here is logged: an error names the step, never a value.

use hmac::{Hmac, KeyInit, Mac};
use jadpo_std::SaslMechanism;
use sha2::{Digest, Sha256, Sha512};

/// The hash a SCRAM mechanism uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha512,
}

impl Hash {
    pub fn of(mechanism: SaslMechanism) -> Option<Hash> {
        match mechanism {
            SaslMechanism::Plain => None,
            SaslMechanism::ScramSha256 => Some(Hash::Sha256),
            SaslMechanism::ScramSha512 => Some(Hash::Sha512),
        }
    }

    pub fn digest(self, bytes: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => Sha256::digest(bytes).to_vec(),
            Hash::Sha512 => Sha512::digest(bytes).to_vec(),
        }
    }

    pub fn mac(self, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        match self {
            Hash::Sha256 => {
                let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) else {
                    return Vec::new();
                };
                for part in parts {
                    mac.update(part);
                }
                mac.finalize().into_bytes().to_vec()
            }
            Hash::Sha512 => {
                let Ok(mut mac) = <Hmac<Sha512> as KeyInit>::new_from_slice(key) else {
                    return Vec::new();
                };
                for part in parts {
                    mac.update(part);
                }
                mac.finalize().into_bytes().to_vec()
            }
        }
    }

    /// `Hi()`: PBKDF2 with this hash's HMAC, one block.
    pub fn salted(self, password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
        let mut u = self.mac(password, &[salt, &1u32.to_be_bytes()]);
        let mut out = u.clone();
        for _ in 1..iterations {
            u = self.mac(password, &[&u]);
            for (o, b) in out.iter_mut().zip(&u) {
                *o ^= b;
            }
        }
        out
    }
}

/// The name a broker knows `mechanism` by.
pub fn name(mechanism: SaslMechanism) -> &'static str {
    match mechanism {
        SaslMechanism::Plain => "PLAIN",
        SaslMechanism::ScramSha256 => "SCRAM-SHA-256",
        SaslMechanism::ScramSha512 => "SCRAM-SHA-512",
    }
}

/// PLAIN's one message.
pub fn plain(username: &str, password: &str) -> Vec<u8> {
    let mut out = vec![0u8];
    out.extend_from_slice(username.as_bytes());
    out.push(0);
    out.extend_from_slice(password.as_bytes());
    out
}

/// A username as SCRAM writes it: `=` and `,` escaped.
pub fn escaped(username: &str) -> String {
    username.replace('=', "=3D").replace(',', "=2C")
}

/// Why a SCRAM conversation failed: the step, never a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed(pub &'static str);

/// One SCRAM conversation, from the client's side.
pub struct Scram {
    hash: Hash,
    password: String,
    nonce: String,
    first_bare: String,
    /// What the server's last message must be signed with, once the
    /// client's proof is sent.
    server_signature: Option<Vec<u8>>,
}

impl std::fmt::Debug for Scram {
    /// Never the password or the conversation.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scram")
            .field("hash", &self.hash)
            .finish_non_exhaustive()
    }
}

impl Scram {
    /// A conversation signing in `username` with `password`, its nonce
    /// made from `random`, the host's random bytes.
    pub fn new(hash: Hash, username: &str, password: &str, random: &[u8]) -> Scram {
        let nonce = jadpo_value::encoding::to_base64(random)
            .replace(['+', '/', '='], "")
            .replace(',', "");
        let first_bare = format!("n={},r={nonce}", escaped(username));
        Scram {
            hash,
            password: password.to_string(),
            nonce,
            first_bare,
            server_signature: None,
        }
    }

    /// The client's first message.
    pub fn first(&self) -> Vec<u8> {
        format!("n,,{}", self.first_bare).into_bytes()
    }

    /// The client's final message, answering the server's first.
    pub fn answer(&mut self, server_first: &[u8]) -> Result<Vec<u8>, Failed> {
        let server_first =
            std::str::from_utf8(server_first).map_err(|_| Failed("the server's first message"))?;
        let field = |name: &str| {
            server_first
                .split(',')
                .find_map(|part| part.strip_prefix(name))
                .map(str::to_string)
        };
        let nonce = field("r=").ok_or(Failed("the server's nonce"))?;
        if !nonce.starts_with(&self.nonce) || nonce.len() <= self.nonce.len() {
            return Err(Failed("the server's nonce, which must extend the client's"));
        }
        let salt = field("s=")
            .and_then(|salt| jadpo_value::encoding::from_base64(&salt))
            .ok_or(Failed("the server's salt"))?;
        let iterations: u32 = field("i=")
            .and_then(|count| count.parse().ok())
            .filter(|count| (1..=1_000_000).contains(count))
            .ok_or(Failed("the server's iteration count"))?;
        let salted = self
            .hash
            .salted(self.password.as_bytes(), &salt, iterations);
        let client_key = self.hash.mac(&salted, &[b"Client Key"]);
        let stored_key = self.hash.digest(&client_key);
        let without_proof = format!("c=biws,r={nonce}");
        let auth = format!("{},{server_first},{without_proof}", self.first_bare);
        let signature = self.hash.mac(&stored_key, &[auth.as_bytes()]);
        let proof: Vec<u8> = client_key
            .iter()
            .zip(&signature)
            .map(|(k, s)| k ^ s)
            .collect();
        let server_key = self.hash.mac(&salted, &[b"Server Key"]);
        self.server_signature = Some(self.hash.mac(&server_key, &[auth.as_bytes()]));
        Ok(format!(
            "{without_proof},p={}",
            jadpo_value::encoding::to_base64(&proof)
        )
        .into_bytes())
    }

    /// Checks the server's final message: that it holds the password too.
    pub fn verify(&self, server_final: &[u8]) -> Result<(), Failed> {
        let text =
            std::str::from_utf8(server_final).map_err(|_| Failed("the server's final message"))?;
        if text.starts_with("e=") {
            return Err(Failed("the server refused the credential"));
        }
        let given = text
            .strip_prefix("v=")
            .and_then(jadpo_value::encoding::from_base64)
            .ok_or(Failed("the server's signature"))?;
        match &self.server_signature {
            Some(expected) if *expected == given => Ok(()),
            _ => Err(Failed(
                "the server's signature, which doesn't prove it holds the password",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7677's worked example of SCRAM-SHA-256.
    #[test]
    fn scram_sha_256_matches_rfc_7677() {
        let mut scram = Scram {
            hash: Hash::Sha256,
            password: "pencil".into(),
            nonce: "rOprNGfwEbeRWgbNEkqO".into(),
            first_bare: "n=user,r=rOprNGfwEbeRWgbNEkqO".into(),
            server_signature: None,
        };
        assert_eq!(scram.first(), b"n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let last = scram
            .answer(b"r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096")
            .unwrap();
        assert_eq!(
            String::from_utf8(last).unwrap(),
            "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="
        );
        assert_eq!(
            scram.verify(b"v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4="),
            Ok(())
        );
        assert!(scram.verify(b"v=AAAA").is_err());
        assert!(scram.verify(b"e=invalid-proof").is_err());
    }

    #[test]
    fn a_server_nonce_that_doesnt_extend_the_clients_is_refused() {
        let mut scram = Scram::new(Hash::Sha512, "shop", "secret", &[7; 18]);
        assert!(scram.answer(b"r=other,s=AAAA,i=4096").is_err());
        let first = String::from_utf8(scram.first()).unwrap();
        assert!(first.starts_with("n,,n=shop,r="), "{first}");
        assert!(!first.contains("secret"));
    }

    #[test]
    fn plain_is_the_username_and_password_after_nuls() {
        assert_eq!(plain("shop", "pw"), b"\0shop\0pw");
        assert_eq!(escaped("a=b,c"), "a=3Db=2Cc");
    }
}
