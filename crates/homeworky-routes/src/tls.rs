//! TLS 1.3 hybrid post-quantum key exchange (RFC 10024 `X25519MLKEM768`) and
//! observable connection telemetry for opted-in metered routes.
//!
//! Security boundaries enforced here:
//! - Hybrid confidentiality (`X25519MLKEM768`, IANA `0x11EC`, TLS 1.3 only) is
//!   strictly distinguished from classical X.509 certificate authentication
//!   (`rustls-webpki` + `ring` RSA/ECDSA/Ed25519).
//! - No claim is made of post-quantum certificate identity (ML-DSA), NIST FIPS
//!   140-3 module validation, or remote provider hybrid support until an actual
//!   handshake negotiates `TLSv1.3` + `X25519MLKEM768`.
//! - [`TlsKeyExchangePolicy::StrictHybrid`] is fail-closed: it refuses plaintext
//!   endpoints, refuses unavailable hybrid backends before opening a socket,
//!   offers only TLS 1.3 with `X25519MLKEM768`, and re-verifies the negotiated
//!   protocol version and key-exchange group before transmitting any HTTP bytes.
//! - Diagnostic records never include credentials, headers, URLs/paths, or
//!   assignment text.

use std::fmt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use homeworky::json::JsonValue;
use rustls::client::Resumption;
use rustls::crypto::CryptoProvider;
use rustls::{
    ALL_VERSIONS, ClientConfig, ClientConnection, NamedGroup, ProtocolVersion, RootCertStore,
    StreamOwned,
};
use rustls_pki_types::{CertificateDer, ServerName};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout,
    TcpConnector, Transport, TransportAdapter,
};

/// IANA TLS Supported Groups code point for RFC 10024 `X25519MLKEM768`.
pub const RFC10024_X25519MLKEM768_CODEPOINT: u16 = 0x11EC;

/// Key-exchange policy applied to an opted-in metered HTTPS route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsKeyExchangePolicy {
    /// Prefer RFC 10024 `X25519MLKEM768` in TLS 1.3 when the active backend
    /// supports it, while permitting classical TLS key exchange if the remote
    /// endpoint does not support hybrid PQ. The actual negotiated group and TLS
    /// version are always recorded accurately without claiming hybrid when
    /// classical was negotiated.
    PreferredHybrid,
    /// Fail-closed TLS 1.3-only policy requiring RFC 10024 `X25519MLKEM768`.
    /// Refuses plaintext endpoints, refuses backends lacking hybrid support
    /// before network I/O, and aborts before sending HTTP headers or payload if
    /// the peer does not negotiate TLS 1.3 + `X25519MLKEM768`.
    StrictHybrid,
    /// Classical-only key exchange (`X25519`, `secp256r1`, `secp384r1`) via
    /// `ring`. Never claims hybrid confidentiality.
    ClassicalOnly,
}

impl TlsKeyExchangePolicy {
    /// Stable lowercase identifier for receipts and JSON diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PreferredHybrid => "preferred_hybrid",
            Self::StrictHybrid => "strict_hybrid",
            Self::ClassicalOnly => "classical_only",
        }
    }
}

/// Cryptographic backend selected for TLS key exchange and record protection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsCryptoBackend {
    /// `ring` symmetric/WebPKI/X25519 primitives composed with pure-Rust
    /// `libcrux-ml-kem` (FIPS 203 ML-KEM-768) for RFC 10024 `X25519MLKEM768`.
    RingWithLibcruxMlKem,
    /// Unmodified `rustls::crypto::ring` provider (classical key exchange only;
    /// no post-quantum KEM support).
    RingClassicalOnly,
}

impl TlsCryptoBackend {
    /// Returns the default backend compiled into this build.
    #[must_use]
    pub const fn default_for_build() -> Self {
        #[cfg(feature = "hybrid-pq")]
        {
            Self::RingWithLibcruxMlKem
        }
        #[cfg(not(feature = "hybrid-pq"))]
        {
            Self::RingClassicalOnly
        }
    }

    /// Stable lowercase backend label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RingWithLibcruxMlKem => "ring+libcrux-ml-kem",
            Self::RingClassicalOnly => "ring-classical-only",
        }
    }

    /// Returns `true` when this backend is compiled and qualified to offer RFC
    /// 10024 `X25519MLKEM768`.
    #[must_use]
    pub const fn supports_x25519mlkem768(self) -> bool {
        match self {
            Self::RingWithLibcruxMlKem => cfg!(feature = "hybrid-pq"),
            Self::RingClassicalOnly => false,
        }
    }
}

/// Measured transport confidentiality posture for an observed connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfidentialityPosture {
    /// Connection negotiated TLS 1.3 with RFC 10024 `X25519MLKEM768` (`0x11EC`).
    HybridPostQuantum,
    /// Connection negotiated a classical TLS key-exchange group.
    ClassicalOnly,
    /// Connection used loopback plaintext HTTP without TLS (local tests only).
    PlaintextLoopback,
    /// TLS handshake did not report a known key-exchange group (for example a
    /// resumed TLS 1.2 session or uncompleted/unsupported path).
    Unknown,
}

