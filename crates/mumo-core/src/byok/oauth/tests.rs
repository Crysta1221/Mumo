use super::*;
use serde_json::json;

#[test]
fn pkce_challenge_matches_rfc7636_vector() {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(
        pkce_challenge(verifier),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn authorize_url_uses_dynamic_client_on_first_registration() {
    let url = build_authorize_url(
        None,
        "urn:uuid:11111111-1111-1111-1111-111111111111",
        "http://127.0.0.1:1455/auth/callback",
        "state-1",
        "nonce-1",
        "challenge-1",
        false,
    );
    assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?"));
    assert!(url.contains("client_id=dynamic_agent_client"));
    assert!(url.contains("agent_name_hint=Mumo"));
    assert!(url.contains("chatgpt.tokens.use.direct"));
    assert!(!url.contains("prompt=consent"));
}

#[test]
fn authorize_url_reuses_issued_client_and_omits_agent_name_hint() {
    let existing = OAuthCredentialRecord {
        issuer: ISSUER.into(),
        subject: "sub-123".into(),
        email: Some("user@example.com".into()),
        client_id: "oaiapp_saved".into(),
        ext_agent_host_id: "urn:uuid:22222222-2222-2222-2222-222222222222".into(),
        id_token: Some("id-tok-hint".into()),
        access_token: None,
        refresh_token: None,
        expires_at_epoch_secs: 0,
        scopes: vec!["openid".into()],
    };
    let url = build_authorize_url(
        Some(&existing),
        &existing.ext_agent_host_id,
        "http://127.0.0.1:54321/auth/callback",
        "state-2",
        "nonce-2",
        "challenge-2",
        true,
    );
    assert!(url.contains("client_id=oaiapp_saved"));
    assert!(!url.contains("agent_name_hint="));
    assert!(url.contains("id_token_hint=id-tok-hint"));
    assert!(url.contains("login_hint=user%40example.com"));
    assert!(url.contains("prompt=consent"));
}

#[test]
fn query_parser_decodes_callback_params() {
    let map = parse_query_map(
        "code=abc123&scope=openid+profile+chatgpt.tokens.use.direct&state=s1&client_id=oaiapp_1",
    );
    assert_eq!(map.get("code").map(String::as_str), Some("abc123"));
    assert_eq!(map.get("client_id").map(String::as_str), Some("oaiapp_1"));
    assert_eq!(
        map.get("scope").map(String::as_str),
        Some("openid profile chatgpt.tokens.use.direct")
    );
}

#[test]
fn debug_impl_redacts_tokens() {
    let record = OAuthCredentialRecord {
        issuer: ISSUER.into(),
        subject: "sub-1".into(),
        email: Some("user@example.com".into()),
        client_id: "oaiapp_1".into(),
        ext_agent_host_id: "urn:uuid:11111111-1111-1111-1111-111111111111".into(),
        id_token: Some("secret-id-token-value".into()),
        access_token: Some("secret-access-token-value".into()),
        refresh_token: Some("secret-refresh-token-value".into()),
        expires_at_epoch_secs: 1_900_000_000,
        scopes: vec![REQUIRED_USAGE_SCOPE.into()],
    };
    let formatted = format!("{record:?}");
    assert!(!formatted.contains("secret-id-token-value"));
    assert!(!formatted.contains("secret-access-token-value"));
    assert!(!formatted.contains("secret-refresh-token-value"));
    assert!(formatted.contains("has_access_token: true"));
}

#[test]
fn scope_validation_requires_chatgpt_usage_scope_from_token_response() {
    let ok = json!({
        "scope": "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
    });
    assert!(parse_and_validate_usage_scopes(&ok).is_ok());

    let missing = json!({
        "scope": "openid profile email"
    });
    assert!(parse_and_validate_usage_scopes(&missing).is_err());

    let absent = json!({});
    assert!(parse_and_validate_usage_scopes(&absent).is_err());
}

#[test]
fn status_reports_connected_reauth_and_plan_usage_disabled() {
    let mut rec = OAuthCredentialRecord {
        issuer: ISSUER.into(),
        subject: "sub-1".into(),
        email: Some("a@example.com".into()),
        client_id: "oaiapp_1".into(),
        ext_agent_host_id: "urn:uuid:11111111-1111-1111-1111-111111111111".into(),
        id_token: Some("id".into()),
        access_token: Some("access".into()),
        refresh_token: Some("refresh".into()),
        expires_at_epoch_secs: 9999999999,
        scopes: vec!["openid".into(), REQUIRED_USAGE_SCOPE.into()],
    };
    assert_eq!(rec.to_status().state(), OAuthConnectionState::Connected);
    assert!(!rec.to_status().needs_reauth);

    // Missing usage scope -> never treated as connected.
    rec.scopes = vec!["openid".into()];
    assert!(!rec.to_status().connected);
    assert_eq!(
        rec.to_status().state(),
        OAuthConnectionState::PlanUsageDisabled
    );

    // Revoked / signed-out tokens with retained client_id -> NeedsReauth.
    rec.scopes = vec![REQUIRED_USAGE_SCOPE.into()];
    rec.access_token = None;
    rec.refresh_token = None;
    assert!(!rec.to_status().connected);
    assert!(rec.to_status().needs_reauth);
    assert_eq!(rec.to_status().state(), OAuthConnectionState::NeedsReauth);

    // Expired access token with no refresh token -> NeedsReauth (not connected).
    rec.access_token = Some("expired-access".into());
    rec.refresh_token = None;
    rec.expires_at_epoch_secs = 1_000;
    let expired_status = rec.to_status_at(2_000);
    assert!(!expired_status.connected);
    assert!(expired_status.needs_reauth);
    assert_eq!(expired_status.state(), OAuthConnectionState::NeedsReauth);

    // Expired access token WITH refresh token -> still connected (auto-refreshable).
    rec.refresh_token = Some("valid-refresh".into());
    let refreshable_status = rec.to_status_at(2_000);
    assert!(refreshable_status.connected);
    assert!(!refreshable_status.needs_reauth);
    assert_eq!(refreshable_status.state(), OAuthConnectionState::Connected);
}

#[cfg(windows)]
mod win_crypto_tests {
    use super::*;
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_RSAKEY_BLOB,
        BCRYPT_RSAPUBLIC_BLOB, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider,
        BCryptDestroyKey, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair,
        BCryptOpenAlgorithmProvider, BCryptSignHash,
    };

    struct TestRsaKeypair {
        alg: BCRYPT_ALG_HANDLE,
        key: BCRYPT_KEY_HANDLE,
        jwk: JwkKey,
    }

    impl TestRsaKeypair {
        fn generate(kid: &str) -> Self {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            let st = unsafe {
                BCryptOpenAlgorithmProvider(
                    &mut alg,
                    BCRYPT_RSA_ALGORITHM,
                    None,
                    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
                )
            };
            assert!(st.is_ok());

            let mut key = BCRYPT_KEY_HANDLE::default();
            assert!(unsafe { BCryptGenerateKeyPair(alg, &mut key, 2048, 0) }.is_ok());
            assert!(unsafe { BCryptFinalizeKeyPair(key, 0) }.is_ok());

            let mut blob_len = 0u32;
            assert!(
                unsafe {
                    BCryptExportKey(key, None, BCRYPT_RSAPUBLIC_BLOB, None, &mut blob_len, 0)
                }
                .is_ok()
            );
            let mut blob = vec![0u8; blob_len as usize];
            assert!(
                unsafe {
                    BCryptExportKey(
                        key,
                        None,
                        BCRYPT_RSAPUBLIC_BLOB,
                        Some(&mut blob),
                        &mut blob_len,
                        0,
                    )
                }
                .is_ok()
            );
            let header = unsafe { *(blob.as_ptr().cast::<BCRYPT_RSAKEY_BLOB>()) };
            let header_size = std::mem::size_of::<BCRYPT_RSAKEY_BLOB>();
            let e_end = header_size + header.cbPublicExp as usize;
            let n_end = e_end + header.cbModulus as usize;
            let e_bytes = &blob[header_size..e_end];
            let n_bytes = &blob[e_end..n_end];

            Self {
                alg,
                key,
                jwk: JwkKey {
                    kty: "RSA".into(),
                    kid: Some(kid.into()),
                    key_use: Some("sig".into()),
                    alg: Some("RS256".into()),
                    n: Some(URL_SAFE_NO_PAD.encode(n_bytes)),
                    e: Some(URL_SAFE_NO_PAD.encode(e_bytes)),
                },
            }
        }

        fn sign_jwt(&self, header: &Value, payload: &Value) -> String {
            let h = URL_SAFE_NO_PAD.encode(serde_json::to_vec(header).unwrap());
            let p = URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload).unwrap());
            let signing_input = format!("{h}.{p}");
            let digest = Sha256::digest(signing_input.as_bytes());
            let padding = BCRYPT_PKCS1_PADDING_INFO {
                pszAlgId: BCRYPT_SHA256_ALGORITHM,
            };
            let mut sig_len = 0u32;
            assert!(
                unsafe {
                    BCryptSignHash(
                        self.key,
                        Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
                        &digest,
                        None,
                        &mut sig_len,
                        BCRYPT_PAD_PKCS1,
                    )
                }
                .is_ok()
            );
            let mut sig = vec![0u8; sig_len as usize];
            assert!(
                unsafe {
                    BCryptSignHash(
                        self.key,
                        Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
                        &digest,
                        Some(&mut sig),
                        &mut sig_len,
                        BCRYPT_PAD_PKCS1,
                    )
                }
                .is_ok()
            );
            let s = URL_SAFE_NO_PAD.encode(&sig);
            format!("{signing_input}.{s}")
        }
    }

    impl Drop for TestRsaKeypair {
        fn drop(&mut self) {
            unsafe {
                let _ = BCryptDestroyKey(self.key);
                let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
            }
        }
    }

    #[test]
    fn id_token_verification_accepts_valid_and_rejects_invalid_signature_and_claims() {
        let kp = TestRsaKeypair::generate("kid-1");
        let other_kp = TestRsaKeypair::generate("kid-1");
        let now = 1_800_000_000u64;
        let header = json!({ "alg": "RS256", "kid": "kid-1", "typ": "JWT" });
        let valid_payload = json!({
            "iss": ISSUER,
            "aud": "oaiapp_client1",
            "nonce": "nonce-xyz",
            "exp": now + 3600,
            "sub": "user-sub-1",
            "email": "user@example.com"
        });
        let valid_jwt = kp.sign_jwt(&header, &valid_payload);
        let keys = vec![kp.jwk.clone()];

        // 1. Valid signature + valid claims succeed.
        let (sub, email) =
            verify_id_token_with_keys(&valid_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                .unwrap();
        assert_eq!(sub, "user-sub-1");
        assert_eq!(email.as_deref(), Some("user@example.com"));

        // 2. Tampered signature rejected.
        let tampered = format!("{valid_jwt}A");
        assert!(
            verify_id_token_with_keys(&tampered, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );

        // 3. Signed by different key rejected.
        let wrong_key_jwt = other_kp.sign_jwt(&header, &valid_payload);
        assert!(
            verify_id_token_with_keys(&wrong_key_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );

        // 4. alg=none rejected.
        let alg_none = kp.sign_jwt(&json!({ "alg": "none", "kid": "kid-1" }), &valid_payload);
        assert!(
            verify_id_token_with_keys(&alg_none, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );

        // 5. Wrong issuer rejected.
        let mut bad_iss = valid_payload.clone();
        bad_iss["iss"] = json!("https://evil.example.com");
        let bad_iss_jwt = kp.sign_jwt(&header, &bad_iss);
        assert!(
            verify_id_token_with_keys(&bad_iss_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );

        // 6. Wrong audience rejected.
        assert!(
            verify_id_token_with_keys(&valid_jwt, "oaiapp_other", "nonce-xyz", &keys, now).is_err()
        );

        // 7. Wrong nonce rejected.
        assert!(
            verify_id_token_with_keys(&valid_jwt, "oaiapp_client1", "wrong-nonce", &keys, now)
                .is_err()
        );

        // 8. Expired beyond clock skew rejected (missing exp also rejected).
        let mut expired = valid_payload.clone();
        expired["exp"] = json!(now - CLOCK_SKEW_SECS - 10);
        let expired_jwt = kp.sign_jwt(&header, &expired);
        assert!(
            verify_id_token_with_keys(&expired_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );
        let mut missing_exp = valid_payload.clone();
        missing_exp.as_object_mut().unwrap().remove("exp");
        let missing_exp_jwt = kp.sign_jwt(&header, &missing_exp);
        assert!(
            verify_id_token_with_keys(&missing_exp_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                .is_err()
        );
    }

    #[test]
    fn dpapi_handles_oversized_credentials_reload_refresh_signout_and_safe_migration() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("oauth");

        // Build an OAuth record well over Windows Credential Manager's 2,560-byte limit (>6 KB).
        let oversized = OAuthCredentialRecord {
            issuer: ISSUER.into(),
            subject: "sub-oversized-user".into(),
            email: Some("user@example.com".into()),
            client_id: "oaiapp_oversized".into(),
            ext_agent_host_id: "urn:uuid:33333333-3333-3333-3333-333333333333".into(),
            id_token: Some("I".repeat(2200)),
            access_token: Some("A".repeat(2400)),
            refresh_token: Some("R".repeat(1800)),
            expires_at_epoch_secs: 1_900_000_000,
            scopes: vec![
                "openid".into(),
                "profile".into(),
                "email".into(),
                "offline_access".into(),
                "resource.invoke".into(),
                REQUIRED_USAGE_SCOPE.into(),
            ],
        };
        let serialized_len = serde_json::to_string(&oversized).unwrap().len();
        assert!(
            serialized_len > 6000,
            "test record must exceed 2,560-byte CREDENTIALW limit (was {serialized_len})"
        );

        // 1. Save & reload round-trip.
        store_dpapi_record_in_dir(&dir, "chatgpt-main", &oversized).unwrap();
        let reloaded = read_dpapi_record_from_dir(&dir, "chatgpt-main")
            .unwrap()
            .unwrap();
        assert_eq!(reloaded.client_id, oversized.client_id);
        assert_eq!(reloaded.ext_agent_host_id, oversized.ext_agent_host_id);
        assert_eq!(reloaded.access_token, oversized.access_token);
        assert_eq!(reloaded.refresh_token, oversized.refresh_token);
        assert_eq!(reloaded.id_token, oversized.id_token);

        // Raw file on disk must be encrypted (never contain plaintext tokens).
        let on_disk = std::fs::read(dpapi_record_path(&dir, "chatgpt-main").unwrap()).unwrap();
        assert!(!on_disk.windows(16).any(|w| w == b"AAAAAAAAAAAAAAAA"));

        // 2. Refresh updates tokens atomically while preserving host_id & client_id.
        let mut refreshed = reloaded.clone();
        refreshed.access_token = Some("B".repeat(2600));
        refreshed.refresh_token = Some("S".repeat(1900));
        refreshed.expires_at_epoch_secs = 1_900_003_600;
        store_dpapi_record_in_dir(&dir, "chatgpt-main", &refreshed).unwrap();
        let after_refresh = read_dpapi_record_from_dir(&dir, "chatgpt-main")
            .unwrap()
            .unwrap();
        assert_eq!(after_refresh.access_token, refreshed.access_token);
        assert_eq!(after_refresh.refresh_token, refreshed.refresh_token);
        assert_eq!(after_refresh.client_id, "oaiapp_oversized");
        assert_eq!(
            after_refresh.ext_agent_host_id,
            "urn:uuid:33333333-3333-3333-3333-333333333333"
        );

        // 3. Sign-out clears tokens while keeping client_id & host_id; delete removes file.
        let mut signed_out = after_refresh.clone();
        signed_out.access_token = None;
        signed_out.refresh_token = None;
        signed_out.id_token = None;
        signed_out.expires_at_epoch_secs = 0;
        store_dpapi_record_in_dir(&dir, "chatgpt-main", &signed_out).unwrap();
        let after_signout = read_dpapi_record_from_dir(&dir, "chatgpt-main")
            .unwrap()
            .unwrap();
        assert!(after_signout.needs_reauth());
        assert_eq!(after_signout.client_id, "oaiapp_oversized");

        delete_dpapi_record_in_dir(&dir, "chatgpt-main").unwrap();
        assert!(
            read_dpapi_record_from_dir(&dir, "chatgpt-main")
                .unwrap()
                .is_none()
        );

        // 4. Migration safety: if saving to DPAPI fails, legacy data MUST NOT be cleared.
        let blocker_file = temp.path().join("blocked-dir");
        std::fs::write(&blocker_file, b"not a directory").unwrap();
        let mut legacy_cleared = false;
        let failed =
            migrate_legacy_record_in_dir(&blocker_file, "chatgpt-legacy", &oversized, || {
                legacy_cleared = true;
                Ok(())
            });
        assert!(failed.is_err());
        assert!(
            !legacy_cleared,
            "legacy keyring data must never be cleared when DPAPI save fails"
        );

        // Retry after failure into a valid directory succeeds and clears legacy only after
        // read-back verification.
        let mut legacy_cleared_retry = false;
        migrate_legacy_record_in_dir(&dir, "chatgpt-legacy", &oversized, || {
            legacy_cleared_retry = true;
            Ok(())
        })
        .unwrap();
        assert!(legacy_cleared_retry);
        let migrated = read_dpapi_record_from_dir(&dir, "chatgpt-legacy")
            .unwrap()
            .unwrap();
        assert_eq!(migrated.access_token, oversized.access_token);
    }
}
