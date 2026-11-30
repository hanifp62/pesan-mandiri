//! The no-JS admin forms (BUILD_SPEC 5.1, 4.1): one form type for every page post, read with
//! `pos_core::http::StaffForm` after the role extractor, so `_csrf` is checked against the
//! session (constant time, 403 when missing or wrong) before any field is used.
//!
//! The body is kept as the ordered list of `name=value` pairs: an admin page carries several
//! small forms (price, availability, archive, a section of Pengaturan) told apart by the hidden
//! `intent` field, and repeated rows (opening hours, options of a group) use indexed names.

use pos_core::http::FormCsrf;
use serde::Deserialize;

/// The fields of one submitted admin form, in submission order.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct Fields(Vec<(String, String)>);

impl FormCsrf for Fields {
    fn csrf(&self) -> &str {
        self.get("_csrf").unwrap_or_default()
    }
}

impl Fields {
    /// The first value of `name`, as sent.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The first value of `name`, or `""`.
    pub(crate) fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or_default()
    }

    /// The value of `name` when present and not blank (trimmed).
    pub(crate) fn opt(&self, name: &str) -> Option<&str> {
        self.get(name).map(str::trim).filter(|v| !v.is_empty())
    }

    /// Every value of `name` (checkbox groups).
    pub(crate) fn all(&self, name: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// A checkbox or switch: present with any non-empty value other than `0` or `false`.
    pub(crate) fn flag(&self, name: &str) -> bool {
        self.all(name)
            .iter()
            .any(|v| !v.is_empty() && *v != "0" && *v != "false")
    }

    /// The `intent` field that names the action of a page post.
    pub(crate) fn intent(&self) -> &str {
        self.text("intent")
    }

    /// A whole number field: `Ok(None)` when blank, `Err(())` when not a number.
    pub(crate) fn int(&self, name: &str) -> Result<Option<i64>, ()> {
        match self.opt(name) {
            None => Ok(None),
            Some(v) => v.parse::<i64>().map(Some).map_err(|_| ()),
        }
    }

    /// The submitted pairs (tests and re-rendering).
    #[cfg(test)]
    pub(crate) fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn urlencoded_pairs_keep_order_and_repeats() {
        use axum::extract::FromRequest;
        let req = axum::http::Request::post("/")
            .header(
                axum::http::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(axum::body::Body::from(
                "_csrf=abc&intent=save&group=a&group=b&opt_name_0=Level+0",
            ))
            .unwrap();
        let axum::Form(f) = axum::Form::<Fields>::from_request(req, &()).await.unwrap();
        assert_eq!(f.csrf(), "abc");
        assert_eq!(f.intent(), "save");
        assert_eq!(f.all("group"), vec!["a", "b"]);
        assert_eq!(f.text("opt_name_0"), "Level 0");
        assert_eq!(f.get("missing"), None);
        assert_eq!(f.text("missing"), "");
    }

    #[test]
    fn flags_numbers_and_blanks() {
        let f = Fields::from_pairs(&[
            ("on", "1"),
            ("off", "0"),
            ("blank", "  "),
            ("n", " 12 "),
            ("bad", "1a"),
        ]);
        assert!(f.flag("on"));
        assert!(!f.flag("off"));
        assert!(!f.flag("absent"));
        assert_eq!(f.opt("blank"), None);
        assert_eq!(f.int("n"), Ok(Some(12)));
        assert_eq!(f.int("blank"), Ok(None));
        assert_eq!(f.int("bad"), Err(()));
    }

    #[test]
    fn a_form_without_csrf_presents_an_empty_token() {
        let f = Fields::from_pairs(&[("intent", "save")]);
        assert_eq!(f.csrf(), "", "StaffForm rejects an empty token");
    }
}