impl ConfidentialityPosture {
    /// Stable lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HybridPostQuantum => "hybrid_post_quantum_x25519mlkem768",
            Self::ClassicalOnly => "classical_only",
            Self::PlaintextLoopback => "plaintext_loopback",
            Self::Unknown => "unknown",
        }
    }
}

/// Server authentication posture (distinct from key-exchange confidentiality).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthenticationPosture {
    /// Standard classical X.509 `WebPKI` chain and hostname validation via
    /// `rustls-webpki` + `ring` (RSA, ECDSA P-256/P-384, Ed25519). No
    /// post-quantum certificate identity (ML-DSA) is claimed.
    ClassicalWebPki,
    /// No TLS authentication (loopback plaintext HTTP).
    None,
}

impl AuthenticationPosture {
    /// Stable lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClassicalWebPki => "classical_webpki_x509",
            Self::None => "none",
        }
    }
}

/// Non-secret diagnostic record of the actual TLS parameters negotiated on a
/// single route call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsNegotiationRecord {
    /// Sanitized endpoint host (never includes userinfo, path, query, or secrets).
    pub endpoint_host: String,
    /// Policy requested for the call.
    pub policy: TlsKeyExchangePolicy,
    /// Cryptographic backend used.
    pub backend: TlsCryptoBackend,
    /// Actual negotiated TLS protocol version (for example `"TLSv1.3"`).
    pub protocol_version: Option<String>,
    /// Actual negotiated key-exchange group name (for example `"X25519MLKEM768"`).
    pub negotiated_group: Option<String>,
    /// Actual negotiated IANA TLS Supported Groups code point (for example `0x11EC`).
    pub negotiated_group_codepoint: Option<u16>,
    /// Actual negotiated TLS cipher suite name.
    pub cipher_suite: Option<String>,
    /// Measured confidentiality posture derived strictly from the negotiated
    /// TLS version and key-exchange group (not provider capability alone).
    pub confidentiality: ConfidentialityPosture,
    /// Server authentication posture (always separate from hybrid confidentiality).
    pub authentication: AuthenticationPosture,
    /// Whether active post-quantum certificate identity is claimed (always `false`).
    pub pq_identity_claimed: bool,
    /// Whether the active crypto stack claims NIST FIPS 140-3 validation (always `false`).
    pub nist_fips_validated: bool,
}

impl TlsNegotiationRecord {
    /// Builds a record for a plaintext loopback HTTP test/local call.
    #[must_use]
    pub fn plaintext_loopback(
        endpoint_host: &str,
        policy: TlsKeyExchangePolicy,
        backend: TlsCryptoBackend,
    ) -> Self {
        Self {
            endpoint_host: endpoint_host.to_owned(),
            policy,
            backend,
            protocol_version: None,
            negotiated_group: None,
            negotiated_group_codepoint: None,
            cipher_suite: None,
            confidentiality: ConfidentialityPosture::PlaintextLoopback,
            authentication: AuthenticationPosture::None,
            pq_identity_claimed: false,
            nist_fips_validated: false,
        }
    }

    /// Returns `true` strictly when the connection actually negotiated TLS 1.3
    /// with RFC 10024 `X25519MLKEM768` (`0x11EC`).
    #[must_use]
    pub fn negotiated_hybrid_x25519mlkem768(&self) -> bool {
        self.confidentiality == ConfidentialityPosture::HybridPostQuantum
            && self.protocol_version.as_deref() == Some("TLSv1.3")
            && self.negotiated_group_codepoint == Some(RFC10024_X25519MLKEM768_CODEPOINT)
    }

    /// Serializes this diagnostic record to JSON (contains zero secrets or assignment text).
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let opt_str = |v: &Option<String>| match v {
            Some(s) => JsonValue::string(s),
            None => JsonValue::Null,
        };
        let codepoint = self
            .negotiated_group_codepoint
            .map_or(JsonValue::Null, |c| JsonValue::u64(u64::from(c)));
        JsonValue::Object(vec![
            (
                "endpoint_host".into(),
                JsonValue::string(&self.endpoint_host),
            ),
            ("policy".into(), JsonValue::string(self.policy.as_str())),
            ("backend".into(), JsonValue::string(self.backend.as_str())),
            ("protocol_version".into(), opt_str(&self.protocol_version)),
            ("negotiated_group".into(), opt_str(&self.negotiated_group)),
            ("negotiated_group_codepoint".into(), codepoint),
            ("cipher_suite".into(), opt_str(&self.cipher_suite)),
            (
                "confidentiality".into(),
                JsonValue::string(self.confidentiality.as_str()),
            ),
            (
                "authentication".into(),
                JsonValue::string(self.authentication.as_str()),
            ),
            (
                "pq_identity_claimed".into(),
                JsonValue::Bool(self.pq_identity_claimed),
            ),
            (
                "nist_fips_validated".into(),
                JsonValue::Bool(self.nist_fips_validated),
            ),
        ])
    }
}

/// Evaluation entry for one candidate rustls cryptographic provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderEvaluation {
    /// Candidate provider identifier.
    pub name: String,
    /// Resolved crate version(s) or upstream status.
    pub resolved_version: String,
    /// Whether enabled in the current default build of `homeworky-routes`.
    pub enabled_in_default_build: bool,
    /// Whether this provider supports RFC 10024 `X25519MLKEM768`.
    pub supports_x25519mlkem768: bool,
    /// Native build toolchain requirements beyond the standard Rust + C compiler baseline.
    pub extra_native_toolchain: String,
    /// Concise factual note covering trade-offs and limitations.
    pub note: String,
}

