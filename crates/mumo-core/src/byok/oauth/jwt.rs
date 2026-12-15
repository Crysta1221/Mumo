use std::sync::OnceLock;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::byok::http::build_client;

use super::{
    CLOCK_SKEW_SECS, HTTP_TIMEOUT, ISSUER, JWKS_CACHE_TTL_SECS, JWKS_URI, now_epoch_secs,
};

// ---------------------------------------------------------------------------
// JWKS & ID Token Cryptographic Verification (RS256)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct JwkSet {
    keys: Vec<JwkKey>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct JwkKey {
    pub(super) kty: String,
    #[serde(default)]
    pub(super) kid: Option<String>,
    #[serde(default, rename = "use")]
    pub(super) key_use: Option<String>,
    #[serde(default)]
    pub(super) alg: Option<String>,
    #[serde(default)]
    pub(super) n: Option<String>,
    #[serde(default)]
    pub(super) e: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedJwks {
    keys: Vec<JwkKey>,
    fetched_at_epoch_secs: u64,
}

static JWKS_CACHE: OnceLock<tokio::sync::Mutex<Option<CachedJwks>>> = OnceLock::new();

fn jwks_cache() -> &'static tokio::sync::Mutex<Option<CachedJwks>> {
    JWKS_CACHE.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn fetch_jwks_from(uri: &str) -> Result<Vec<JwkKey>, String> {
    let client = build_client(HTTP_TIMEOUT)?;
    let resp = client
        .get(uri)
        .send()
        .await
        .map_err(|_| "OpenAI の公開鍵（JWKS）の取得に失敗しました。".to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "OpenAI の公開鍵（JWKS）の取得に失敗しました (HTTP {})。",
            resp.status().as_u16()
        ));
    }
    let set: JwkSet = resp
        .json()
        .await
        .map_err(|_| "OpenAI の公開鍵（JWKS）の解析に失敗しました。".to_string())?;
    Ok(set.keys)
}

async fn get_jwks_keys(force_refresh: bool) -> Result<Vec<JwkKey>, String> {
    let now = now_epoch_secs();
    if !force_refresh {
        let guard = jwks_cache().lock().await;
        if let Some(cached) = guard.as_ref()
            && now.saturating_sub(cached.fetched_at_epoch_secs) < JWKS_CACHE_TTL_SECS
            && !cached.keys.is_empty()
        {
            return Ok(cached.keys.clone());
        }
    }
    let keys = fetch_jwks_from(JWKS_URI).await?;
    let mut guard = jwks_cache().lock().await;
    *guard = Some(CachedJwks {
        keys: keys.clone(),
        fetched_at_epoch_secs: now_epoch_secs(),
    });
    Ok(keys)
}

