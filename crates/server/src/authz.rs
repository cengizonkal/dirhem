//! Yetki denetimi. Roller izin kümeleridir; uçlar rol değil izin sorar.

use dirhem_api_types::{CurrentUser, Permission};

use crate::error::ApiError;

/// Kullanıcının izni yoksa isteği reddeder.
pub fn require(user: &CurrentUser, permission: Permission) -> Result<(), ApiError> {
    if user.can(permission) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}