impl ProviderEvaluation {
    /// Serializes this evaluation entry to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("name".into(), JsonValue::string(&self.name)),
            (
                "resolved_version".into(),
                JsonValue::string(&self.resolved_version),
            ),
            (
                "enabled_in_default_build".into(),
                JsonValue::Bool(self.enabled_in_default_build),
            ),
            (
                "supports_x25519mlkem768".into(),
                JsonValue::Bool(self.supports_x25519mlkem768),
            ),
            (
                "extra_native_toolchain".into(),
                JsonValue::string(&self.extra_native_toolchain),
            ),
            ("note".into(), JsonValue::string(&self.note)),
        ])
    }
}

/// Structured inventory of resolved TLS capabilities for `homeworky-routes`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct TlsCapabilityInventory {
    /// Target operating system (`std::env::consts::OS`).
    pub platform_os: String,
    /// Target CPU architecture (`std::env::consts::ARCH`).
    pub platform_arch: String,
    /// Active default crypto backend in this build.
    pub default_backend: TlsCryptoBackend,
    /// Whether the `hybrid-pq` Cargo feature is compiled in.
    pub hybrid_pq_feature_enabled: bool,
    /// Whether RFC 10024 `X25519MLKEM768` (`0x11EC`) is available in this build.
    pub rfc10024_x25519mlkem768_supported: bool,
    /// IANA code point for `X25519MLKEM768`.
    pub rfc10024_codepoint: u16,
    /// Certificate verification backend (kept separate from hybrid key exchange).
    pub certificate_validation_backend: String,
    /// Whether post-quantum certificate identity (ML-DSA) is supported (always `false`).
    pub pq_certificate_identity_supported: bool,
    /// Whether NIST FIPS 140-3 validation is claimed (always `false`).
    pub nist_fips_validated: bool,
    /// Whether core `homeworky` HTTP remains strictly loopback-only (`true`).
    pub core_http_loopback_only: bool,
    /// Candidate providers evaluated for `homeworky-routes`.
    pub evaluated_providers: Vec<ProviderEvaluation>,
}

impl TlsCapabilityInventory {
    /// Serializes this capability inventory to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("platform_os".into(), JsonValue::string(&self.platform_os)),
            (
                "platform_arch".into(),
                JsonValue::string(&self.platform_arch),
            ),
            (
                "default_backend".into(),
                JsonValue::string(self.default_backend.as_str()),
            ),
            (
                "hybrid_pq_feature_enabled".into(),
                JsonValue::Bool(self.hybrid_pq_feature_enabled),
            ),
            (
                "rfc10024_x25519mlkem768_supported".into(),
                JsonValue::Bool(self.rfc10024_x25519mlkem768_supported),
            ),
            (
                "rfc10024_codepoint".into(),
                JsonValue::u64(u64::from(self.rfc10024_codepoint)),
            ),
            (
                "certificate_validation_backend".into(),
                JsonValue::string(&self.certificate_validation_backend),
            ),
            (
                "pq_certificate_identity_supported".into(),
                JsonValue::Bool(self.pq_certificate_identity_supported),
            ),
            (
                "nist_fips_validated".into(),
                JsonValue::Bool(self.nist_fips_validated),
            ),
            (
                "core_http_loopback_only".into(),
                JsonValue::Bool(self.core_http_loopback_only),
            ),
            (
                "evaluated_providers".into(),
                JsonValue::Array(
                    self.evaluated_providers
                        .iter()
                        .map(ProviderEvaluation::to_json)
                        .collect(),
                ),
            ),
        ])
    }
}

