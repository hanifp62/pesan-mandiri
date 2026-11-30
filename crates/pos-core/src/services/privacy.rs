//! Privacy statements (06 SEC-80 to SEC-87, 8.E): the `/privasi` page data. The nickname
//! erasure itself is `ordering::forget_name` and the 30-day purge is `jobs::purge_pii`.

use super::active_outlet_by_slug;
use crate::api::PrivacyPage;
use crate::domain::limits::PII_RETENTION_DAYS;
use crate::error::{AppError, ErrorCode};
use crate::state::AppState;

/// `GET /privasi?outlet={slug}` (5.2 `PrivacyPage`): the outlet's contact and nickname setting
/// when `slug` names an active outlet; without a slug the general statement. An unknown slug
/// is 404 OUTLET_NOT_FOUND.
pub async fn privacy_page(s: &AppState, slug: Option<&str>) -> Result<PrivacyPage, AppError> {
    let outlet = match slug {
        Some(slug) => Some(active_outlet_by_slug(s, slug).await.map_err(|e| {
            if e.error_code() == ErrorCode::OutletNotFound {
                e
            } else {
                AppError::coded(ErrorCode::OutletNotFound)
            }
        })?),
        None => None,
    };
    Ok(PrivacyPage {
        outlet_name: outlet.as_ref().map(|o| o.name.clone()),
        privacy_contact: outlet.as_ref().and_then(|o| o.privacy_contact.clone()),
        data_location: s.config.data_location.clone(),
        collect_nickname: outlet.as_ref().is_none_or(|o| o.collect_nickname),
        retention_days: PII_RETENTION_DAYS,
        is_demo: outlet.as_ref().is_some_and(|o| o.is_demo),
    })
}