/// Verifies an RS256 (RSASSA-PKCS1-v1_5 with SHA-256) signature over `signing_input` using raw
/// big-endian RSA public modulus `n` and public exponent `e`.
#[cfg(windows)]
fn verify_rs256_signature(
    signing_input: &[u8],
    signature: &[u8],
    n_bytes: &[u8],
    e_bytes: &[u8],
) -> Result<(), String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_RSAPUBLIC_BLOB,
        BCRYPT_RSAPUBLIC_MAGIC, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider,
        BCryptDestroyKey, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptVerifySignature,
    };

    struct AlgHandleGuard(BCRYPT_ALG_HANDLE);
    impl Drop for AlgHandleGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` was opened by `BCryptOpenAlgorithmProvider` and is closed once on drop.
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }

    struct KeyHandleGuard(BCRYPT_KEY_HANDLE);
    impl Drop for KeyHandleGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` was imported by `BCryptImportKeyPair` and is destroyed once on drop.
            unsafe {
                let _ = BCryptDestroyKey(self.0);
            }
        }
    }

    if n_bytes.is_empty() || e_bytes.is_empty() || signature.is_empty() {
        return Err("ID トークンの署名または公開鍵が不正です。".to_string());
    }
    let n_trimmed = trim_leading_zeros(n_bytes);
    let e_trimmed = trim_leading_zeros(e_bytes);
    if n_trimmed.is_empty() || e_trimmed.is_empty() {
        return Err("ID トークンの公開鍵パラメーターが不正です。".to_string());
    }
    let bit_length = (n_trimmed.len() * 8)
        .saturating_sub(n_trimmed[0].leading_zeros() as usize) as u32;
    // BCRYPT_RSAKEY_BLOB layout: 6 native-endian u32 fields (Magic, BitLength, cbPublicExp,
    // cbModulus, cbPrime1, cbPrime2) followed by public exponent and modulus bytes.
    let header_fields: [u32; 6] = [
        BCRYPT_RSAPUBLIC_MAGIC.0,
        bit_length,
        e_trimmed.len() as u32,
        n_trimmed.len() as u32,
        0,
        0,
    ];
    let mut key_blob = Vec::with_capacity(
        header_fields.len() * std::mem::size_of::<u32>() + e_trimmed.len() + n_trimmed.len(),
    );
    for field in header_fields {
        key_blob.extend_from_slice(&field.to_ne_bytes());
    }
    key_blob.extend_from_slice(e_trimmed);
    key_blob.extend_from_slice(n_trimmed);

    let mut alg_handle = BCRYPT_ALG_HANDLE::default();
    // SAFETY: `alg_handle` is a valid out-pointer and `BCRYPT_RSA_ALGORITHM` is a static wide string.
    let status = unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg_handle,
            BCRYPT_RSA_ALGORITHM,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
    };
    if status.is_err() {
        return Err("RSA 署名検証の初期化に失敗しました。".to_string());
    }
    let alg_guard = AlgHandleGuard(alg_handle);

    let mut key_handle = BCRYPT_KEY_HANDLE::default();
    // SAFETY: `alg_guard.0` is an open RSA provider, `key_handle` is a valid out-pointer, and `key_blob` is a valid BCRYPT_RSAPUBLIC_BLOB.
    let import_status = unsafe {
        BCryptImportKeyPair(
            alg_guard.0,
            None,
            BCRYPT_RSAPUBLIC_BLOB,
            &mut key_handle,
            &key_blob,
            0,
        )
    };
    if import_status.is_err() {
        return Err("ID トークン検証用公開鍵のインポートに失敗しました。".to_string());
    }
    let key_guard = KeyHandleGuard(key_handle);

    let digest = Sha256::digest(signing_input);
    let padding = BCRYPT_PKCS1_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
    };
    // SAFETY: `key_guard.0` is a valid RSA key, `padding` remains alive for the call, and `digest`/`signature` are valid slices.
    let verify_status = unsafe {
        BCryptVerifySignature(
            key_guard.0,
            Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
            &digest,
            signature,
            BCRYPT_PAD_PKCS1,
        )
    };

    if verify_status.is_err() {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    Ok(())
}