/// Returns the factual capability inventory for the compiled `homeworky-routes`
/// TLS stack without performing any network call.
#[must_use]
pub fn tls_capability_inventory() -> TlsCapabilityInventory {
    let default_backend = TlsCryptoBackend::default_for_build();
    let hybrid_enabled = cfg!(feature = "hybrid-pq");
    TlsCapabilityInventory {
        platform_os: std::env::consts::OS.to_owned(),
        platform_arch: std::env::consts::ARCH.to_owned(),
        default_backend,
        hybrid_pq_feature_enabled: hybrid_enabled,
        rfc10024_x25519mlkem768_supported: default_backend.supports_x25519mlkem768(),
        rfc10024_codepoint: RFC10024_X25519MLKEM768_CODEPOINT,
        certificate_validation_backend:
            "rustls-webpki 0.103.x + ring 0.17.x + webpki-roots 1.0.x (classical X.509 RSA/ECDSA/Ed25519)"
                .to_owned(),
        pq_certificate_identity_supported: false,
        nist_fips_validated: false,
        core_http_loopback_only: true,
        evaluated_providers: vec![
            ProviderEvaluation {
                name: "ring+libcrux-ml-kem".into(),
                resolved_version: if hybrid_enabled {
                    "rustls 0.23.49 + ring 0.17.14 + libcrux-ml-kem 0.0.13 (mlkem768)".into()
                } else {
                    "libcrux-ml-kem disabled (--no-default-features)".into()
                },
                enabled_in_default_build: hybrid_enabled,
                supports_x25519mlkem768: hybrid_enabled,
                extra_native_toolchain: "none (pure Rust ML-KEM-768 with runtime SIMD/portable dispatch; ring uses existing cc baseline)".into(),
                note: "Composes RFC 10024 X25519MLKEM768 (0x11EC, TLS 1.3 only) while retaining ring + rustls-webpki classical certificate verification. Not NIST FIPS 140-3 validated; classical certificate identity only.".into(),
            },
            ProviderEvaluation {
                name: "ring".into(),
                resolved_version: "rustls 0.23.49 + ring 0.17.14".into(),
                enabled_in_default_build: true,
                supports_x25519mlkem768: false,
                extra_native_toolchain: "none beyond existing cc baseline".into(),
                note: "Deprecated upstream in rustls 0.23.48+ for lacking post-quantum key exchange. Retained for classical symmetric ciphers, RNG, X25519, and classical WebPKI certificate validation.".into(),
            },
            ProviderEvaluation {
                name: "aws-lc-rs".into(),
                resolved_version: "not linked in default build (rustls 0.23.49 optional feature aws_lc_rs)".into(),
                enabled_in_default_build: false,
                supports_x25519mlkem768: true,
                extra_native_toolchain: "cmake build-dependency and C/assembly AWS-LC build (prebuilt-nasm on Windows x86/x86_64; CMake/bindgen fallback on non-covered toolchains or FIPS mode)".into(),
                note: "Maintained upstream rustls default PQ provider, excluded from default homeworky-routes build to preserve the cross-platform no-CMake/NASM constraint and avoid native build churn.".into(),
            },
        ],
    }
}

