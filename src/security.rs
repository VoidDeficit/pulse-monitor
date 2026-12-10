use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dashmap::DashMap;
use rand::RngCore;
use sha2::{Digest, Sha256};

pub const SESSION_COOKIE: &str = "pulse_session";
pub const SESSION_DAYS: i64 = 14;

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("Could not hash password: {error}"))
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn password_policy(password: &str) -> Result<(), String> {
    if password.chars().count() < 8 {
        return Err("Use at least 8 characters.".to_string());
    }
    let lowered = password.to_ascii_lowercase();
    if matches!(
        lowered.as_str(),
        "password" | "password1" | "12345678" | "qwertyui" | "letmein1"
    ) {
        return Err("That password is too common.".to_string());
    }
    Ok(())
}

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn token_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(path)
            if path.starts_with('/')
                && !path.starts_with("//")
                && !path.contains('\\')
                && !path.chars().any(char::is_control) =>
        {
            path.to_string()
        }
        _ => "/admin".to_string(),
    }
}

#[derive(Debug, Clone)]
pub struct LimitResult {
    pub allowed: bool,
    pub retry_after: u64,
}

pub struct RateLimiter {
    attempts: usize,
    window: Duration,
    buckets: DashMap<String, Vec<Instant>>,
}

impl RateLimiter {
    pub fn new(attempts: usize, window: Duration) -> Self {
        Self {
            attempts,
            window,
            buckets: DashMap::new(),
        }
    }

    pub fn check(&self, key: &str) -> LimitResult {
        let now = Instant::now();
        if self.buckets.len() > 20_000 {
            self.buckets.retain(|_, bucket| {
                bucket
                    .last()
                    .is_some_and(|last| now.duration_since(*last) < self.window)
            });
        }
        let mut bucket = self.buckets.entry(key.to_string()).or_default();
        bucket.retain(|stamp| now.duration_since(*stamp) < self.window);
        if bucket.len() >= self.attempts {
            let retry = bucket
                .first()
                .map(|first| self.window.saturating_sub(now.duration_since(*first)))
                .unwrap_or(self.window);
            return LimitResult {
                allowed: false,
                retry_after: retry.as_secs().max(1),
            };
        }
        bucket.push(now);
        LimitResult {
            allowed: true,
            retry_after: 0,
        }
    }

    pub fn reset(&self, key: &str) {
        self.buckets.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_passwords() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password("correct horse battery staple", &hash));
        assert!(!verify_password("wrong password", &hash));
    }

    #[test]
    fn rejects_short_passwords() {
        assert!(password_policy("short").is_err());
        assert!(password_policy("long-enough-password").is_ok());
    }

    #[test]
    fn rate_limiter_blocks() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        assert!(limiter.check("a").allowed);
        assert!(limiter.check("a").allowed);
        assert!(!limiter.check("a").allowed);
    }
}
