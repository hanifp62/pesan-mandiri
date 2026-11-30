//! Menu photos (5.5, 5.9, 06 SEC-56): the no-JS form `POST /staff/menu/{id}/foto` reads the
//! `_csrf` part before the file; the JSON route takes exactly one `photo` part; the magic bytes
//! decide (an SVG or a renamed text file is 415), 3 MB is the ceiling (413), a missing or second
//! file is 422; refused uploads keep the stored photo.

use pos_core::Role;
use pos_core::domain::limits::PHOTO_MAX_BYTES;

use super::{Admin, PNG, Part, code, html, location};

const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>";

#[tokio::test]
async fn no_js_photo_form_reads_the_csrf_part_first() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let other = t.app.login(Role::Owner).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let uri = format!("/staff/menu/{item}/foto");
    let token = manager.csrf_token.clone();

    let refused: [(&str, Vec<Part<'_>>); 4] = [
        (
            "file before _csrf",
            vec![
                Part::File("photo", "teh.png", "image/png", PNG),
                Part::Text("_csrf", &token),
            ],
        ),
        (
            "no _csrf",
            vec![Part::File("photo", "teh.png", "image/png", PNG)],
        ),
        (
            "wrong _csrf",
            vec![
                Part::Text("_csrf", "salah"),
                Part::File("photo", "teh.png", "image/png", PNG),
            ],
        ),
        (
            "another session's _csrf",
            vec![
                Part::Text("_csrf", &other.csrf_token),
                Part::File("photo", "teh.png", "image/png", PNG),
            ],
        ),
    ];
    for (what, parts) in &refused {
        let res = t.multipart(&uri, &manager, parts, false).await;
        html(res, 403, what).await;
    }
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert!(
        view["photo_url"].is_null(),
        "no refused form stored a photo"
    );

    let res = t
        .multipart(
            &uri,
            &manager,
            &[
                Part::Text("_csrf", &token),
                Part::File("photo", "teh.png", "image/png", PNG),
            ],
            false,
        )
        .await;
    assert_eq!(res.status(), 303);
    assert_eq!(
        location(&res),
        format!("/staff/menu/{item}?ok=photo-saved#foto")
    );
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    let url = view["photo_url"].as_str().unwrap_or_default();
    assert!(
        url.ends_with(".jpg"),
        "the server re-encodes to JPEG: {url}"
    );
    assert!(
        !url.contains("teh.png"),
        "the client file name is never used"
    );
}

#[tokio::test]
async fn no_js_photo_errors_stay_on_the_item_page() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let uri = format!("/staff/menu/{item}/foto");
    let token = manager.csrf_token.clone();
    let big = vec![0x89_u8; PHOTO_MAX_BYTES + 1];

    let cases: [(&str, u16, Vec<Part<'_>>); 5] = [
        (
            "an SVG",
            415,
            vec![
                Part::Text("_csrf", &token),
                Part::File("photo", "logo.svg", "image/svg+xml", SVG),
            ],
        ),
        (
            "text renamed to .png",
            415,
            vec![
                Part::Text("_csrf", &token),
                Part::File("photo", "menu.png", "image/png", b"bukan gambar"),
            ],
        ),
        (
            "over 3 MB",
            413,
            vec![
                Part::Text("_csrf", &token),
                Part::File("photo", "besar.png", "image/png", &big),
            ],
        ),
        ("no file", 422, vec![Part::Text("_csrf", &token)]),
        (
            "two files",
            422,
            vec![
                Part::Text("_csrf", &token),
                Part::File("photo", "a.png", "image/png", PNG),
                Part::File("photo", "b.png", "image/png", PNG),
            ],
        ),
    ];
    for (what, status, parts) in &cases {
        let res = t.multipart(&uri, &manager, parts, false).await;
        let body = html(res, *status, what).await;
        assert!(
            body.contains("id=\"item-photo\""),
            "{what}: the item page again"
        );
        assert!(
            body.contains("aria-invalid=\"true\""),
            "{what}: the photo field is marked"
        );
        assert!(
            !body.contains("onload=\"alert(1)\""),
            "{what}: the file is never echoed"
        );
    }
    let res = t
        .post_raw(
            &uri,
            Some(&manager),
            "application/x-www-form-urlencoded",
            format!("_csrf={token}").into_bytes(),
        )
        .await;
    assert_eq!(res.status(), 415, "the photo form is multipart only");
    let view = t
        .read(&format!("/api/admin/menu-items/{item}"), &manager)
        .await;
    assert!(view["photo_url"].is_null(), "nothing was stored");
}

