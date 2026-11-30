//! The privacy notice `/privasi` (BUILD_SPEC 5.2, 8.E; 06 SEC-81, SEC-86, SEC-87).

use serde::{Deserialize, Serialize};

/// Values of the privacy page (10.1 C10), filled from the outlet settings and
/// `POS_DATA_LOCATION`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyPage {
    /// The outlet named by `?outlet=`, when it exists.
    pub outlet_name: Option<String>,
    /// The outlet's contact for privacy requests (06 SEC-86).
    pub privacy_contact: Option<String>,
    /// `POS_DATA_LOCATION`: "Data disimpan di server yang berlokasi di {lokasi}." (06 SEC-87).
    pub data_location: String,
    /// The outlet collects nicknames.
    pub collect_nickname: bool,
    /// Days before nicknames, notes and device hashes are erased (3.8): 30.
    pub retention_days: i64,
    /// Demo outlet (`[Contoh Simulasi]`).
    pub is_demo: bool,
}
