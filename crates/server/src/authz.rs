//! Yetki denetimi. Roller izin kümeleridir; uçlar rol değil izin sorar.

use dirhem_api_types::{CurrentUser, Permission};

use crate::error::ApiError;

/// Kullanıcının izni yoksa isteği reddeder. Hata eksik izni adıyla söyler: kullanıcı
/// yöneticisinden neyi isteyeceğini bilir.
pub fn require(user: &CurrentUser, permission: Permission) -> Result<(), ApiError> {
    if user.can(permission) {
        Ok(())
    } else {
        Err(ApiError::Needs(permission))
    }
}