#[tokio::test]
async fn api_photo_route_checks_type_size_and_parts() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let uri = format!("/api/admin/menu-items/{item}/photo");
    let big = vec![0xFF_u8; PHOTO_MAX_BYTES + 1];

    let res = t
        .api(
            "POST",
            &uri,
            serde_json::json!({"photo": "data:image/png;base64,AA"}),
            &manager,
        )
        .await;
    assert_eq!(res.status(), 415, "JSON is not an upload");

    let cases: [(&str, u16, &str, Vec<Part<'_>>); 4] = [
        (
            "svg",
            415,
            "UPLOAD_REJECTED",
            vec![Part::File("photo", "x.svg", "image/svg+xml", SVG)],
        ),
        (
            "too large",
            413,
            "UPLOAD_TOO_LARGE",
            vec![Part::File("photo", "x.jpg", "image/jpeg", &big)],
        ),
        (
            "two files",
            422,
            "VALIDATION_FAILED",
            vec![
                Part::File("photo", "a.png", "image/png", PNG),
                Part::File("photo", "b.png", "image/png", PNG),
            ],
        ),
        (
            "other field",
            422,
            "VALIDATION_FAILED",
            vec![Part::File("gambar", "a.png", "image/png", PNG)],
        ),
    ];
    for (what, status, error, parts) in &cases {
        let res = t.multipart(&uri, &manager, parts, true).await;
        assert_eq!(res.status(), *status, "{what}");
        assert_eq!(code(res).await, *error, "{what}");
    }

    let res = t
        .multipart(
            &uri,
            &manager,
            &[
                Part::Text("_csrf", &manager.csrf_token),
                Part::File("photo", "a.png", "image/png", PNG),
            ],
            true,
        )
        .await;
    assert_eq!(
        res.status(),
        200,
        "the no-JS shape is accepted by the JSON route too"
    );
    let view = pos_core::testing::read_json(res).await;
    assert!(
        view["photo_url"]
            .as_str()
            .is_some_and(|u| u.ends_with(".jpg"))
    );
    assert!(view["thumb_url"].as_str().is_some());

    let res = t
        .api("DELETE", &uri, serde_json::Value::Null, &manager)
        .await;
    assert_eq!(res.status(), 200);
    let view = pos_core::testing::read_json(res).await;
    assert!(
        view["photo_url"].is_null(),
        "the photo is removed, the monogram shows"
    );
}

/// V2-02: `menu-admin.js` sends a file of at most `PHOTO_MAX_BYTES` as it is and re-encodes a
/// bigger one on the device, so both photo routes take a file of exactly that size with its
/// multipart framing (the no-JS form with its `_csrf` part first); one byte more is 413 above.
#[tokio::test]
async fn a_photo_of_exactly_the_limit_is_saved_by_both_routes() {
    let t = Admin::new().await;
    let manager = t.app.login(Role::Manager).await;
    let item = t.app.item_id("Es Teh Manis").await;
    let photo = png_of_len(PHOTO_MAX_BYTES);
    assert_eq!(photo.len(), PHOTO_MAX_BYTES);

    let res = t
        .multipart(
            &format!("/api/admin/menu-items/{item}/photo"),
            &manager,
            &[Part::File("photo", "teh.png", "image/png", &photo)],
            true,
        )
        .await;
    assert_eq!(res.status(), 200, "the JSON route of the page module");
    let view = pos_core::testing::read_json(res).await;
    assert!(
        view["photo_url"]
            .as_str()
            .is_some_and(|u| u.ends_with(".jpg"))
    );

    let res = t
        .multipart(
            &format!("/staff/menu/{item}/foto"),
            &manager,
            &[
                Part::Text("_csrf", &manager.csrf_token),
                Part::File("photo", "teh.png", "image/png", &photo),
            ],
            false,
        )
        .await;
    assert_eq!(res.status(), 303, "the no-JS form");
    assert_eq!(
        location(&res),
        format!("/staff/menu/{item}?ok=photo-saved#foto")
    );
}

/// The 2 x 2 `PNG` grown to exactly `len` bytes by a private ancillary chunk after `IHDR`, which
/// decoders skip, so the file stays valid at any size.
fn png_of_len(len: usize) -> Vec<u8> {
    const IHDR_END: usize = 8 + 25;
    let mut chunk = b"pmPd".to_vec();
    chunk.resize(4 + len - PNG.len() - 12, b'Z');
    let mut out = PNG[..IHDR_END].to_vec();
    out.extend_from_slice(&u32::try_from(chunk.len() - 4).expect("fits").to_be_bytes());
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&crc32(&chunk).to_be_bytes());
    out.extend_from_slice(&PNG[IHDR_END..]);
    out
}

/// CRC-32 of ISO 3309, the check value of a PNG chunk (type and data).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
