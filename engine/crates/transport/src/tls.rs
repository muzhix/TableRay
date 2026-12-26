use std::sync::{Arc, OnceLock};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as RustlsError, RootCertStore, SignatureScheme,
};
use tableray_domain::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect, TlsPolicy};

static CRYPTO_INIT: OnceLock<()> = OnceLock::new();

#[allow(deprecated)]
fn ring_provider() -> CryptoProvider {
    // TableRay intentionally standardizes on pure-Rust/ring rather than aws-lc-rs
    // to avoid CMake/C++ native build dependencies in the core static library.
    rustls::crypto::ring::default_provider()
}

/// Installs the process-wide `ring` crypto provider for `rustls 0.23` idempotently.
pub fn ensure_crypto_provider() {
    CRYPTO_INIT.get_or_init(|| {
        let _ = ring_provider().install_default();
    });
}

/// Resolved TLS client configuration shared by both MySQL 8.4 and PostgreSQL 17 drivers.
#[derive(Debug, Clone)]
pub enum TlsClientPlan {
    Disabled,
    Enabled {
        client_config: Arc<ClientConfig>,
        verify_hostname: bool,
        verify_ca: bool,
        custom_ca_pem: Option<String>,
    },
}

/// Parses one or more PEM-encoded X.509 certificates into DER format.
pub fn parse_pem_certificates(pem: &str) -> Result<Vec<CertificateDer<'static>>, EngineError> {
    let mut certs = Vec::new();
    for item in CertificateDer::pem_slice_iter(pem.as_bytes()) {
        let cert = item.map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Invalid custom CA PEM certificate: {err}"),
                "Verify the custom CA certificate file is valid PEM-encoded X.509 data.",
            )
        })?;
        certs.push(cert);
    }
    if certs.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "Custom CA PEM contains no X.509 certificates.",
            "Provide at least one BEGIN CERTIFICATE block in the custom CA file.",
        ));
    }
    Ok(certs)
}

/// Builds a strict 4-tier `rustls::ClientConfig` enforcing TableRay's no-silent-downgrade contract.
pub fn build_tls_client_plan(policy: &TlsPolicy) -> Result<TlsClientPlan, EngineError> {
    ensure_crypto_provider();

    match policy {
        TlsPolicy::Disabled => Ok(TlsClientPlan::Disabled),
        TlsPolicy::VerifyFull { custom_ca_pem } => {
            let root_store = build_root_store(custom_ca_pem.as_deref())?;
            let provider = Arc::new(ring_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|err| tls_config_err("protocol versions", err))?
                .with_root_certificates(root_store)
                .with_no_client_auth();
            Ok(TlsClientPlan::Enabled {
                client_config: Arc::new(config),
                verify_hostname: true,
                verify_ca: true,
                custom_ca_pem: custom_ca_pem.clone(),
            })
        }
        TlsPolicy::VerifyCa { custom_ca_pem } => {
            let root_store = build_root_store(custom_ca_pem.as_deref())?;
            let provider = Arc::new(ring_provider());
            let inner = WebPkiServerVerifier::builder_with_provider(
                Arc::new(root_store),
                Arc::clone(&provider),
            )
            .build()
            .map_err(|err| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("Failed to construct VerifyCA certificate verifier: {err}"),
                    "Check the provided CA certificates.",
                )
            })?;
            let verifier = VerifyCaOnlyVerifier { inner };
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|err| tls_config_err("protocol versions", err))?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth();
            Ok(TlsClientPlan::Enabled {
                client_config: Arc::new(config),
                verify_hostname: false,
                verify_ca: true,
                custom_ca_pem: custom_ca_pem.clone(),
            })
        }
        TlsPolicy::RequiredNoVerify => {
            let provider = Arc::new(ring_provider());
            let verifier = NoIdentityServerCertVerifier {
                provider: Arc::clone(&provider),
            };
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|err| tls_config_err("protocol versions", err))?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth();
            Ok(TlsClientPlan::Enabled {
                client_config: Arc::new(config),
                verify_hostname: false,
                verify_ca: false,
                custom_ca_pem: None,
            })
        }
    }
}

fn build_root_store(custom_ca_pem: Option<&str>) -> Result<RootCertStore, EngineError> {
    let mut store = RootCertStore::empty();
    if let Some(pem) = custom_ca_pem {
        for cert in parse_pem_certificates(pem)? {
            store.add(cert).map_err(|err| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("Failed to register custom CA certificate: {err}"),
                    "Ensure the CA certificate is a valid X.509 root or intermediate.",
                )
            })?;
        }
    } else {
        store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    Ok(store)
}

fn tls_config_err(stage: &str, err: RustlsError) -> EngineError {
    EngineError::new(
        ErrorCategory::Network,
        ExecutionPhase::Connect,
        KnownEffect::None,
        false,
        format!("Failed to initialize TLS configuration ({stage}): {err}"),
        "Check TLS policy settings and retry.",
    )
}

/// Verifies certificate chain validity and signature against trusted CAs,
/// intentionally skipping only hostname/IP SAN matching (`TlsPolicy::VerifyCa`).
#[derive(Debug)]
struct VerifyCaOnlyVerifier {
    inner: Arc<WebPkiServerVerifier>,
}

impl ServerCertVerifier for VerifyCaOnlyVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        match self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Ok(verified) => Ok(verified),
            Err(RustlsError::InvalidCertificate(
                rustls::CertificateError::NotValidForName
                | rustls::CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            Err(other) => Err(other),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Requires TLS encryption while accepting any server certificate (`TlsPolicy::RequiredNoVerify`).
#[derive(Debug)]
struct NoIdentityServerCertVerifier {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for NoIdentityServerCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_all_four_tls_policies_explicitly() {
        assert!(matches!(
            build_tls_client_plan(&TlsPolicy::Disabled).expect("disabled"),
            TlsClientPlan::Disabled
        ));

        match build_tls_client_plan(&TlsPolicy::VerifyFull {
            custom_ca_pem: None,
        })
        .expect("verify_full")
        {
            TlsClientPlan::Enabled {
                verify_hostname,
                verify_ca,
                ..
            } => {
                assert!(verify_hostname);
                assert!(verify_ca);
            }
            TlsClientPlan::Disabled => panic!("expected TLS enabled"),
        }

        match build_tls_client_plan(&TlsPolicy::VerifyCa {
            custom_ca_pem: None,
        })
        .expect("verify_ca")
        {
            TlsClientPlan::Enabled {
                verify_hostname,
                verify_ca,
                ..
            } => {
                assert!(!verify_hostname);
                assert!(verify_ca);
            }
            TlsClientPlan::Disabled => panic!("expected TLS enabled"),
        }

        match build_tls_client_plan(&TlsPolicy::RequiredNoVerify).expect("required_no_verify") {
            TlsClientPlan::Enabled {
                verify_hostname,
                verify_ca,
                ..
            } => {
                assert!(!verify_hostname);
                assert!(!verify_ca);
            }
            TlsClientPlan::Disabled => panic!("expected TLS enabled"),
        }
    }

    #[test]
    fn rejects_invalid_custom_ca_pem_without_silent_downgrade() {
        let err = build_tls_client_plan(&TlsPolicy::VerifyFull {
            custom_ca_pem: Some("not-a-valid-pem".to_owned()),
        })
        .expect_err("invalid PEM must fail");
        assert_eq!(err.category, ErrorCategory::Network);
        assert_eq!(err.phase, ExecutionPhase::Connect);
    }
}