/// Pure-Rust FIPS 203 ML-KEM-768 + `ring` X25519 hybrid key exchange following
/// RFC 10024 (`X25519MLKEM768`, IANA code point `0x11EC`).
#[cfg(feature = "hybrid-pq")]
pub mod hybrid_kx {
    use libcrux_ml_kem::{
        KEY_GENERATION_SEED_SIZE, SHARED_SECRET_SIZE,
        mlkem768::{self, MlKem768Ciphertext, MlKem768PrivateKey, MlKem768PublicKey},
    };
    use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, SharedSecret, SupportedKxGroup};
    use rustls::ffdhe_groups::FfdheGroup;
    use rustls::{Error, NamedGroup, PeerMisbehaved, ProtocolVersion};
    use zeroize::{Zeroize, Zeroizing};

    /// Length of an X25519 public key share in bytes.
    pub const X25519_SHARE_LEN: usize = 32;
    /// Length of an ML-KEM-768 encapsulation key (client share) in bytes.
    pub const MLKEM768_ENCAP_KEY_LEN: usize = 1184;
    /// Length of an ML-KEM-768 ciphertext (server share) in bytes.
    pub const MLKEM768_CIPHERTEXT_LEN: usize = 1088;
    /// Total RFC 10024 `X25519MLKEM768` client `KeyShareEntry` length (`1184 + 32`).
    pub const CLIENT_SHARE_LEN: usize = MLKEM768_ENCAP_KEY_LEN + X25519_SHARE_LEN;
    /// Total RFC 10024 `X25519MLKEM768` server `KeyShareEntry` length (`1088 + 32`).
    pub const SERVER_SHARE_LEN: usize = MLKEM768_CIPHERTEXT_LEN + X25519_SHARE_LEN;

    const INVALID_KEY_SHARE: Error = Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare);

    /// RFC 10024 `X25519MLKEM768` (`0x11EC`) TLS 1.3 hybrid key-exchange group
    /// combining `libcrux-ml-kem` (FIPS 203 ML-KEM-768) and `ring` X25519.
    pub static X25519MLKEM768: &dyn SupportedKxGroup = &X25519MlKem768Group;

    static MLKEM768: &dyn SupportedKxGroup = &MlKem768Group;

    fn fill_secure_random(buf: &mut [u8]) -> Result<(), Error> {
        #[allow(deprecated)]
        let rng = rustls::crypto::ring::default_provider().secure_random;
        rng.fill(buf).map_err(Error::from)
    }

    #[derive(Debug)]
    struct MlKem768Group;

    impl SupportedKxGroup for MlKem768Group {
        fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
            let mut seed = [0u8; KEY_GENERATION_SEED_SIZE];
            fill_secure_random(&mut seed)?;
            let key_pair = mlkem768::generate_key_pair(seed);
            seed.zeroize();
            let (sk, pk) = key_pair.into_parts();
            Ok(Box::new(ActiveMlKem768 {
                sk: Box::new(sk),
                pk_bytes: pk.as_slice().to_vec(),
            }))
        }

        fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
            let pk = MlKem768PublicKey::try_from(client_share).map_err(|_| INVALID_KEY_SHARE)?;
            if !mlkem768::validate_public_key(&pk) {
                return Err(INVALID_KEY_SHARE);
            }
            let mut randomness = [0u8; SHARED_SECRET_SIZE];
            fill_secure_random(&mut randomness)?;
            let (ct, mut ss) = mlkem768::encapsulate(&pk, randomness);
            randomness.zeroize();
            let secret = SharedSecret::from(ss.as_slice());
            ss.zeroize();
            Ok(CompletedKeyExchange {
                group: NamedGroup::MLKEM768,
                pub_key: ct.as_slice().to_vec(),
                secret,
            })
        }

        fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
            None
        }

        fn name(&self) -> NamedGroup {
            NamedGroup::MLKEM768
        }

        fn fips(&self) -> bool {
            false
        }

        fn usable_for_version(&self, version: ProtocolVersion) -> bool {
            version == ProtocolVersion::TLSv1_3
        }
    }

    struct ActiveMlKem768 {
        sk: Box<MlKem768PrivateKey>,
        pk_bytes: Vec<u8>,
    }

    impl ActiveKeyExchange for ActiveMlKem768 {
        fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
            let ct = MlKem768Ciphertext::try_from(peer_pub_key).map_err(|_| INVALID_KEY_SHARE)?;
            let mut ss = mlkem768::decapsulate(&self.sk, &ct);
            let secret = SharedSecret::from(ss.as_slice());
            ss.zeroize();
            Ok(secret)
        }

        fn pub_key(&self) -> &[u8] {
            &self.pk_bytes
        }

        fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
            None
        }

        fn group(&self) -> NamedGroup {
            NamedGroup::MLKEM768
        }
    }

    #[derive(Debug)]
    struct X25519MlKem768Group;

    impl SupportedKxGroup for X25519MlKem768Group {
        fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
            let classical = rustls::crypto::ring::kx_group::X25519.start()?;
            let post_quantum = MLKEM768.start()?;
            // RFC 10024: X25519MLKEM768 puts the ML-KEM-768 encapsulation key first,
            // followed by the 32-byte X25519 public key.
            let mut combined_pub_key = Vec::with_capacity(CLIENT_SHARE_LEN);
            combined_pub_key.extend_from_slice(post_quantum.pub_key());
            combined_pub_key.extend_from_slice(classical.pub_key());
            Ok(Box::new(ActiveX25519MlKem768 {
                classical,
                post_quantum,
                combined_pub_key,
            }))
        }

        fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
            if client_share.len() != CLIENT_SHARE_LEN {
                return Err(INVALID_KEY_SHARE);
            }
            let (pq_share, classical_share) = client_share.split_at(MLKEM768_ENCAP_KEY_LEN);
            let cl = rustls::crypto::ring::kx_group::X25519.start_and_complete(classical_share)?;
            let pq = MLKEM768.start_and_complete(pq_share)?;

            // RFC 10024: server share is ML-KEM-768 ciphertext || X25519 share;
            // shared secret is ML-KEM-768 shared secret || X25519 shared secret.
            let mut combined_pub_key = Vec::with_capacity(SERVER_SHARE_LEN);
            combined_pub_key.extend_from_slice(&pq.pub_key);
            combined_pub_key.extend_from_slice(&cl.pub_key);

            let mut combined_secret = Zeroizing::new(Vec::with_capacity(
                pq.secret.secret_bytes().len() + cl.secret.secret_bytes().len(),
            ));
            combined_secret.extend_from_slice(pq.secret.secret_bytes());
            combined_secret.extend_from_slice(cl.secret.secret_bytes());

            Ok(CompletedKeyExchange {
                group: NamedGroup::X25519MLKEM768,
                pub_key: combined_pub_key,
                secret: SharedSecret::from(combined_secret.as_slice()),
            })
        }

        fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
            None
        }

        fn name(&self) -> NamedGroup {
            NamedGroup::X25519MLKEM768
        }

        fn fips(&self) -> bool {
            false
        }

        fn usable_for_version(&self, version: ProtocolVersion) -> bool {
            version == ProtocolVersion::TLSv1_3
        }
    }

    struct ActiveX25519MlKem768 {
        classical: Box<dyn ActiveKeyExchange>,
        post_quantum: Box<dyn ActiveKeyExchange>,
        combined_pub_key: Vec<u8>,
    }

    impl ActiveKeyExchange for ActiveX25519MlKem768 {
        fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
            if peer_pub_key.len() != SERVER_SHARE_LEN {
                return Err(INVALID_KEY_SHARE);
            }
            let (pq_share, classical_share) = peer_pub_key.split_at(MLKEM768_CIPHERTEXT_LEN);
            let cl = self.classical.complete(classical_share)?;
            let pq = self.post_quantum.complete(pq_share)?;

            let mut combined_secret = Zeroizing::new(Vec::with_capacity(
                pq.secret_bytes().len() + cl.secret_bytes().len(),
            ));
            combined_secret.extend_from_slice(pq.secret_bytes());
            combined_secret.extend_from_slice(cl.secret_bytes());
            Ok(SharedSecret::from(combined_secret.as_slice()))
        }

        fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
            Some((self.classical.group(), self.classical.pub_key()))
        }

        fn complete_hybrid_component(
            self: Box<Self>,
            peer_pub_key: &[u8],
        ) -> Result<SharedSecret, Error> {
            self.classical.complete(peer_pub_key)
        }

        fn pub_key(&self) -> &[u8] {
            &self.combined_pub_key
        }

        fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
            None
        }

        fn group(&self) -> NamedGroup {
            NamedGroup::X25519MLKEM768
        }
    }
}

