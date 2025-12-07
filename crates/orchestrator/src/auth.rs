//! Authentication and authorization middleware.

use crate::db::{DbPool, TenantRepo};
use crate::error::AppError;
use crate::models::TenantRow;
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use sandbox_types::TenantId;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tracing::{debug, warn};

/// Header name for API key.
pub const API_KEY_HEADER: &str = "X-API-Key";

/// Extension trait for extracting tenant from request.
pub trait RequestTenantExt {
    fn tenant(&self) -> Option<&AuthenticatedTenant>;
}

impl RequestTenantExt for Request {
    fn tenant(&self) -> Option<&AuthenticatedTenant> {
        self.extensions().get::<AuthenticatedTenant>()
    }
}

/// Authenticated tenant information attached to requests.
#[derive(Debug, Clone)]
pub struct AuthenticatedTenant {
    pub id: TenantId,
    pub name: String,
    pub max_sandboxes: u32,
    pub max_concurrency: u32,
    pub rate_limit: u32,
}

impl From<TenantRow> for AuthenticatedTenant {
    fn from(row: TenantRow) -> Self {
        Self {
            id: row.tenant_id(),
            name: row.name,
            max_sandboxes: row.max_sandboxes as u32,
            max_concurrency: row.max_concurrency as u32,
            rate_limit: row.rate_limit as u32,
        }
    }
}

/// Hash an API key for storage/comparison.
pub fn hash_api_key(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hex::encode(hasher.finalize())
}

/// Generate a new API key.
pub fn generate_api_key() -> String {
    use base64::Engine;
    let bytes: [u8; 32] = rand_bytes();
    format!("sk_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// Generate random bytes (simple implementation).
fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    // Use a simple PRNG for key generation
    // In production, use a proper CSPRNG
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();

    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = ((seed >> (i % 16)) ^ (seed >> ((i + 8) % 16))) as u8;
    }
    bytes
}

/// Application state needed for auth.
#[derive(Clone)]
pub struct AuthState {
    pub db: Arc<DbPool>,
}

/// Authentication middleware.
pub async fn auth_middleware(
    State(state): State<AuthState>,
    mut request: Request,
    next: Next,
) -> Result<Response, AppError> {
    // Extract API key from header
    let api_key = request
        .headers()
        .get(API_KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let api_key = match api_key {
        Some(key) if !key.is_empty() => key,
        _ => {
            warn!("Missing or empty API key");
            return Err(AppError::unauthorized("Missing API key"));
        }
    };

    // Hash the API key
    let key_hash = hash_api_key(&api_key);

    // Look up tenant
    let tenant_repo = TenantRepo::new(&state.db);
    let tenant = tenant_repo
        .find_by_api_key_hash(&key_hash)
        .await?
        .ok_or_else(|| {
            warn!("Invalid API key");
            AppError::unauthorized("Invalid API key")
        })?;

    if !tenant.is_active {
        warn!("Tenant {} is inactive", tenant.id);
        return Err(AppError::forbidden("Tenant account is inactive"));
    }

    debug!("Authenticated tenant: {} ({})", tenant.name, tenant.id);

    // Attach tenant to request extensions
    let auth_tenant = AuthenticatedTenant::from(tenant);
    request.extensions_mut().insert(auth_tenant);

    // Continue to handler
    Ok(next.run(request).await)
}

/// Optional authentication middleware (doesn't fail if no key).
pub async fn optional_auth_middleware(
    State(state): State<AuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    // Try to extract and validate API key
    if let Some(api_key) = request
        .headers()
        .get(API_KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
    {
        let key_hash = hash_api_key(api_key);
        let tenant_repo = TenantRepo::new(&state.db);

        if let Ok(Some(tenant)) = tenant_repo.find_by_api_key_hash(&key_hash).await {
            if tenant.is_active {
                let auth_tenant = AuthenticatedTenant::from(tenant);
                request.extensions_mut().insert(auth_tenant);
            }
        }
    }

    next.run(request).await
}

/// Extract authenticated tenant from request extensions.
pub fn extract_tenant(request: &Request) -> Result<&AuthenticatedTenant, AppError> {
    request
        .extensions()
        .get::<AuthenticatedTenant>()
        .ok_or_else(|| AppError::unauthorized("Not authenticated"))
}

/// Check if tenant can create more sandboxes.
pub fn check_sandbox_limit(tenant: &AuthenticatedTenant, current_count: i64) -> Result<(), AppError> {
    if current_count >= tenant.max_sandboxes as i64 {
        return Err(AppError::rate_limited(format!(
            "Sandbox limit reached ({}/{})",
            current_count, tenant.max_sandboxes
        )));
    }
    Ok(())
}

/// Check if tenant can run more concurrent jobs.
pub fn check_concurrency_limit(tenant: &AuthenticatedTenant, running_count: i64) -> Result<(), AppError> {
    if running_count >= tenant.max_concurrency as i64 {
        return Err(AppError::rate_limited(format!(
            "Concurrency limit reached ({}/{})",
            running_count, tenant.max_concurrency
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hash_api_key() {
        let key = "sk_test_key_12345";
        let hash1 = hash_api_key(key);
        let hash2 = hash_api_key(key);

        // Same input produces same hash
        assert_eq!(hash1, hash2);

        // Hash is hex-encoded SHA256 (64 chars)
        assert_eq!(hash1.len(), 64);

        // Different input produces different hash
        let hash3 = hash_api_key("different_key");
        assert_ne!(hash1, hash3);
    }

    #[test]
    fn test_generate_api_key() {
        let key1 = generate_api_key();
        let key2 = generate_api_key();

        // Keys start with prefix
        assert!(key1.starts_with("sk_"));
        assert!(key2.starts_with("sk_"));

        // Keys are reasonably long
        assert!(key1.len() > 20);
    }

    #[test]
    fn test_check_sandbox_limit() {
        let tenant = AuthenticatedTenant {
            id: TenantId::new(),
            name: "Test".to_string(),
            max_sandboxes: 5,
            max_concurrency: 3,
            rate_limit: 100,
        };

        // Under limit
        assert!(check_sandbox_limit(&tenant, 4).is_ok());

        // At limit
        assert!(check_sandbox_limit(&tenant, 5).is_err());

        // Over limit
        assert!(check_sandbox_limit(&tenant, 10).is_err());
    }

    #[test]
    fn test_check_concurrency_limit() {
        let tenant = AuthenticatedTenant {
            id: TenantId::new(),
            name: "Test".to_string(),
            max_sandboxes: 5,
            max_concurrency: 3,
            rate_limit: 100,
        };

        // Under limit
        assert!(check_concurrency_limit(&tenant, 2).is_ok());

        // At limit
        assert!(check_concurrency_limit(&tenant, 3).is_err());
    }
}