/// Pure-Rust RSASSA-PKCS1-v1_5 (SHA-256) verification for non-Windows targets so the crate compiles
/// and verifies ID token signatures everywhere without requiring extra crates outside Cargo.lock.
#[cfg(not(windows))]
fn verify_rs256_signature(
    signing_input: &[u8],
    signature: &[u8],
    n_bytes: &[u8],
    e_bytes: &[u8],
) -> Result<(), String> {
    let n = trim_leading_zeros(n_bytes);
    let e = trim_leading_zeros(e_bytes);
    if n.is_empty() || e.is_empty() || signature.is_empty() || signature.len() != n.len() {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    let k = n.len();
    // DigestInfo prefix for SHA-256 per RFC 8017 Section 9.2
    const SHA256_DIGEST_INFO_PREFIX: &[u8] = &[
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
        0x05, 0x00, 0x04, 0x20,
    ];
    let digest = Sha256::digest(signing_input);
    let t_len = SHA256_DIGEST_INFO_PREFIX.len() + digest.len();
    if k < t_len + 11 {
        return Err("ID トークンの公開鍵サイズが不正です。".to_string());
    }
    let mut expected_em = Vec::with_capacity(k);
    expected_em.push(0x00);
    expected_em.push(0x01);
    expected_em.resize(k - t_len - 1, 0xff);
    expected_em.push(0x00);
    expected_em.extend_from_slice(SHA256_DIGEST_INFO_PREFIX);
    expected_em.extend_from_slice(&digest);

    let actual_em = rsa_modpow_be(signature, e, n)
        .ok_or_else(|| "ID トークンの署名検証に失敗しました。".to_string())?;
    let mut diff = 0u8;
    for (a, b) in actual_em.iter().zip(expected_em.iter()) {
        diff |= a ^ b;
    }
    if actual_em.len() != expected_em.len() || diff != 0 {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rsa_modpow_be(base: &[u8], exp: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    // Reject signature >= modulus per RFC 8017 RSAVP1.
    if cmp_be(base, modulus) != std::cmp::Ordering::Less {
        return None;
    }
    let mod_len = modulus.len();
    let mut result = vec![0u8; mod_len];
    result[mod_len - 1] = 1;
    let mut cur = base.to_vec();
    for &byte in exp.iter().rev() {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                result = mul_mod_be(&result, &cur, modulus);
            }
            cur = mul_mod_be(&cur, &cur, modulus);
        }
    }
    Some(result)
}

#[cfg(not(windows))]
fn cmp_be(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let a = trim_leading_zeros(a);
    let b = trim_leading_zeros(b);
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(not(windows))]
fn mul_mod_be(a: &[u8], b: &[u8], modulus: &[u8]) -> Vec<u8> {
    let mod_len = modulus.len();
    let mut prod = vec![0u8; a.len() + b.len()];
    for (i, &av) in a.iter().enumerate().rev() {
        let mut carry = 0u16;
        for (j, &bv) in b.iter().enumerate().rev() {
            let idx = i + j + 1;
            let sum = u16::from(prod[idx]) + u16::from(av) * u16::from(bv) + carry;
            prod[idx] = (sum & 0xff) as u8;
            carry = sum >> 8;
        }
        prod[i] = prod[i].wrapping_add(carry as u8);
    }
    // Bitwise long division remainder.
    let mut rem = vec![0u8; mod_len + 1];
    for &byte in &prod {
        for bit in (0..8).rev() {
            let mut carry = (byte >> bit) & 1;
            for r in rem.iter_mut().rev() {
                let next = (*r << 1) | carry;
                carry = *r >> 7;
                *r = next;
            }
            if cmp_be(&rem, modulus) != std::cmp::Ordering::Less {
                sub_in_place_be(&mut rem, modulus);
            }
        }
    }
    rem[rem.len() - mod_len..].to_vec()
}

#[cfg(not(windows))]
fn sub_in_place_be(a: &mut [u8], b: &[u8]) {
    let offset = a.len() - b.len();
    let mut borrow = 0i16;
    for i in (0..b.len()).rev() {
        let diff = i16::from(a[offset + i]) - i16::from(b[i]) - borrow;
        if diff < 0 {
            a[offset + i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            a[offset + i] = diff as u8;
            borrow = 0;
        }
    }
    for i in (0..offset).rev() {
        let diff = i16::from(a[i]) - borrow;
        if diff < 0 {
            a[i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            a[i] = diff as u8;
            borrow = 0;
        }
    }
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let first_non_zero = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[first_non_zero..]
}

struct DecodedJwt {
    header: Value,
    claims: Value,
    signing_input: String,
    signature: Vec<u8>,
}

fn decode_jwt_parts(jwt: &str) -> Result<DecodedJwt, String> {
    let mut parts = jwt.split('.');
    let header_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンの形式が不正です。".to_string())?;
    let payload_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンのペイロードがありません。".to_string())?;
    let sig_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンの署名が欠落しています。".to_string())?;
    if parts.next().is_some() {
        return Err("ID トークンの形式が不正です。".to_string());
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_b64)
        .map_err(|_| "ID トークンヘッダーのデコードに失敗しました。".to_string())?;
    let header: Value = serde_json::from_slice(&header_bytes)
        .map_err(|_| "ID トークンヘッダーの JSON 解析に失敗しました。".to_string())?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "ID トークンペイロードのデコードに失敗しました。".to_string())?;
    let claims: Value = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "ID トークンの JSON 解析に失敗しました。".to_string())?;

    let signature = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "ID トークン署名のデコードに失敗しました。".to_string())?;

    Ok(DecodedJwt {
        header,
        claims,
        signing_input: format!("{header_b64}.{payload_b64}"),
        signature,
    })
}

