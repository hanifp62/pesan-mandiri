//! Queue monitor shapes (BUILD_SPEC 5.2 display block and the binding 6.4 TV key allowlist;
//! 04 3.11 shapes; 06 SEC-58, D-44). Zero personal data: never a name, item, amount, note or
//! table. Every struct here serializes exactly the keys of its 6.4 list.

use serde::{Deserialize, Serialize};

use crate::domain::{CallKind, ReduceMotion, ServiceMode, TvTheme};
use crate::speech::ReadyAnnouncement;

/// `GET /api/tv/{slug}/snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvSnapshot {
    /// Shape version: 1.
    pub v: i64,
    /// Hub seq (ignore events at or below it).
    pub seq: u64,
    /// Hub boot id.
    pub boot_id: String,
    /// Server clock.
    pub server_time_ms: i64,
    /// Business date (a new date means a counter reset, `tv.reset`).
    pub business_date: String,
    /// Offset for the header clock.
    pub utc_offset_minutes: i32,
    /// Outlet header data.
    pub outlet: TvOutlet,
    /// TV settings.
    pub settings: TvSettings,
    /// Public status queued or preparing, `paid_at` ascending.
    pub preparing: Vec<TvEntry>,
    /// Public status ready within `tv_ready_ttl_minutes`, `ready_at` descending.
    pub ready: Vec<TvEntry>,
    /// The latest announced call within the TTL (3.4.6).
    pub call: Option<TvCall>,
}

/// Outlet header of the TV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvOutlet {
    /// Display name.
    pub name: String,
    /// Logo URL.
    pub logo_url: Option<String>,
    /// "Contoh Simulasi" badge.
    pub demo: bool,
}

/// TV settings (outlet columns `tv_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvSettings {
    /// Speak calls.
    pub voice: bool,
    /// Soft chime for a new paid order.
    pub new_order_chime: bool,
    /// Volume follows the hour.
    pub adaptive_volume: bool,
    /// Seconds a ready number stays (`tv_ready_ttl_minutes * 60`).
    pub ready_ttl_s: i64,
    /// Theme.
    pub theme: TvTheme,
    /// Overscan safe margin in permille.
    pub safe_margin_permille: i64,
    /// Motion preference.
    pub reduce_motion: ReduceMotion,
}

/// One number on the TV; never a name, item or amount.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvEntry {
    /// `A-023`.
    pub code: String,
    /// 23.
    pub no: i64,
    /// Dine-in or takeaway icon.
    pub mode: ServiceMode,
    /// `paid_at` in "Sedang Disiapkan", `ready_at` in "Siap Diambil".
    pub at_ms: i64,
}

/// A call of a ready number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvCall {
    /// `A-023`.
    pub code: String,
    /// First call or recall (which sentence the TV speaks, 11.4).
    pub kind: CallKind,
    /// When.
    pub at_ms: i64,
    /// The 04 sentences; `None` above 9999 (chime only).
    pub speech: Option<TvSpeech>,
}

/// The 04 6.1 sentences of one call, built on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvSpeech {
    /// `"id-ID"`.
    pub lang: String,
    /// `"A dua puluh tiga"`.
    pub spoken_code: String,
    /// `"Nomor antrean A dua puluh tiga, pesanan siap diambil."`
    pub primary: String,
    /// `"Sekali lagi, nomor antrean A dua puluh tiga, pesanan siap diambil."`
    pub repeat: String,
    /// `"Panggilan ulang. Nomor antrean A dua puluh tiga, pesanan siap diambil."`
    pub recall: String,
}

impl From<ReadyAnnouncement> for TvSpeech {
    fn from(a: ReadyAnnouncement) -> Self {
        Self {
            lang: a.lang.to_owned(),
            spoken_code: a.spoken_code,
            primary: a.primary,
            repeat: a.repeat,
            recall: a.recall,
        }
    }
}

impl TvCall {
    /// Builds a call with the 04 sentences for `code` (`speech` is `None` when the code cannot
    /// be spoken).
    pub fn new(code: &str, at_ms: i64, kind: CallKind) -> Self {
        Self {
            code: code.to_owned(),
            kind,
            at_ms,
            speech: crate::speech::announcement_for_queue_code(code).map(TvSpeech::from),
        }
    }
}

/// Data of `tv.order_queued` and `tv.order_unready`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvOrderEvent {
    /// Event seq.
    pub seq: u64,
    /// The number (`at_ms` = `paid_at`).
    pub order: TvEntry,
}

/// Data of `tv.order_ready`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvReadyEvent {
    /// Event seq.
    pub seq: u64,
    /// The number (`at_ms` = `ready_at`).
    pub order: TvEntry,
    /// The call.
    pub call: TvCall,
}

/// Data of `tv.order_recalled` (`kind = recall`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvCallEvent {
    /// Event seq.
    pub seq: u64,
    /// The call.
    pub call: TvCall,
}

/// Data of `tv.order_removed` (collected or voided).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvRemovedEvent {
    /// Event seq.
    pub seq: u64,
    /// The number to remove.
    pub code: String,
}

/// Data of `tv.settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvSettingsEvent {
    /// Event seq.
    pub seq: u64,
    /// New header data.
    pub outlet: TvOutlet,
    /// New settings.
    pub settings: TvSettings,
}

