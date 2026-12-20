//! The few cryptographic pieces of `gvnix serve`, all from `ring` (already a dependency
//! through rustls): random tokens, PBKDF2 password hashes, constant-time comparison, and
//! Ed25519 signatures of the Public snippet bundle (owner 2026-12-12: our key signs, users
//! verify with the public key compiled in or saved in `$GVNIX_HOME/keys`).

use ring::rand::{SecureRandom, SystemRandom};
use std::num::NonZeroU32;

/// PBKDF2-SHA256 rounds for a new password hash (OWASP 2023's figure for SHA-256).
pub const PBKDF2_ROUNDS: u32 = 600_000;

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// `n` random bytes from the system's generator.
pub fn random(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    SystemRandom::new()
        .fill(&mut v)
        .expect("the system random generator");
    v
}

/// A random token: 32 bytes, hex.
pub fn token() -> String {
    hex(&random(32))
}

/// Equal without telling, by its timing, where two byte strings first differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `pbkdf2-sha256$ROUNDS$SALT$HASH` (hex), for `serve.password_hash` in config.yml.
pub fn hash_password(pw: &str) -> String {
    let salt = random(16);
    let mut out = [0u8; 32];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ROUNDS).expect("non-zero"),
        &salt,
        pw.as_bytes(),
        &mut out,
    );
    format!("pbkdf2-sha256${PBKDF2_ROUNDS}${}${}", hex(&salt), hex(&out))
}

/// Checks a stored hash's form (at start-up: a typo must not lock everyone out silently).
pub fn check_hash_form(h: &str) -> Result<(), String> {
    parse_hash(h).map(|_| ())
}

fn parse_hash(h: &str) -> Result<(NonZeroU32, Vec<u8>, Vec<u8>), String> {
    let bad = || {
        "serve.password_hash is not a pbkdf2-sha256$ROUNDS$SALT$HASH value (write it with `gvnix serve --set-password`)".to_string()
    };
    let mut it = h.split('$');
    if it.next() != Some("pbkdf2-sha256") {
        return Err(bad());
    }
    let rounds = it
        .next()
        .and_then(|r| r.parse::<u32>().ok())
        .and_then(NonZeroU32::new)
        .ok_or_else(bad)?;
    let salt = it.next().and_then(unhex).ok_or_else(bad)?;
    let hash = it.next().and_then(unhex).ok_or_else(bad)?;
    if it.next().is_some() || salt.len() < 8 || hash.len() != 32 {
        return Err(bad());
    }
    Ok((rounds, salt, hash))
}

pub fn verify_password(stored: &str, pw: &str) -> bool {
    let Ok((rounds, salt, hash)) = parse_hash(stored) else {
        return false;
    };
    ring::pbkdf2::verify(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        &salt,
        pw.as_bytes(),
        &hash,
    )
    .is_ok()
}

/// A public key file: `gvnix-snippets-key v1 KEYID HEX32` on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub id: String,
    pub key: Vec<u8>,
}

impl PublicKey {
    pub fn parse(text: &str) -> Result<Self, String> {
        let w: Vec<&str> = text.split_whitespace().collect();
        match w.as_slice() {
            ["gvnix-snippets-key", "v1", id, k] => {
                let key = unhex(k)
                    .filter(|k| k.len() == 32)
                    .ok_or("not a 32-byte key")?;
                Ok(Self {
                    id: id.to_string(),
                    key,
                })
            }
            _ => Err("not a `gvnix-snippets-key v1 KEYID HEX` line".into()),
        }
    }

    pub fn line(&self) -> String {
        format!("gvnix-snippets-key v1 {} {}\n", self.id, hex(&self.key))
    }
}

/// A detached signature file: `gvnix-snippets-sig v1 KEYID HEX64`.
pub fn parse_sig(text: &str) -> Result<(String, Vec<u8>), String> {
    let w: Vec<&str> = text.split_whitespace().collect();
    match w.as_slice() {
        ["gvnix-snippets-sig", "v1", id, s] => {
            let sig = unhex(s)
                .filter(|s| s.len() == 64)
                .ok_or("not a 64-byte signature")?;
            Ok((id.to_string(), sig))
        }
        _ => Err("not a `gvnix-snippets-sig v1 KEYID HEX` line".into()),
    }
}

/// Verifies `data` against a signature file with one of the trusted keys (by key id).
pub fn verify(data: &[u8], sig_text: &str, keys: &[PublicKey]) -> Result<String, String> {
    let (id, sig) = parse_sig(sig_text)?;
    let k = keys
        .iter()
        .find(|k| k.id == id)
        .ok_or_else(|| format!("signed by key {id:?}, which is not trusted here"))?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &k.key)
        .verify(data, &sig)
        .map_err(|_| format!("the signature by key {id:?} does not match"))?;
    Ok(id)
}

