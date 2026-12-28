//! Windows' own check of a server's certificate. Windows fetches many of its trusted roots only
//! when a certificate asks for one, so a list of the roots it has would refuse good servers.

use crate::windows::last;
use std::io;
use windows_sys::Win32::Security::Cryptography::{
    AUTHTYPE_SERVER, CERT_CHAIN_CONTEXT, CERT_CHAIN_DISABLE_AIA, CERT_CHAIN_PARA,
    CERT_CHAIN_POLICY_IGNORE_ALL_REV_UNKNOWN_FLAGS, CERT_CHAIN_POLICY_PARA, CERT_CHAIN_POLICY_SSL,
    CERT_CHAIN_POLICY_STATUS, CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT,
    CERT_CHAIN_REVOCATION_CHECK_END_CERT, CERT_CONTEXT, CERT_OCSP_RESPONSE_PROP_ID,
    CERT_STORE_ADD_ALWAYS, CERT_STORE_PROV_MEMORY, CERT_STRONG_SIGN_OID_INFO_CHOICE,
    CERT_STRONG_SIGN_PARA, CERT_STRONG_SIGN_PARA_0, CERT_TRUST_IS_NOT_TIME_NESTED,
    CERT_TRUST_IS_OFFLINE_REVOCATION, CERT_TRUST_REVOCATION_STATUS_UNKNOWN, CRYPT_INTEGER_BLOB,
    CertAddEncodedCertificateToStore, CertCloseStore, CertFreeCertificateChain,
    CertFreeCertificateContext, CertGetCertificateChain, CertOpenStore,
    CertSetCertificateContextProperty, CertVerifyCertificateChainPolicy, HCERTCHAINENGINE,
    HCERTSTORE, HTTPSPolicyCallbackData, USAGE_MATCH_TYPE_OR, X509_ASN_ENCODING,
    szOID_CERT_STRONG_SIGN_OS_1, szOID_PKIX_KP_SERVER_AUTH,
};

/// The certificates that the server sent.
struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: opened by `check_server` and closed once.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

struct Cert(*const CERT_CONTEXT);

impl Drop for Cert {
    fn drop(&mut self) {
        // SAFETY: ours, and freed once.
        unsafe { CertFreeCertificateContext(self.0) };
    }
}

struct Chain(*mut CERT_CHAIN_CONTEXT);

impl Drop for Chain {
    fn drop(&mut self) {
        // SAFETY: ours, and freed once.
        unsafe { CertFreeCertificateChain(self.0) };
    }
}

impl Store {
    fn add(&self, der: &[u8]) -> io::Result<Cert> {
        let mut c = std::ptr::null_mut();
        let len = u32::try_from(der.len()).map_err(io::Error::other)?;
        // SAFETY: the store is open, `der` has `len` bytes, and `c` is a place for the result.
        let ok = unsafe {
            CertAddEncodedCertificateToStore(
                self.0,
                X509_ASN_ENCODING,
                der.as_ptr(),
                len,
                CERT_STORE_ADD_ALWAYS,
                &mut c,
            )
        };
        if ok == 0 { Err(last()) } else { Ok(Cert(c)) }
    }
}

/// Whether Windows trusts `cert`, with the `others` that the server sent, for a server now.
/// `ocsp` is what the server sent to show that it is not revoked, or nothing. A revoked
/// certificate is refused; when nobody can say whether it is, it passes. Of the authorities above
/// it, revocation is not asked. Weak signatures (SHA-1, RSA below 2048 bits) are refused, as
/// rustls does. **The caller checks the server's name.** An error is Windows' own text.
///
/// Windows itself fetches missing roots and answers about revocation, but no certificates from
/// addresses that this one names: it is not trusted yet.
pub fn check_server(cert: &[u8], others: &[&[u8]], ocsp: &[u8]) -> io::Result<()> {
    check(std::ptr::null_mut(), cert, others, ocsp)
}