/// Data of `tv.reset` (new business day).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvResetEvent {
    /// Event seq.
    pub seq: u64,
    /// The new business date.
    pub business_date: String,
}

/// Data of `tv.test` ("Tes Suara di TV"; the TV speaks its constant test sentence, 11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TvTestEvent {
    /// Event seq.
    pub seq: u64,
}

/// Data of `ping` on every stream (every 15 s, 6.4; TV clients treat it as 04's `tv.ping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Server clock.
    pub server_time_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &serde_json::Value) -> Vec<String> {
        let mut k: Vec<String> = v
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        k.sort();
        k
    }

    #[test]
    fn tv_call_carries_the_04_sentences() {
        let call = TvCall::new("Q-024", 10, CallKind::First);
        let speech = call.speech.clone().unwrap();
        assert_eq!(
            speech.primary,
            "Nomor antrean Ki dua puluh empat, pesanan siap diambil."
        );
        assert_eq!(speech.lang, "id-ID");
        assert_eq!(speech.spoken_code, "Ki dua puluh empat");
        let recall = TvCall::new("A-023", 11, CallKind::Recall);
        assert!(
            recall
                .speech
                .unwrap()
                .recall
                .starts_with("Panggilan ulang.")
        );
        let silent = TvCall::new("A-10000", 12, CallKind::First);
        assert!(silent.speech.is_none());
        let v = serde_json::to_value(&call).unwrap();
        assert_eq!(v["kind"], "first");
    }

    #[test]
    fn every_tv_shape_has_exactly_its_6_4_keys() {
        let entry = TvEntry {
            code: "A-023".into(),
            no: 23,
            mode: ServiceMode::DineIn,
            at_ms: 1,
        };
        let call = TvCall::new("A-023", 2, CallKind::First);
        let outlet = TvOutlet {
            name: "Kantin Demo".into(),
            logo_url: None,
            demo: true,
        };
        let settings = TvSettings {
            voice: true,
            new_order_chime: true,
            adaptive_volume: true,
            ready_ttl_s: 900,
            theme: TvTheme::Dark,
            safe_margin_permille: 0,
            reduce_motion: ReduceMotion::Auto,
        };
        let snapshot = TvSnapshot {
            v: 1,
            seq: 3,
            boot_id: "b".into(),
            server_time_ms: 4,
            business_date: "2026-11-27".into(),
            utc_offset_minutes: 420,
            outlet: outlet.clone(),
            settings,
            preparing: vec![entry.clone()],
            ready: vec![],
            call: Some(call.clone()),
        };
        let cases: Vec<(serde_json::Value, &[&str])> = vec![
            (
                serde_json::to_value(&snapshot).unwrap(),
                &[
                    "boot_id",
                    "business_date",
                    "call",
                    "outlet",
                    "preparing",
                    "ready",
                    "seq",
                    "server_time_ms",
                    "settings",
                    "utc_offset_minutes",
                    "v",
                ],
            ),
            (
                serde_json::to_value(&entry).unwrap(),
                &["at_ms", "code", "mode", "no"],
            ),
            (
                serde_json::to_value(&call).unwrap(),
                &["at_ms", "code", "kind", "speech"],
            ),
            (
                serde_json::to_value(call.speech.as_ref().unwrap()).unwrap(),
                &["lang", "primary", "recall", "repeat", "spoken_code"],
            ),
            (
                serde_json::to_value(&outlet).unwrap(),
                &["demo", "logo_url", "name"],
            ),
            (
                serde_json::to_value(settings).unwrap(),
                &[
                    "adaptive_volume",
                    "new_order_chime",
                    "ready_ttl_s",
                    "reduce_motion",
                    "safe_margin_permille",
                    "theme",
                    "voice",
                ],
            ),
            (
                serde_json::to_value(TvOrderEvent {
                    seq: 1,
                    order: entry.clone(),
                })
                .unwrap(),
                &["order", "seq"],
            ),
            (
                serde_json::to_value(TvReadyEvent {
                    seq: 1,
                    order: entry,
                    call: call.clone(),
                })
                .unwrap(),
                &["call", "order", "seq"],
            ),
            (
                serde_json::to_value(TvCallEvent { seq: 1, call }).unwrap(),
                &["call", "seq"],
            ),
            (
                serde_json::to_value(TvRemovedEvent {
                    seq: 1,
                    code: "A-023".into(),
                })
                .unwrap(),
                &["code", "seq"],
            ),
            (
                serde_json::to_value(TvSettingsEvent {
                    seq: 1,
                    outlet,
                    settings,
                })
                .unwrap(),
                &["outlet", "seq", "settings"],
            ),
            (
                serde_json::to_value(TvResetEvent {
                    seq: 1,
                    business_date: "2026-11-28".into(),
                })
                .unwrap(),
                &["business_date", "seq"],
            ),
            (
                serde_json::to_value(TvTestEvent { seq: 1 }).unwrap(),
                &["seq"],
            ),
            (
                serde_json::to_value(Ping { server_time_ms: 1 }).unwrap(),
                &["server_time_ms"],
            ),
        ];
        for (value, allowed) in cases {
            assert_eq!(keys(&value), allowed, "{value}");
        }
        let v = serde_json::to_value(settings).unwrap();
        assert_eq!(
            (v["theme"].as_str(), v["reduce_motion"].as_str()),
            (Some("dark"), Some("auto"))
        );
    }
}
