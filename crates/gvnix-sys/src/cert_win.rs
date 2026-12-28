//! Windows' own check of a server's certificate. Windows fetches many of its trusted roots only
//! when a certificate asks for one, so a list of the roots it has would refuse good servers.

use crate::windows::last;
use std::io;
use windows_sys::Win32::Security::Cryptography::{
    AUTHTYPE_SERVER, CERT_CHAIN_CONTEXT, CERT_CHAIN_PARA,
    CERT_CHAIN_POLICY_IGNORE_ALL_REV_UNKNOWN_FLAGS, CERT_CHAIN_POLICY_PARA, CERT_CHAIN_POLICY_SSL,
    CERT_CHAIN_POLICY_STATUS, CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT,
    CERT_CHAIN_REVOCATION_CHECK_END_CERT, CERT_CONTEXT, CERT_STORE_ADD_ALWAYS,
    CERT_STORE_PROV_MEMORY, CertAddEncodedCertificateToStore, CertCloseStore,
    CertFreeCertificateChain, CertFreeCertificateContext, CertGetCertificateChain, CertOpenStore,
    CertVerifyCertificateChainPolicy, HCERTSTORE, HTTPSPolicyCallbackData, USAGE_MATCH_TYPE_OR,
    X509_ASN_ENCODING, szOID_PKIX_KP_SERVER_AUTH,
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

/// Whether Windows trusts `cert`, with the `others` that the server sent, for a server now. A
/// revoked certificate is refused; when nobody can say whether it is, it passes. **The caller
/// checks the server's name.** An error is Windows' own text.
pub fn check_server(cert: &[u8], others: &[&[u8]]) -> io::Result<()> {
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
    let mut usage = [szOID_PKIX_KP_SERVER_AUTH.cast_mut()];
    // SAFETY: plain numbers and pointers, for which all zeros is a value.
    let mut para: CERT_CHAIN_PARA = unsafe { std::mem::zeroed() };
    para.cbSize = size_of::<CERT_CHAIN_PARA>() as u32;
    para.RequestedUsage.dwType = USAGE_MATCH_TYPE_OR;
    para.RequestedUsage.Usage.cUsageIdentifier = 1;
    para.RequestedUsage.Usage.rgpszUsageIdentifier = usage.as_mut_ptr();
    para.dwUrlRetrievalTimeout = 10_000;
    let mut chain = std::ptr::null_mut();
    // SAFETY: the certificate, the store, `para` and `usage` outlive the call; `chain` is a place
    // for the result. No engine means the user's, no time means now.
    let ok = unsafe {
        CertGetCertificateChain(
            std::ptr::null_mut(),
            cert.0,
            std::ptr::null(),
            store.0,
            &para,
            CERT_CHAIN_REVOCATION_CHECK_END_CERT | CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT,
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
        (0, _) => Err(last()),
        (_, 0) => Ok(()),
        (_, e) => Err(io::Error::from_raw_os_error(e.cast_signed())),
    }
}
