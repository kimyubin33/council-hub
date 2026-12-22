//! The isolated USB build trusts only the public certificate created for this
//! run. The HTTPS API and notification WebSocket use the same trust store.
use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};

pub(crate) fn tls() -> Result<Option<ClientConfig>, ()> {
    let Some(cert) = option_env!("COUNCIL_ANDROID_TRIAL_CERT") else {
        return Ok(None);
    };
    let bytes = data_encoding::BASE64
        .decode(cert.as_bytes())
        .map_err(|_| ())?;
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(bytes)).map_err(|_| ())?;
    // This debug-only loopback connection reuses the Android clients' provider.
    // Keep the choice explicit and revisit it if the pinned rustls API changes.
    #[expect(
        deprecated,
        reason = "use the same ring provider as reqwest 0.12 for local USB"
    )]
    let provider = rustls::crypto::ring::default_provider();
    Ok(Some(
        ClientConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()
            .map_err(|_| ())?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}