/// Constructs a classical-only `rustls` [`CryptoProvider`] backed by `ring`
/// (`X25519`, `secp256r1`, `secp384r1` only).
#[must_use]
pub fn classical_crypto_provider() -> CryptoProvider {
    #[allow(deprecated)]
    let mut provider = rustls::crypto::ring::default_provider();
    provider.kx_groups = vec![
        rustls::crypto::ring::kx_group::X25519,
        rustls::crypto::ring::kx_group::SECP256R1,
        rustls::crypto::ring::kx_group::SECP384R1,
    ];
    provider
}

/// Constructs a preferred-hybrid `rustls` [`CryptoProvider`] that puts RFC
/// 10024 `X25519MLKEM768` first and retains classical `X25519`, `secp256r1`,
/// and `secp384r1` as fallback groups alongside `ring` + `rustls-webpki`
/// certificate validation.
///
/// # Errors
///
/// Returns an error if the `hybrid-pq` Cargo feature is not compiled in.
pub fn hybrid_crypto_provider() -> Result<CryptoProvider, String> {
    #[cfg(feature = "hybrid-pq")]
    {
        #[allow(deprecated)]
        let mut provider = rustls::crypto::ring::default_provider();
        provider.kx_groups = vec![
            hybrid_kx::X25519MLKEM768,
            rustls::crypto::ring::kx_group::X25519,
            rustls::crypto::ring::kx_group::SECP256R1,
            rustls::crypto::ring::kx_group::SECP384R1,
        ];
        Ok(provider)
    }
    #[cfg(not(feature = "hybrid-pq"))]
    {
        Err("hybrid post-quantum TLS (RFC 10024 X25519MLKEM768) is not compiled in (feature 'hybrid-pq' disabled)".into())
    }
}

/// Constructs a fail-closed strict-hybrid `rustls` [`CryptoProvider`] offering
/// ONLY RFC 10024 `X25519MLKEM768` (`0x11EC`) and TLS 1.3 cipher suites.
///
/// # Errors
///
/// Returns an error if the `hybrid-pq` Cargo feature is not compiled in.
pub fn strict_hybrid_crypto_provider() -> Result<CryptoProvider, String> {
    #[cfg(feature = "hybrid-pq")]
    {
        #[allow(deprecated)]
        let mut provider = rustls::crypto::ring::default_provider();
        provider.cipher_suites = vec![
            rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384,
            rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256,
            rustls::crypto::ring::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
        ];
        provider.kx_groups = vec![hybrid_kx::X25519MLKEM768];
        Ok(provider)
    }
    #[cfg(not(feature = "hybrid-pq"))]
    {
        Err("strict hybrid TLS 1.3 refused: RFC 10024 X25519MLKEM768 is not available in this build (feature 'hybrid-pq' disabled)".into())
    }
}

/// Validates whether `(policy, backend)` is qualified before attempting any
/// network connection.
///
/// # Errors
///
/// Returns a descriptive refusal error when [`TlsKeyExchangePolicy::StrictHybrid`]
/// is requested on a backend lacking qualified RFC 10024 `X25519MLKEM768`.
pub fn validate_policy_and_backend(
    policy: TlsKeyExchangePolicy,
    backend: TlsCryptoBackend,
) -> Result<(), String> {
    if policy == TlsKeyExchangePolicy::StrictHybrid && !backend.supports_x25519mlkem768() {
        return Err(format!(
            "strict hybrid TLS 1.3 refused: RFC 10024 X25519MLKEM768 is unavailable on backend '{}' (no silent classical fallback)",
            backend.as_str()
        ));
    }
    Ok(())
}

/// Builds a `rustls` [`ClientConfig`] for the requested policy, backend, and
/// root certificate set.
///
/// Standard X.509 `WebPKI` certificate and hostname verification is always
/// enforced via `rustls-webpki` + `ring` (never disabled).
///
/// # Errors
///
/// Returns an error when strict hybrid is requested without a qualified hybrid
/// backend, when custom root certificates contain no parsable anchors, or when
/// `rustls` rejects the protocol/provider combination.
pub fn build_client_config(
    policy: TlsKeyExchangePolicy,
    backend: TlsCryptoBackend,
    custom_roots: Option<&[CertificateDer<'static>]>,
) -> Result<Arc<ClientConfig>, String> {
    validate_policy_and_backend(policy, backend)?;

    let provider = match (policy, backend) {
        (TlsKeyExchangePolicy::StrictHybrid, TlsCryptoBackend::RingWithLibcruxMlKem) => {
            strict_hybrid_crypto_provider()?
        }
        (TlsKeyExchangePolicy::StrictHybrid, TlsCryptoBackend::RingClassicalOnly) => {
            return Err(
                "strict hybrid TLS 1.3 refused: backend 'ring-classical-only' does not support RFC 10024 X25519MLKEM768 (no silent classical fallback)".into(),
            );
        }
        (TlsKeyExchangePolicy::PreferredHybrid, TlsCryptoBackend::RingWithLibcruxMlKem) => {
            if backend.supports_x25519mlkem768() {
                hybrid_crypto_provider()?
            } else {
                classical_crypto_provider()
            }
        }
        (TlsKeyExchangePolicy::PreferredHybrid, TlsCryptoBackend::RingClassicalOnly)
        | (TlsKeyExchangePolicy::ClassicalOnly, _) => classical_crypto_provider(),
    };

    let root_store = if let Some(certs) = custom_roots {
        let mut store = RootCertStore::empty();
        let (added, _ignored) = store.add_parsable_certificates(certs.iter().cloned());
        if added == 0 {
            return Err("custom TLS root certificate list contained zero valid anchors".into());
        }
        store
    } else {
        RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        }
    };

    let versions = if policy == TlsKeyExchangePolicy::StrictHybrid {
        &[&rustls::version::TLS13][..]
    } else {
        ALL_VERSIONS
    };

    let mut cfg = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(versions)
        .map_err(|e| format!("failed to configure TLS protocol versions: {e}"))?
        .with_root_certificates(root_store)
        .with_no_client_auth();

    // Disable session resumption so every call runs a full ephemeral key
    // exchange and exposes the actual negotiated group cleanly.
    cfg.resumption = Resumption::disabled();
    Ok(Arc::new(cfg))
}