/// A new key pair (the owner's, offline): the PKCS#8 private key and the public key line.
pub fn keygen(id: &str) -> Result<(Vec<u8>, PublicKey), String> {
    use ring::signature::KeyPair as _;
    let rng = SystemRandom::new();
    let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(|e| e.to_string())?;
    let kp =
        ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| e.to_string())?;
    Ok((
        pkcs8.as_ref().to_vec(),
        PublicKey {
            id: id.to_string(),
            key: kp.public_key().as_ref().to_vec(),
        },
    ))
}

/// The signature file for `data`, by the PKCS#8 private key.
pub fn sign(pkcs8: &[u8], id: &str, data: &[u8]) -> Result<String, String> {
    let kp = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| e.to_string())?;
    Ok(format!(
        "gvnix-snippets-sig v1 {id} {}\n",
        hex(kp.sign(data).as_ref())
    ))
}

// --- a self-signed certificate for `gvnix serve` off this computer (owner 2026-12-12: HTTPS by
// default, the user accepts the certificate once). ECDSA P-256 + SHA-256: every browser takes
// it (not Ed25519). The DER is written here: a few fixed shapes, no new crate.

fn der(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    let n = body.len();
    if n < 0x80 {
        v.push(n as u8);
    } else {
        let len = n.to_be_bytes();
        let skip = len.iter().take_while(|b| **b == 0).count();
        v.push(0x80 | (len.len() - skip) as u8);
        v.extend_from_slice(&len[skip..]);
    }
    v.extend_from_slice(body);
    v
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

fn oid(dotted: &[u64]) -> Vec<u8> {
    let mut b = vec![(dotted[0] * 40 + dotted[1]) as u8];
    for &n in &dotted[2..] {
        let mut groups = vec![(n & 0x7f) as u8];
        let mut m = n >> 7;
        while m > 0 {
            groups.push(0x80 | (m & 0x7f) as u8);
            m >>= 7;
        }
        groups.reverse();
        b.extend(groups);
    }
    der(0x06, &b)
}

/// (year, month, day, hour, minute, second) in UTC from Unix seconds.
fn civil(secs: u64) -> (i64, i64, i64, u64, u64, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // days to civil date (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, rem / 3600, rem / 60 % 60, rem % 60)
}

/// `YYMMDDHHMMSSZ` (UTCTime, years 1950-2049) from Unix seconds.
fn utc_time(secs: u64) -> Vec<u8> {
    let (y, m, d, h, mi, s) = civil(secs);
    let t = format!("{:02}{m:02}{d:02}{h:02}{mi:02}{s:02}Z", y % 100);
    der(0x17, t.as_bytes())
}

/// `2026-12-12T16:31:38Z` from Unix seconds (the log's time).
pub fn iso_time(secs: u64) -> String {
    let (y, m, d, h, mi, s) = civil(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// A self-signed server certificate and its key: (certificate DER, PKCS#8 key DER).
pub fn self_signed(
    common_name: &str,
    dns: &[String],
    ips: &[std::net::IpAddr],
    not_before: u64,
    not_after: u64,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
        .map_err(|_| "cannot make a key".to_string())?;
    let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
        .map_err(|_| "cannot read the new key".to_string())?;
    let ecdsa_sha256 = seq(&[oid(&[1, 2, 840, 10045, 4, 3, 2])]);
    let name = seq(&[der(
        0x31,
        &seq(&[oid(&[2, 5, 4, 3]), der(0x0c, common_name.as_bytes())]),
    )]);
    let mut serial = random(16);
    serial[0] = (serial[0] & 0x7f) | 0x40;
    let spki = seq(&[
        seq(&[
            oid(&[1, 2, 840, 10045, 2, 1]),
            oid(&[1, 2, 840, 10045, 3, 1, 7]),
        ]),
        der(0x03, &[&[0u8][..], kp.public_key().as_ref()].concat()),
    ]);
    let mut alt = Vec::new();
    for d in dns {
        alt.push(der(0x82, d.as_bytes()));
    }
    for ip in ips {
        match ip {
            std::net::IpAddr::V4(a) => alt.push(der(0x87, &a.octets())),
            std::net::IpAddr::V6(a) => alt.push(der(0x87, &a.octets())),
        }
    }
    let critical = der(0x01, &[0xff]);
    let extensions = der(
        0xa3,
        &seq(&[
            seq(&[oid(&[2, 5, 29, 17]), der(0x04, &seq(&alt))]),
            // basicConstraints: not a CA
            seq(&[oid(&[2, 5, 29, 19]), critical.clone(), der(0x04, &seq(&[]))]),
            // keyUsage: digitalSignature
            seq(&[
                oid(&[2, 5, 29, 15]),
                critical,
                der(0x04, &der(0x03, &[0x07, 0x80])),
            ]),
            // extKeyUsage: serverAuth
            seq(&[
                oid(&[2, 5, 29, 37]),
                der(0x04, &seq(&[oid(&[1, 3, 6, 1, 5, 5, 7, 3, 1])])),
            ]),
        ]),
    );
    let tbs = seq(&[
        der(0xa0, &der(0x02, &[2])),
        der(0x02, &serial),
        ecdsa_sha256.clone(),
        name.clone(),
        seq(&[utc_time(not_before), utc_time(not_after)]),
        name,
        spki,
        extensions,
    ]);
    let sig = kp
        .sign(&rng, &tbs)
        .map_err(|_| "cannot sign the certificate".to_string())?;
    let cert = seq(&[
        tbs,
        ecdsa_sha256,
        der(0x03, &[&[0u8][..], sig.as_ref()].concat()),
    ]);
    Ok((cert, pkcs8.as_ref().to_vec()))
}

/// Unix seconds now.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The SHA-256 fingerprint as browsers show it: `AB:CD:…`.
pub fn fingerprint(cert_der: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, cert_der)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// PEM text of DER bytes.
pub fn pem(label: &str, der_bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::new();
    for c in der_bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                b64.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                b64.push('=');
            }
        }
    }
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords() {
        let h = hash_password("correct horse");
        check_hash_form(&h).unwrap();
        assert!(verify_password(&h, "correct horse"));
        assert!(!verify_password(&h, "correct hors"));
        assert!(!verify_password("pbkdf2-sha256$1$00$00", "x"));
        assert!(check_hash_form("plain-password").is_err());
    }

    #[test]
    fn signatures() {
        let (sk, pk) = keygen("t1").unwrap();
        let data = b"{\"snippets\":[]}";
        let sig = sign(&sk, "t1", data).unwrap();
        let keys = [PublicKey::parse(&pk.line()).unwrap()];
        assert_eq!(verify(data, &sig, &keys).unwrap(), "t1");
        // one byte changed: refused
        assert!(
            verify(b"{\"snippets\":[ ]}", &sig, &keys)
                .unwrap_err()
                .contains("does not match")
        );
        // an unknown key: refused
        let (_, other) = keygen("t2").unwrap();
        assert!(
            verify(data, &sig, &[other])
                .unwrap_err()
                .contains("not trusted")
        );
    }

    #[test]
    fn constant_time_equal() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
    }

    #[test]
    fn a_self_signed_certificate_serves_tls() {
        use rustls::pki_types::pem::PemObject as _;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
        let (cert, key) = self_signed(
            "gvnix serve test",
            &["localhost".into()],
            &["127.0.0.1".parse().unwrap()],
            now() - 60,
            now() + 365 * 86_400,
        )
        .unwrap();
        assert_eq!(fingerprint(&cert).len(), 32 * 3 - 1);
        // the PEM reads back to the same DER
        let back = CertificateDer::from_pem_slice(pem("CERTIFICATE", &cert).as_bytes()).unwrap();
        assert_eq!(back.as_ref(), &cert[..]);
        let k = PrivateKeyDer::from_pem_slice(pem("PRIVATE KEY", &key).as_bytes()).unwrap();
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let server = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![back.clone()], k)
            .unwrap();
        // a client that trusts this certificate completes a handshake and checks the name
        let mut roots = rustls::RootCertStore::empty();
        roots.add(back).unwrap();
        let client = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        for name in ["localhost", "127.0.0.1"] {
            let mut c = rustls::ClientConnection::new(
                std::sync::Arc::new(client.clone()),
                ServerName::try_from(name).unwrap().to_owned(),
            )
            .unwrap();
            let mut s = rustls::ServerConnection::new(std::sync::Arc::new(server.clone())).unwrap();
            for _ in 0..10 {
                let mut buf = Vec::new();
                while c.wants_write() {
                    c.write_tls(&mut buf).unwrap();
                }
                s.read_tls(&mut &buf[..]).unwrap();
                s.process_new_packets().unwrap();
                buf.clear();
                while s.wants_write() {
                    s.write_tls(&mut buf).unwrap();
                }
                c.read_tls(&mut &buf[..]).unwrap();
                c.process_new_packets()
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
                if !c.is_handshaking() && !s.is_handshaking() {
                    break;
                }
            }
            assert!(!c.is_handshaking(), "{name}: the handshake did not finish");
        }
        // another name is refused
        let mut c = rustls::ClientConnection::new(
            std::sync::Arc::new(client),
            ServerName::try_from("example.org").unwrap().to_owned(),
        )
        .unwrap();
        let mut s = rustls::ServerConnection::new(std::sync::Arc::new(server)).unwrap();
        let mut failed = false;
        for _ in 0..10 {
            let mut buf = Vec::new();
            while c.wants_write() {
                c.write_tls(&mut buf).unwrap();
            }
            s.read_tls(&mut &buf[..]).unwrap();
            if s.process_new_packets().is_err() {
                break;
            }
            buf.clear();
            while s.wants_write() {
                s.write_tls(&mut buf).unwrap();
            }
            c.read_tls(&mut &buf[..]).unwrap();
            if c.process_new_packets().is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed, "a wrong name was accepted");
    }

    #[test]
    fn utc_times() {
        assert_eq!(&utc_time(0)[2..], b"700101000000Z");
        assert_eq!(&utc_time(1_765_500_000)[2..], b"251212004000Z");
        assert_eq!(iso_time(1_765_500_000), "2025-12-12T00:40:00Z");
    }
}