fn find_matching_jwk<'a>(keys: &'a [JwkKey], kid: Option<&str>) -> Option<&'a JwkKey> {
    let is_rs256_rsa = |k: &&JwkKey| {
        k.kty == "RSA"
            && k.key_use.as_deref().is_none_or(|u| u == "sig")
            && k.alg.as_deref().is_none_or(|a| a == "RS256")
            && k.n.is_some()
            && k.e.is_some()
    };
    if let Some(kid) = kid {
        keys.iter()
            .filter(is_rs256_rsa)
            .find(|k| k.kid.as_deref() == Some(kid))
    } else {
        let candidates: Vec<&JwkKey> = keys.iter().filter(is_rs256_rsa).collect();
        if candidates.len() == 1 {
            Some(candidates[0])
        } else {
            None
        }
    }
}

/// Verifies an ID token's cryptographic RS256 signature against `keys` AND validates all required
/// OIDC claims (`iss`, `aud`, `azp` if multi-aud, `exp`, `nbf`, `nonce`, `sub`).
pub(super) fn verify_id_token_with_keys(
    id_token: &str,
    expected_client_id: &str,
    expected_nonce: &str,
    keys: &[JwkKey],
    now: u64,
) -> Result<(String, Option<String>), String> {
    let DecodedJwt {
        header,
        claims,
        signing_input,
        signature,
    } = decode_jwt_parts(id_token)?;

    let alg = header
        .get("alg")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if alg != "RS256" {
        return Err("ID トークンの署名アルゴリズムがサポート対象外です。".to_string());
    }
    let kid = header.get("kid").and_then(Value::as_str);
    let key = find_matching_jwk(keys, kid)
        .ok_or_else(|| "ID トークンに対応する署名検証鍵が見つかりません。".to_string())?;
    let n_bytes = URL_SAFE_NO_PAD
        .decode(key.n.as_deref().unwrap_or_default())
        .map_err(|_| "公開鍵 (n) のデコードに失敗しました。".to_string())?;
    let e_bytes = URL_SAFE_NO_PAD
        .decode(key.e.as_deref().unwrap_or_default())
        .map_err(|_| "公開鍵 (e) のデコードに失敗しました。".to_string())?;

    verify_rs256_signature(signing_input.as_bytes(), &signature, &n_bytes, &e_bytes)?;

    let iss = claims
        .get("iss")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if iss != ISSUER {
        return Err("ID トークンの発行者が一致しません。".to_string());
    }
    let aud_ok = match claims.get("aud") {
        Some(Value::String(s)) => s == expected_client_id,
        Some(Value::Array(arr)) => {
            let contains = arr
                .iter()
                .any(|item| item.as_str() == Some(expected_client_id));
            let azp_ok = if arr.len() > 1 {
                claims.get("azp").and_then(Value::as_str) == Some(expected_client_id)
            } else {
                true
            };
            contains && azp_ok
        }
        _ => false,
    };
    if !aud_ok {
        return Err("ID トークンの audience がクライアントIDと一致しません。".to_string());
    }
    let nonce = claims
        .get("nonce")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if nonce != expected_nonce {
        return Err("ID トークンの nonce が一致しません。".to_string());
    }
    let exp = claims
        .get("exp")
        .and_then(Value::as_u64)
        .ok_or_else(|| "ID トークンに有効期限 (exp) が含まれていません。".to_string())?;
    if exp.saturating_add(CLOCK_SKEW_SECS) < now {
        return Err("ID トークンの有効期限が切れています。".to_string());
    }
    if let Some(nbf) = claims.get("nbf").and_then(Value::as_u64)
        && nbf > now.saturating_add(CLOCK_SKEW_SECS)
    {
        return Err("ID トークンの有効開始時刻 (nbf) が未来です。".to_string());
    }
    let sub = claims
        .get("sub")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンに subject が含まれていません。".to_string())?
        .to_owned();
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    Ok((sub, email))
}

pub(super) async fn verify_id_token_online(
    id_token: &str,
    expected_client_id: &str,
    expected_nonce: &str,
) -> Result<(String, Option<String>), String> {
    let decoded = decode_jwt_parts(id_token)?;
    let kid = decoded.header.get("kid").and_then(Value::as_str);

    let keys = get_jwks_keys(false).await?;
    let keys = if find_matching_jwk(&keys, kid).is_none() {
        // Key rotation fallback: refresh JWKS once if the kid is not in cache.
        get_jwks_keys(true).await?
    } else {
        keys
    };
    verify_id_token_with_keys(
        id_token,
        expected_client_id,
        expected_nonce,
        &keys,
        now_epoch_secs(),
    )
}