/// Builds a `ureq::Agent` with `max_redirects(0)` and an observable `rustls`
/// connector that records the actual negotiated TLS version and key-exchange
/// group into `record_slot` and enforces `StrictHybrid` fail-closed checks
/// before sending any HTTP bytes.
///
/// # Errors
///
/// Returns an error if the TLS configuration cannot be qualified.
pub fn build_observing_agent(
    policy: TlsKeyExchangePolicy,
    backend: TlsCryptoBackend,
    custom_roots: Option<&[CertificateDer<'static>]>,
    timeout: Duration,
    record_slot: Arc<Mutex<Option<TlsNegotiationRecord>>>,
) -> Result<ureq::Agent, String> {
    let client_config = build_client_config(policy, backend, custom_roots)?;
    let connector =
        ().chain(ConnectProxyConnector::default())
            .chain(TcpConnector::default())
            .chain(ObservingRustlsConnector {
                client_config,
                policy,
                backend,
                record_slot,
            });

    let ureq_cfg = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .http_status_as_error(false)
        .build();

    Ok(ureq::Agent::with_parts(
        ureq_cfg,
        connector,
        DefaultResolver::default(),
    ))
}

fn format_protocol_version(version: ProtocolVersion) -> String {
    match version {
        ProtocolVersion::TLSv1_3 => "TLSv1.3".into(),
        ProtocolVersion::TLSv1_2 => "TLSv1.2".into(),
        other => format!("{other:?}"),
    }
}

fn format_named_group(group: NamedGroup) -> String {
    match group {
        NamedGroup::X25519MLKEM768 => "X25519MLKEM768".into(),
        NamedGroup::secp256r1MLKEM768 => "secp256r1MLKEM768".into(),
        NamedGroup::secp384r1MLKEM1024 => "secp384r1MLKEM1024".into(),
        NamedGroup::X25519 => "X25519".into(),
        NamedGroup::secp256r1 => "secp256r1".into(),
        NamedGroup::secp384r1 => "secp384r1".into(),
        other => format!("{other:?}"),
    }
}

fn extract_bare_host(uri: &ureq::http::Uri) -> Option<String> {
    let raw = uri.host()?;
    let stripped = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

struct ObservingRustlsConnector {
    client_config: Arc<ClientConfig>,
    policy: TlsKeyExchangePolicy,
    backend: TlsCryptoBackend,
    record_slot: Arc<Mutex<Option<TlsNegotiationRecord>>>,
}

impl fmt::Debug for ObservingRustlsConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObservingRustlsConnector")
            .field("policy", &self.policy)
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

impl<In: Transport> Connector<In> for ObservingRustlsConnector {
    type Out = Either<In, ObservingRustlsTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Err(ureq::Error::Tls(
                "TLS connector requires an underlying TCP transport",
            ));
        };

        if !details.needs_tls() || transport.is_tls() {
            if self.policy == TlsKeyExchangePolicy::StrictHybrid && !transport.is_tls() {
                return Err(ureq::Error::Tls(
                    "strict hybrid TLS 1.3 refused plaintext connection",
                ));
            }
            return Ok(Some(Either::A(transport)));
        }

        let host = extract_bare_host(details.uri)
            .ok_or(ureq::Error::Tls("missing host for TLS server name"))?;
        let server_name = ServerName::try_from(host.as_str())
            .map_err(|_| ureq::Error::Tls("invalid TLS server name"))?
            .to_owned();

        let mut conn = ClientConnection::new(Arc::clone(&self.client_config), server_name)
            .map_err(ureq::Error::from)?;
        let mut sock = TransportAdapter::new(transport.boxed(), Arc::clone(&details.current_time));
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock).map_err(ureq::Error::Io)?;

        let proto = conn.protocol_version();
        let kx_group = conn
            .negotiated_key_exchange_group()
            .map(rustls::crypto::SupportedKxGroup::name);
        let cipher_suite = conn
            .negotiated_cipher_suite()
            .map(|cs| format!("{:?}", cs.suite()));

        let confidentiality = match (proto, kx_group) {
            (Some(ProtocolVersion::TLSv1_3), Some(NamedGroup::X25519MLKEM768)) => {
                ConfidentialityPosture::HybridPostQuantum
            }
            (_, Some(_)) => ConfidentialityPosture::ClassicalOnly,
            _ => ConfidentialityPosture::Unknown,
        };

        let record = TlsNegotiationRecord {
            endpoint_host: host,
            policy: self.policy,
            backend: self.backend,
            protocol_version: proto.map(format_protocol_version),
            negotiated_group: kx_group.map(format_named_group),
            negotiated_group_codepoint: kx_group.map(u16::from),
            cipher_suite,
            confidentiality,
            authentication: AuthenticationPosture::ClassicalWebPki,
            pq_identity_claimed: false,
            nist_fips_validated: false,
        };

        if let Ok(mut guard) = self.record_slot.lock() {
            *guard = Some(record.clone());
        }

        if self.policy == TlsKeyExchangePolicy::StrictHybrid
            && !record.negotiated_hybrid_x25519mlkem768()
        {
            return Err(ureq::Error::Tls(
                "strict hybrid TLS 1.3 requirement not satisfied: peer did not negotiate X25519MLKEM768",
            ));
        }

        let buffers = LazyBuffers::new(
            details.config.input_buffer_size(),
            details.config.output_buffer_size(),
        );
        let stream = StreamOwned { conn, sock };
        Ok(Some(Either::B(ObservingRustlsTransport {
            buffers,
            stream,
        })))
    }
}

