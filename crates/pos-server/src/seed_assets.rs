//! The optional demo photos (BUILD_SPEC 3.9.1, 9.8, 12.8): `assets/demo/photos/<slug>.jpg`
//! at the repository root (WP-ASSETS), embedded into this binary and attached to the demo
//! items through `pos_core::seed::attach_demo_photos`, which runs each file through the normal
//! upload pipeline (5.9). The folder holds no photos in this build (section 20 OA-05) and may
//! not exist at all; zero photos is the normal case and leaves the monogram fallback (DESIGN 7.3).

use std::borrow::Cow;

use pos_core::seed;
use pos_core::services::menu_query;
use pos_core::{AppError, AppState};
use rust_embed::RustEmbed;

/// `assets/demo/photos/*.jpg`; dotfiles excluded (9.8). Nothing under `tests/` ships.
#[derive(RustEmbed)]
#[folder = "../../assets/demo/photos/"]
#[include = "*.jpg"]
#[exclude = ".*"]
#[allow_missing = true]
struct DemoPhotos;

/// Attaches the embedded photos to the demo outlets' items that have none yet; returns how
/// many were attached. Without embedded photos it reads nothing and returns 0.
pub(crate) async fn attach(s: &AppState) -> Result<usize, AppError> {
    if DemoPhotos::iter().next().is_none() {
        return Ok(0);
    }
    attach_from(s, |file| DemoPhotos::get(file).map(|f| f.data)).await
}

/// The mapping of [`attach`] with the photo source as a parameter: each demo item without a
/// photo looks up `<slugify(name)>.jpg` (3.9.1 file names; the item names come from the demo
/// outlets' public menus, so this crate keeps no copy of the seed).
pub(crate) async fn attach_from<F>(s: &AppState, photo: F) -> Result<usize, AppError>
where
    F: Fn(&str) -> Option<Cow<'static, [u8]>>,
{
    let mut names: Vec<String> = Vec::new();
    for outlet in menu_query::landing(s)
        .await?
        .into_iter()
        .filter(|o| o.is_demo)
    {
        let menu = menu_query::menu_for_outlet(s, &outlet.slug).await?;
        for item in menu.categories.into_iter().flat_map(|c| c.items) {
            if item.photo_url.is_none() && !names.contains(&item.name) {
                names.push(item.name);
            }
        }
    }
    let photos: Vec<(String, Cow<'static, [u8]>)> = names
        .into_iter()
        .filter_map(|name| {
            let file = format!("{}.jpg", seed::slugify(&name));
            photo(&file).map(|bytes| (name, bytes))
        })
        .collect();
    if photos.is_empty() {
        return Ok(0);
    }
    let pairs: Vec<(&str, &[u8])> = photos
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_ref()))
        .collect();
    seed::attach_demo_photos(s, &pairs).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_core::testing::TestApp;

    /// What the binary does on a demo start: `attach` gives exactly the demo items whose
    /// `<slug>.jpg` is embedded a photo, and reports that count. In this build the folder holds
    /// no photos (OA-05), so it returns 0 and every item keeps the monogram fallback.
    #[tokio::test]
    async fn attach_adds_exactly_the_embedded_photos() {
        let app = TestApp::new().await;
        let photo_count = |menu: &pos_core::MenuSnapshot| {
            menu.categories
                .iter()
                .flat_map(|c| &c.items)
                .filter(|i| i.photo_url.is_some())
                .count()
        };
        let menu = menu_query::menu_for_outlet(&app.state, "demo")
            .await
            .unwrap();
        assert_eq!(photo_count(&menu), 0, "the seed itself adds none");
        let embedded = menu
            .categories
            .iter()
            .flat_map(|c| &c.items)
            .filter(|i| DemoPhotos::get(&format!("{}.jpg", seed::slugify(&i.name))).is_some())
            .count();
        assert_eq!(attach(&app.state).await.unwrap(), embedded);
        let menu = menu_query::menu_for_outlet(&app.state, "demo")
            .await
            .unwrap();
        assert_eq!(photo_count(&menu), embedded, "one photo per embedded file");
    }

    #[tokio::test]
    async fn zero_photos_attach_nothing() {
        let app = TestApp::new().await;
        assert_eq!(attach_from(&app.state, |_| None).await.unwrap(), 0);
        let menu = menu_query::menu_for_outlet(&app.state, "demo")
            .await
            .unwrap();
        assert!(
            menu.categories
                .iter()
                .flat_map(|c| &c.items)
                .all(|i| i.photo_url.is_none()),
            "the monogram fallback stays"
        );
    }

    #[tokio::test]
    async fn a_photo_is_attached_by_its_slug_once() {
        let app = TestApp::new().await;
        let png = crate::test_png::png(24, 16);
        let source = |file: &str| (file == "mie-goreng-pedas.jpg").then(|| Cow::Owned(png.clone()));
        assert_eq!(attach_from(&app.state, source).await.unwrap(), 1);
        let menu = menu_query::menu_for_outlet(&app.state, "demo")
            .await
            .unwrap();
        let items: Vec<_> = menu.categories.iter().flat_map(|c| &c.items).collect();
        let mie = items.iter().find(|i| i.name == "Mie Goreng Pedas").unwrap();
        let photo = mie.photo_url.as_deref().unwrap();
        assert!(
            photo.starts_with("/uploads/") && photo.ends_with(".jpg"),
            "{photo}"
        );
        assert_eq!(
            items.iter().filter(|i| i.photo_url.is_some()).count(),
            1,
            "only the item whose file exists"
        );
        assert_eq!(
            attach_from(&app.state, source).await.unwrap(),
            0,
            "an item with a photo is skipped"
        );
    }
}