fn check(engine: HCERTCHAINENGINE, cert: &[u8], others: &[&[u8]], ocsp: &[u8]) -> io::Result<()> {
    // SAFETY: a store in memory, which takes no parameter.
    let store = unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, std::ptr::null()) };
    if store.is_null() {
        return Err(last());
    }
    let store = Store(store);
    let cert = store.add(cert)?;
    for c in others {
        store.add(c)?;
    }
    if !ocsp.is_empty() {
        let blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(ocsp.len()).map_err(io::Error::other)?,
            pbData: ocsp.as_ptr().cast_mut(),
        };
        // SAFETY: the certificate is ours; Windows copies the bytes of the blob. When it refuses
        // them, it asks for itself.
        unsafe {
            CertSetCertificateContextProperty(
                cert.0,
                CERT_OCSP_RESPONSE_PROP_ID,
                0,
                (&raw const blob).cast(),
            )
        };
    }
    let mut strong = CERT_STRONG_SIGN_PARA {
        cbSize: size_of::<CERT_STRONG_SIGN_PARA>() as u32,
        dwInfoChoice: CERT_STRONG_SIGN_OID_INFO_CHOICE,
        Anonymous: CERT_STRONG_SIGN_PARA_0 {
            pszOID: szOID_CERT_STRONG_SIGN_OS_1.cast_mut(),
        },
    };
    let mut usage = [szOID_PKIX_KP_SERVER_AUTH.cast_mut()];
    // SAFETY: plain numbers and pointers, for which all zeros is a value.
    let mut para: CERT_CHAIN_PARA = unsafe { std::mem::zeroed() };
    para.cbSize = size_of::<CERT_CHAIN_PARA>() as u32;
    para.RequestedUsage.dwType = USAGE_MATCH_TYPE_OR;
    para.RequestedUsage.Usage.cUsageIdentifier = 1;
    para.RequestedUsage.Usage.rgpszUsageIdentifier = usage.as_mut_ptr();
    para.dwUrlRetrievalTimeout = 10_000;
    para.pStrongSignPara = &mut strong;
    let mut chain = std::ptr::null_mut();
    // SAFETY: the certificate, the store, `para`, `strong` and `usage` outlive the call; `chain`
    // is a place for the result. No engine means the user's, no time means now.
    let ok = unsafe {
        CertGetCertificateChain(
            engine,
            cert.0,
            std::ptr::null(),
            store.0,
            &para,
            CERT_CHAIN_REVOCATION_CHECK_END_CERT
                | CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT
                | CERT_CHAIN_DISABLE_AIA,
            std::ptr::null(),
            &mut chain,
        )
    };
    if ok == 0 {
        return Err(last());
    }
    let chain = Chain(chain);
    // SAFETY: as `para`; no server name, which the caller checks.
    let mut https: HTTPSPolicyCallbackData = unsafe { std::mem::zeroed() };
    https.Anonymous.cbSize = size_of::<HTTPSPolicyCallbackData>() as u32;
    https.dwAuthType = AUTHTYPE_SERVER;
    let policy = CERT_CHAIN_POLICY_PARA {
        cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
        dwFlags: CERT_CHAIN_POLICY_IGNORE_ALL_REV_UNKNOWN_FLAGS,
        pvExtraPolicyPara: (&raw mut https).cast(),
    };
    // SAFETY: as `para`.
    let mut status: CERT_CHAIN_POLICY_STATUS = unsafe { std::mem::zeroed() };
    status.cbSize = size_of::<CERT_CHAIN_POLICY_STATUS>() as u32;
    // SAFETY: the chain is ours; `policy`, `https` and `status` outlive the call.
    let ok = unsafe {
        CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain.0, &policy, &mut status)
    };
    // the call says only whether it could check; what it found is in `status`
    match (ok, status.dwError) {
        (0, _) => return Err(last()),
        (_, 0) => {}
        (_, e) => return Err(io::Error::from_raw_os_error(e.cast_signed())),
    }
    // what the policy may pass over; "not nested in time" is no error any more
    let passes = CERT_TRUST_REVOCATION_STATUS_UNKNOWN
        | CERT_TRUST_IS_OFFLINE_REVOCATION
        | CERT_TRUST_IS_NOT_TIME_NESTED;
    // SAFETY: the chain is ours, and filled by the call that made it.
    match unsafe { (*chain.0).TrustStatus.dwErrorStatus } & !passes {
        0 => Ok(()),
        bits => Err(io::Error::other(format!("trust status {bits:#x}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Cryptography::{
        CERT_CHAIN_ENGINE_CONFIG, CertCreateCertificateChainEngine, CertFreeCertificateChainEngine,
    };

    macro_rules! cert {
        ($n:literal) => {
            include_bytes!(concat!("../testdata/certs/", $n, ".der")).as_slice()
        };
    }

    /// An engine that trusts the test root alone; the user's roots stay as they are.
    struct Engine(HCERTCHAINENGINE, #[allow(dead_code)] Store);

    impl Engine {
        fn new() -> Engine {
            // SAFETY: as in `check`; the store outlives the engine.
            unsafe {
                let roots = Store(CertOpenStore(
                    CERT_STORE_PROV_MEMORY,
                    0,
                    0,
                    0,
                    std::ptr::null(),
                ));
                roots.add(cert!("root")).unwrap();
                let mut c: CERT_CHAIN_ENGINE_CONFIG = std::mem::zeroed();
                c.cbSize = size_of::<CERT_CHAIN_ENGINE_CONFIG>() as u32;
                c.hExclusiveRoot = roots.0;
                let mut e = std::ptr::null_mut();
                assert_ne!(
                    CertCreateCertificateChainEngine(&c, &mut e),
                    0,
                    "{}",
                    last()
                );
                Engine(e, roots)
            }
        }
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            // SAFETY: ours, and freed once.
            unsafe { CertFreeCertificateChainEngine(self.0) };
        }
    }

    fn code(r: io::Result<()>) -> u32 {
        r.unwrap_err().raw_os_error().unwrap_or(0).cast_unsigned()
    }

    #[test]
    fn a_good_certificate_passes_and_bad_ones_do_not() {
        let e = Engine::new();
        let mid = cert!("mid");
        check(e.0, cert!("good"), &[], &[]).unwrap();
        check(e.0, cert!("undermid"), &[mid], &[]).unwrap();
        // an answer about revocation that is none is not an answer
        check(e.0, cert!("good"), &[], b"junk").unwrap();
        let refused = |name: &str, cert, others: &[&[u8]], want: &[u32]| {
            let c = code(check(e.0, cert, others, &[]));
            assert!(want.contains(&c), "{name}: {c:#x}");
        };
        refused(
            "no intermediate",
            cert!("undermid"),
            &[],
            &[0x800B_010A, 0x800B_0109],
        );
        refused("expired", cert!("expired"), &[], &[0x800B_0101]);
        refused("for clients", cert!("client"), &[], &[0x800B_0110]);
        let e = code(check(e.0, cert!("sha1"), &[], &[]));
        assert_ne!(e, 0x800B_0109, "the root is trusted; the signature is weak");
    }

    /// The root that a server sends is not trusted for that.
    #[test]
    fn a_root_from_the_server_is_not_trusted() {
        let c = code(check_server(cert!("good"), &[cert!("root")], &[]));
        assert_eq!(c, 0x800B_0109);
        let c = code(check_server(cert!("root"), &[], &[]));
        assert_eq!(c, 0x800B_0109);
        check_server(b"no certificate", &[], &[]).unwrap_err();
    }
}
