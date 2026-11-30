//! Upload pipeline (06 SEC-56, SEC-57; 05 8.6): magic-byte allowlist, bounded decode, server
//! re-encode to JPEG, random file names. Re-encoding drops EXIF (including GPS) and destroys
//! polyglot payloads.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};
use tokio::sync::Semaphore;

use crate::domain::limits::{PHOTO_MAX_BYTES, PHOTO_MAX_PX};
use crate::error::{AppError, ErrorCode};

/// Pipeline failures.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    /// Not a JPEG, PNG or WebP by magic bytes.
    #[error("not a JPEG, PNG or WebP file")]
    Rejected,
    /// Over the decode limits or corrupt.
    #[error("image too large or corrupt: {0}")]
    Decode(String),
    /// JPEG encoding failed.
    #[error("encode failed: {0}")]
    Encode(String),
}

/// Only the magic bytes decide; the filename and the client content type are ignored.
pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(ImageFormat::Png)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

/// Longest side of the detail rendition (5.9).
pub const DETAIL_PX: u32 = 720;
/// Side of the square thumbnail (5.9).
pub const THUMB_PX: u32 = 288;
/// JPEG quality of the detail rendition (5.9).
pub const DETAIL_QUALITY: u8 = 82;
/// JPEG quality of the thumbnail (5.9).
pub const THUMB_QUALITY: u8 = 80;

/// The two JPEG renditions of a menu photo, re-encoded from pixels (no metadata survives).
pub struct Renditions {
    /// At most 720 px on the longest side (smaller photos keep their size), quality 82.
    pub detail_jpeg: Vec<u8>,
    /// 288 x 288 center crop, quality 80.
    pub thumb_jpeg: Vec<u8>,
}

/// CPU heavy: call inside `spawn_blocking` behind a semaphore of 1.
pub fn reencode(bytes: &[u8]) -> Result<Renditions, UploadError> {
    let format = sniff(bytes).ok_or(UploadError::Rejected)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| UploadError::Decode(e.to_string()))?;
    let detail = if img.width().max(img.height()) > DETAIL_PX {
        img.resize(DETAIL_PX, DETAIL_PX, FilterType::Triangle)
    } else {
        img.clone()
    }
    .to_rgb8();
    let thumb = img
        .resize_to_fill(THUMB_PX, THUMB_PX, FilterType::Triangle)
        .to_rgb8();
    Ok(Renditions {
        detail_jpeg: jpeg(&detail, DETAIL_QUALITY)?,
        thumb_jpeg: jpeg(&thumb, THUMB_QUALITY)?,
    })
}

fn jpeg(img: &image::RgbImage, quality: u8) -> Result<Vec<u8>, UploadError> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(img)
        .map_err(|e| UploadError::Encode(e.to_string()))?;
    Ok(out)
}

/// File names stored in `menu_items.photo_path` and `photo_thumb_path`: each rendition gets
/// its own random `<uuid>.jpg` (40 chars, the DDL CHECK).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPhoto {
    /// Detail rendition file name.
    pub detail: String,
    /// Thumbnail file name.
    pub thumb: String,
}

/// `true` for names the uploads route may serve: `^[0-9a-f-]{36}\.jpg$` (06 SEC-57).
pub fn is_upload_name(name: &str) -> bool {
    name.len() == 40
        && name.ends_with(".jpg")
        && name[..36]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
}

/// Size, type and dimension checks with the API codes: 413 UPLOAD_TOO_LARGE over 3 MB or
/// 4096 px, 415 UPLOAD_REJECTED for anything that is not a decodable JPEG, PNG or WebP.
/// CPU heavy: call inside `spawn_blocking` (see [`process_menu_photo`]).
pub fn validate_and_reencode(bytes: &[u8]) -> Result<Renditions, AppError> {
    if bytes.len() > PHOTO_MAX_BYTES {
        return Err(AppError::coded(ErrorCode::UploadTooLarge));
    }
    let format = sniff(bytes).ok_or_else(|| AppError::coded(ErrorCode::UploadRejected))?;
    let (w, h) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| AppError::coded(ErrorCode::UploadRejected))?;
    if w > PHOTO_MAX_PX || h > PHOTO_MAX_PX {
        return Err(AppError::coded(ErrorCode::UploadTooLarge));
    }
    reencode(bytes).map_err(|e| match e {
        UploadError::Rejected | UploadError::Decode(_) => {
            AppError::coded(ErrorCode::UploadRejected)
        }
        UploadError::Encode(msg) => AppError::Internal(format!("photo encode: {msg}")),
    })
}

/// Writes both renditions as `<uuid>.jpg` (two different uuids, D-62) through a temporary file
/// in the same directory, `fsync` and a rename; files are mode 0600 and the directory 0700
/// (5.9, 2.7 `POS_UPLOAD_DIR`). Blocking.
pub fn store_menu_photo(dir: &Path, r: &Renditions) -> Result<StoredPhoto, AppError> {
    let detail = write_atomic(dir, &r.detail_jpeg)?;
    match write_atomic(dir, &r.thumb_jpeg) {
        Ok(thumb) => Ok(StoredPhoto { detail, thumb }),
        Err(e) => {
            delete_photo_files(dir, &[detail.as_str()]);
            Err(e)
        }
    }
}