struct ObservingRustlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for ObservingRustlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObservingRustlsTransport")
            .field("chained", &self.stream.sock.inner())
            .finish_non_exhaustive()
    }
}

impl Transport for ObservingRustlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_inventory_reports_honest_posture_and_no_fips_or_pq_identity_claims() {
        let inv = tls_capability_inventory();
        assert!(!inv.pq_certificate_identity_supported);
        assert!(!inv.nist_fips_validated);
        assert!(inv.core_http_loopback_only);
        assert_eq!(inv.rfc10024_codepoint, 0x11EC);
        assert_eq!(
            inv.rfc10024_x25519mlkem768_supported,
            cfg!(feature = "hybrid-pq")
        );
        let json = inv.to_json().to_pretty_string();
        assert!(json.contains("\"pq_certificate_identity_supported\": false"));
        assert!(json.contains("\"nist_fips_validated\": false"));
        assert!(json.contains("aws-lc-rs"));
    }

    #[test]
    fn strict_hybrid_refuses_classical_only_backend_without_fallback() {
        let err = build_client_config(
            TlsKeyExchangePolicy::StrictHybrid,
            TlsCryptoBackend::RingClassicalOnly,
            None,
        )
        .expect_err("strict hybrid must refuse classical-only backend");
        assert!(err.contains("strict hybrid TLS 1.3 refused"));
        assert!(err.contains("X25519MLKEM768"));
    }

    #[cfg(feature = "hybrid-pq")]
    #[test]
    fn rfc10024_x25519mlkem768_group_wire_layout_roundtrip_and_malformed_share_rejection() {
        let group = hybrid_kx::X25519MLKEM768;
        assert_eq!(group.name(), NamedGroup::X25519MLKEM768);
        assert_eq!(u16::from(group.name()), RFC10024_X25519MLKEM768_CODEPOINT);
        assert!(group.usable_for_version(ProtocolVersion::TLSv1_3));
        assert!(!group.usable_for_version(ProtocolVersion::TLSv1_2));
        assert!(!group.fips());
        assert!(group.ffdhe_group().is_none());

        let client = group.start().expect("client start");
        assert_eq!(client.pub_key().len(), hybrid_kx::CLIENT_SHARE_LEN);
        let (comp_group, comp_share) = client
            .hybrid_component()
            .expect("classical hybrid component");
        assert_eq!(comp_group, NamedGroup::X25519);
        assert_eq!(comp_share.len(), hybrid_kx::X25519_SHARE_LEN);

        let server = group
            .start_and_complete(client.pub_key())
            .expect("server start_and_complete");
        assert_eq!(server.group, NamedGroup::X25519MLKEM768);
        assert_eq!(server.pub_key.len(), hybrid_kx::SERVER_SHARE_LEN);
        assert_eq!(server.secret.secret_bytes().len(), 64);

        let client_secret = client
            .complete(&server.pub_key)
            .expect("client complete hybrid");
        assert_eq!(client_secret.secret_bytes(), server.secret.secret_bytes());

        // Short/truncated shares are rejected cleanly.
        assert!(group.start_and_complete(&[0u8; 32]).is_err());
        let client2 = group.start().expect("client2");
        assert!(client2.complete(&[0u8; 32]).is_err());

        // Malformed ML-KEM public key with out-of-range 12-bit coefficients (>= q = 3329)
        // must fail FIPS 203 public key validation.
        let mut bad_client_share = vec![0xFFu8; hybrid_kx::CLIENT_SHARE_LEN];
        bad_client_share[hybrid_kx::MLKEM768_ENCAP_KEY_LEN..].copy_from_slice(&[7u8; 32]);
        assert!(group.start_and_complete(&bad_client_share).is_err());
    }
}
