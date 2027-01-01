# Hybrid Post-Quantum TLS Qualification (`homeworky-routes`)

This document records the dependency inventory, provider evaluation, RFC 10024 hybrid TLS 1.3 key-exchange controls, and disposable loopback qualification results for optional metered HTTPS routes in `crates/homeworky-routes` (Issue `#50`).

Core `homeworky` HTTP (`src/http.rs`) remains strictly loopback-only (`127.0.0.1`, `localhost`, `[::1]`) with zero external dependencies, and local routes remain the default. Nothing here enables hosted routes, relaxes spend caps, or performs live network probes.

## 1. Resolved TLS Inventory

Resolved lockfile versions in `crates/homeworky-routes`:

| Component | Resolved Version | Features / Role |
| --- | --- | --- |
| `rustls` | `0.23.49` | `default-features = false`, `features = ["ring", "std", "tls12"]` |
| `ring` | `0.17.14` | Classical symmetric ciphers, `SystemRandom`, classical `X25519`/`secp256r1`/`secp384r1`, and `rustls-webpki` signature verification |
| `libcrux-ml-kem` | `0.0.13` | `default-features = false`, `features = ["mlkem768"]` (behind default Cargo feature `hybrid-pq`); pure-Rust FIPS 203 ML-KEM-768 with runtime AVX2/NEON/portable dispatch |
| `rustls-webpki` | `0.103.17` | Classical X.509 certificate chain and hostname verification (RSA, ECDSA P-256/P-384, Ed25519) |
| `webpki-roots` | `1.0.12` | Default WebPKI trust anchors |
| `rustls-pki-types` | `1.16.0` | Certificate and server-name types |
| `ureq` | `3.6.0` | `default-features = false`, `features = ["rustls-no-provider", "rustls-webpki-roots", "gzip"]` with `max_redirects(0)` and custom observable `rustls` connector |
| `rcgen` (dev only) | `0.14.12` | `default-features = false`, `features = ["crypto", "ring"]`; disposable ephemeral CA and server certificates in offline loopback tests only |

Runtime capability inventory is also exposed programmatically via `homeworky_routes::tls_capability_inventory()` (`TlsCapabilityInventory::to_json()`), without making any network call.

## 2. Cryptographic Provider Evaluation

Candidate `rustls` cryptographic providers evaluated separately from standard certificate validation:

1. **`ring` alone (`rustls 0.23.49` + `ring 0.17.14`)**:
   - Deprecated upstream in `rustls 0.23.48+` with note `"no support for post-quantum algorithms"`.
   - Provides classical key exchange only (`X25519`, `secp256r1`, `secp384r1`) alongside full classical `rustls-webpki` certificate validation (RSA, ECDSA, Ed25519) and requires no CMake or NASM.
   - Explicit `ring` selection is not evidence of ML-KEM support.
2. **`aws-lc-rs` (`rustls` optional `aws_lc_rs` feature)**:
   - Maintained upstream `rustls` default PQ provider with built-in RFC 10024 `X25519MLKEM768`.
   - Excluded from the default `homeworky-routes` build because `aws-lc-sys` carries a `cmake` build dependency and compiles the C/assembly AWS-LC library (relying on `prebuilt-nasm` on Windows x86/x86_64 and falling back to CMake/bindgen on non-covered toolchains or FIPS builds), which conflicts with the cross-platform no-surprise-native-toolchain constraint.
3. **`ring` + `libcrux-ml-kem` (`default = ["hybrid-pq"]` in `homeworky-routes`)**:
   - Composes a `rustls::crypto::CryptoProvider` using `ring` for symmetric record protection, `SystemRandom`, `X25519`, and classical `rustls-webpki` certificate validation, plus a custom `SupportedKxGroup` implementing RFC 10024 `X25519MLKEM768` (`NamedGroup::X25519MLKEM768`, IANA `0x11EC`, TLS 1.3 only) over `libcrux-ml-kem` (`#![deny(unsafe_code)]`, Apache-2.0, pure Rust, zero CMake/NASM/Perl/C++).
   - Wire format follows RFC 10024 exactly: client `KeyShareEntry` is `mlkem768_ek (1184 bytes) || x25519_pk (32 bytes)` (1216 bytes); server `KeyShareEntry` is `mlkem768_ct (1088 bytes) || x25519_pk (32 bytes)` (1120 bytes); shared secret is `mlkem768_ss (32 bytes) || x25519_ss (32 bytes)` (64 bytes). Ephemeral seeds and combined secrets are zeroized.

## 3. Route Policies and Fail-Closed Boundaries

`MeteredRouteAdapter` supports three explicit key-exchange policies (`TlsKeyExchangePolicy`), kept strictly separate from external/metered route opt-in (`config.enabled_routes`), spend caps (`paid_cap_per_run_cents`, `paid_cap_per_week_cents`), and pricing gates:

- **`PreferredHybrid`** (default for opted-in metered routes): offers RFC 10024 `X25519MLKEM768` first in TLS 1.3 alongside classical groups (`X25519`, `secp256r1`, `secp384r1`) with the `hybrid_component()` optimization for classical-only TLS 1.3 peers. Records the exact negotiated protocol version and key-exchange group in `TlsNegotiationRecord` (`ConfidentialityPosture::HybridPostQuantum` only when `TLSv1.3` + `0x11EC` actually negotiated; `ConfidentialityPosture::ClassicalOnly` when classical negotiated).
- **`StrictHybrid`** (selected per route via `Config.strict_hybrid_tls_routes` or `MeteredRouteAdapter::with_tls_policy(TlsKeyExchangePolicy::StrictHybrid)`):
  - Refuses plaintext `http://` (even on loopback) before opening a socket.
  - Refuses unqualified backends (such as `TlsCryptoBackend::RingClassicalOnly` or builds compiled with `--no-default-features`) before opening a socket, with zero silent classical fallback.
  - Configures `rustls` for TLS 1.3 only and `X25519MLKEM768` only, disables session resumption, and re-verifies the negotiated protocol version (`TLSv1.3`) and group (`0x11EC`) after handshake completion before transmitting any HTTP headers, API key, or assignment text.
- **`ClassicalOnly`**: explicit classical-only comparison profile; never claims hybrid confidentiality.

Listing a route in `Config.strict_hybrid_tls_routes` never enables a disabled route, never bypasses spend caps or known-pricing checks, and never runs a network probe.

## 4. Confidentiality vs. Authentication and Explicit Non-Claims

Every `TlsNegotiationRecord` and `TlsCapabilityInventory` separates transport confidentiality from peer authentication:

- **Hybrid confidentiality**: applies only to TLS 1.3 key agreement when `X25519MLKEM768` (`0x11EC`) is actually negotiated on that connection.
- **Classical certificate authentication**: server identity relies strictly on classical X.509 `WebPKI` verification (`rustls-webpki` + `ring`: RSA, ECDSA P-256/P-384, Ed25519). `pq_identity_claimed` is always `false`.
- **No NIST FIPS 140-3 claim**: neither `ring` nor `libcrux-ml-kem` is a NIST FIPS 140-3 validated module. `nist_fips_validated` is always `false` and `X25519MLKEM768.fips()` returns `false`.
- **No remote provider claim**: no live call to OpenRouter, OpenAI, Anthropic, Gemini, or xAI is run during qualification. Whether a given external provider endpoint negotiates `X25519MLKEM768` stays unknown until an explicit user-authorized call completes, and unsupported endpoints are refused under `StrictHybrid`.

## 5. Disposable Loopback Qualification

`crates/homeworky-routes/tests/hybrid_pq_tls_qualification.rs` and `crates/homeworky-routes/src/tls.rs` qualify the stack offline against ephemeral loopback (`127.0.0.1:0`) `rustls` servers with ephemeral `rcgen` certificates:

| Scenario | Policy | Verified Outcome |
| --- | --- | --- |
| Hybrid TLS 1.3 loopback server (`X25519MLKEM768`) | `PreferredHybrid`, `StrictHybrid` | Both client and server negotiate `TLSv1.3` + `X25519MLKEM768` (`0x11EC`); `confidentiality = hybrid_post_quantum_x25519mlkem768`, `authentication = classical_webpki_x509`, `pq_identity_claimed = false`, `nist_fips_validated = false` |
| Classical-only TLS 1.3 loopback server (`secp384r1` / `X25519`) | `PreferredHybrid` | Succeeds via classical group; records actual negotiated group (`0x0018` / `0x001D`) and `confidentiality = classical_only` |
| Classical-only TLS 1.3 loopback server | `StrictHybrid` | Refused during TLS handshake; server receives 0 HTTP bytes, 0 credentials, 0 assignment text |
| TLS 1.2-only loopback server | `StrictHybrid` / `PreferredHybrid` | Refused under `StrictHybrid` (0 HTTP bytes); recorded as `TLSv1.2` + `classical_only` under `PreferredHybrid` |
| Unqualified backend (`RingClassicalOnly` or `--no-default-features`) or plaintext `http://` | `StrictHybrid` | Refused before opening any TCP socket (0 accepted connections) |
| Wrong-hostname cert (trusted CA, SAN `wrong.example.test`) | `PreferredHybrid`, `StrictHybrid` | Rejected during certificate validation; server receives 0 HTTP bytes |
| Untrusted CA cert (valid SAN `127.0.0.1`, unknown CA) | `PreferredHybrid`, `StrictHybrid` | Rejected during certificate validation; server receives 0 HTTP bytes |
| HTTPS `307` redirect from hybrid server to secondary target | `StrictHybrid` | Refused (`max_redirects(0)` + explicit `3xx` refusal); redirect target receives 0 connections |
| HTTP `500` echoing API key and assignment prompt canaries + JSON diagnostics | `StrictHybrid` | Zero credential or assignment canary bytes in `RouteError`, `TlsNegotiationRecord`, or `TlsCapabilityInventory` |
| `strict_hybrid_tls_routes` set without `enabled_routes` or spend caps | `StrictHybrid` | Refused as disabled or missing spend caps; `local-openai` remains default |

Reproduce locally:

```console
cargo test -p homeworky-routes --locked
cargo test -p homeworky-routes --no-default-features --locked
```

Platform verification note: local verification ran on Windows x86_64, and on an installed Arch-based Linux x86_64 laptop on January 1, 2027 (kernel 7.3.10, Rust 1.101.0), where both commands above passed: 22 tests with the hybrid group and 18 without it. macOS arm64, Linux x86_64, and Linux arm64 runs execute through `.github/workflows/ci.yml` on PR CI. An installed macOS host check remains tracked in Issue `#50`.