fn write_atomic(dir: &Path, bytes: &[u8]) -> Result<String, AppError> {
    let io = |e: std::io::Error| AppError::Internal(format!("photo write: {e}"));
    private_dir(dir).map_err(io)?;
    let name = format!("{}.jpg", uuid::Uuid::new_v4());
    let tmp: PathBuf = dir.join(format!(".{name}.tmp"));
    {
        let mut f = private_create(&tmp).map_err(io)?;
        f.write_all(bytes).map_err(io)?;
        f.sync_all().map_err(io)?;
    }
    std::fs::rename(&tmp, dir.join(&name)).map_err(io)?;
    Ok(name)
}

/// Creates `dir` with mode 0700 (and tightens an existing one).
fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// A new file with mode 0600.
fn private_create(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Best-effort removal of replaced photo files (after commit). Names that are not upload
/// names are ignored.
pub fn delete_photo_files(dir: &Path, names: &[&str]) {
    for name in names.iter().filter(|n| is_upload_name(n)) {
        if let Err(e) = std::fs::remove_file(dir.join(name))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(event = "photo_delete_failed", error = %e, "photo delete failed");
        }
    }
}

/// Validates, re-encodes and stores a photo on the blocking pool behind `slots`
/// (`AppState::upload_slots`, one decode at a time, 06 SEC-56).
pub async fn process_menu_photo(
    slots: &Semaphore,
    dir: PathBuf,
    bytes: axum::body::Bytes,
) -> Result<StoredPhoto, AppError> {
    let _slot = slots
        .acquire()
        .await
        .map_err(|_| AppError::coded(ErrorCode::ServiceBusy))?;
    tokio::task::spawn_blocking(move || {
        let renditions = validate_and_reencode(&bytes)?;
        store_menu_photo(&dir, &renditions)
    })
    .await
    .map_err(|e| AppError::Internal(format!("photo task: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 120])
        });
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn reencodes_png_to_two_jpegs() {
        let r = reencode(&sample_png(1600, 1200)).unwrap();
        assert!(r.detail_jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
        let d = image::load_from_memory(&r.detail_jpeg).unwrap();
        let t = image::load_from_memory(&r.thumb_jpeg).unwrap();
        assert_eq!((d.width(), d.height()), (720, 540));
        assert_eq!((t.width(), t.height()), (288, 288));
        // 5.9: 720 px on the LONGEST side, so a portrait keeps its height at 720
        let portrait = reencode(&sample_png(1200, 1600)).unwrap();
        let p = image::load_from_memory(&portrait.detail_jpeg).unwrap();
        assert_eq!((p.width(), p.height()), (540, 720));
        // smaller photos are not upscaled
        let small = reencode(&sample_png(400, 300)).unwrap();
        let s = image::load_from_memory(&small.detail_jpeg).unwrap();
        assert_eq!((s.width(), s.height()), (400, 300));
    }

    #[test]
    fn rejects_svg_gif_and_oversized() {
        assert!(matches!(
            reencode(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            Err(UploadError::Rejected)
        ));
        assert!(matches!(
            reencode(b"GIF89a....."),
            Err(UploadError::Rejected)
        ));
        assert!(matches!(
            reencode(&sample_png(4100, 10)),
            Err(UploadError::Decode(_))
        ));
    }

    #[test]
    fn api_codes_and_storage() {
        let code = |r: Result<Renditions, AppError>| r.err().map(|e| e.error_code());
        assert_eq!(
            code(validate_and_reencode(b"GIF89a.....")),
            Some(ErrorCode::UploadRejected)
        );
        assert_eq!(
            code(validate_and_reencode(&sample_png(4100, 10))),
            Some(ErrorCode::UploadTooLarge)
        );
        assert_eq!(
            code(validate_and_reencode(&vec![0xFF; PHOTO_MAX_BYTES + 1])),
            Some(ErrorCode::UploadTooLarge)
        );
        let r = validate_and_reencode(&sample_png(800, 600)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let stored = store_menu_photo(dir.path(), &r).unwrap();
        assert!(is_upload_name(&stored.detail) && is_upload_name(&stored.thumb));
        assert_ne!(stored.detail, stored.thumb);
        assert!(dir.path().join(&stored.detail).exists());
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0, "temporary files are renamed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode(&dir.path().join(&stored.detail)),
                0o600,
                "5.9 files 0600"
            );
            assert_eq!(mode(&dir.path().join(&stored.thumb)), 0o600);
            assert_eq!(mode(dir.path()), 0o700, "2.7 upload dir 0700");
        }
        delete_photo_files(dir.path(), &[stored.detail.as_str(), "../../etc/passwd"]);
        assert!(!dir.path().join(&stored.detail).exists());
        assert!(!is_upload_name("../../../../../../../../etc/passwd.jpg"));
    }
}
