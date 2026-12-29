//! Image transforms for `file` fields.
//!
//! A download URL takes transform parameters, so a page asks for the size it
//! needs rather than shipping a 4000px photo into a 400px slot:
//!
//! ```text
//! /api/files/articles/abc123/cover?w=800&format=webp
//! /api/files/articles/abc123/cover?w=400&h=400&fit=cover
//! ```
//!
//! # Why the server and not the client
//!
//! A browser can scale an image, but only after downloading it. The cost that
//! matters — bytes over the wire, and decode time on a phone — is already paid
//! by then. Resizing here is the only place it can be avoided.
//!
//! # Permission is unchanged
//!
//! A transform is applied to bytes the caller was already allowed to read:
//! `download` reads the record first, which is what applies the view rule.
//! Adding `?w=` to a URL cannot reach a file the plain URL could not.
//!
//! # Cache
//!
//! A derivative is expensive once and free afterwards. The cache key covers
//! the source file's identity *and* the transform, so editing a file produces
//! a different key rather than serving the previous image — the common bug in
//! a naive cache, and an unpleasant one, because it looks like the upload
//! silently failed.
//!
//! Entries live beside the uploads and are disposable: deleting the directory
//! costs one re-render, never data.

use crate::error::{Error, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Largest dimension a transform may ask for.
///
/// Not a performance guard so much as an amplification one: without it a
/// request for 40000px turns a 200 KiB upload into gigabytes of work.
pub const MAX_DIMENSION: u32 = 4000;

/// Largest source image that will be decoded, in pixels.
///
/// A small file can decode to an enormous bitmap — the classic decompression
/// bomb — so the limit is on the decoded size, not the file size.
pub const MAX_SOURCE_PIXELS: u64 = 50_000_000;

/// Default JPEG quality: visually clean, and far smaller than the default 100.
pub const DEFAULT_QUALITY: u8 = 82;

/// Directory holding rendered derivatives, beside the uploads.
pub const CACHE_DIR: &str = ".variants";

/// How a requested box is filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Fit inside the box, preserving aspect. Never crops, never upscales.
    Contain,
    /// Fill the box, preserving aspect, cropping the overflow.
    Cover,
    /// Ignore aspect ratio and use the box exactly.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    Webp,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Webp => "webp",
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Format::Jpeg => "image/jpeg",
            Format::Png => "image/png",
            Format::Webp => "image/webp",
        }
    }

    fn parse(text: &str) -> Result<Format> {
        match text.to_ascii_lowercase().as_str() {
            "jpeg" | "jpg" => Ok(Format::Jpeg),
            "png" => Ok(Format::Png),
            "webp" => Ok(Format::Webp),
            other => Err(Error::bad(format!(
                "unsupported format {other:?}; expected jpeg, png or webp"
            ))),
        }
    }
}

/// What the caller asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transform {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fit: Fit,
    pub format: Option<Format>,
    pub quality: u8,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            width: None,
            height: None,
            fit: Fit::Contain,
            format: None,
            quality: DEFAULT_QUALITY,
        }
    }
}

impl Transform {
    /// Read a transform off the query string.
    ///
    /// An unknown parameter is ignored rather than refused: query strings pick
    /// up cache-busters and analytics tags, and failing on `?v=3` would be
    /// surprising. A *known* parameter with a bad value is refused, because
    /// silently serving the wrong size is worse than an error.
    pub fn from_query(query: &HashMap<String, String>) -> Result<Transform> {
        let dimension = |key: &str| -> Result<Option<u32>> {
            match query.get(key) {
                None => Ok(None),
                Some(raw) => {
                    let value: u32 = raw
                        .parse()
                        .map_err(|_| Error::bad(format!("{key} must be a whole number")))?;
                    if value == 0 || value > MAX_DIMENSION {
                        return Err(Error::bad(format!(
                            "{key} must be between 1 and {MAX_DIMENSION}"
                        )));
                    }
                    Ok(Some(value))
                }
            }
        };

        let fit = match query.get("fit").map(String::as_str) {
            None | Some("contain") => Fit::Contain,
            Some("cover") => Fit::Cover,
            Some("stretch") => Fit::Stretch,
            Some(other) => {
                return Err(Error::bad(format!(
                    "unknown fit {other:?}; expected contain, cover or stretch"
                )));
            }
        };

        let quality = match query.get("q") {
            None => DEFAULT_QUALITY,
            Some(raw) => {
                let value: u8 = raw
                    .parse()
                    .map_err(|_| Error::bad("q must be a whole number"))?;
                if !(1..=100).contains(&value) {
                    return Err(Error::bad("q must be between 1 and 100"));
                }
                value
            }
        };

        Ok(Transform {
            width: dimension("w")?,
            height: dimension("h")?,
            fit,
            format: query.get("format").map(|f| Format::parse(f)).transpose()?,
            quality,
        })
    }

    /// True when there is nothing to do and the original should be served.
    pub fn is_identity(&self) -> bool {
        self.width.is_none() && self.height.is_none() && self.format.is_none()
    }

    /// The transform, as a string that differs whenever the result would.
    fn cache_key(&self) -> String {
        format!(
            "w={:?};h={:?};fit={:?};format={:?};q={}",
            self.width, self.height, self.fit, self.format, self.quality
        )
    }
}

/// A rendered image, ready to serve.
pub struct Rendered {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    /// Identifies these exact bytes, for `ETag` and conditional requests.
    pub etag: String,
}

/// Whether a file is worth handing to the image decoder at all.
pub fn is_image(filename: &str) -> bool {
    matches!(
        mime_guess::from_path(filename)
            .first()
            .as_ref()
            .map(|m| m.as_ref()),
        Some("image/jpeg" | "image/png" | "image/gif" | "image/webp")
    )
}

/// Identify a source file cheaply, without reading it.
///
/// Path, length and modification time: enough that replacing a file changes
/// the key, and cheap enough to do on every request.
fn source_fingerprint(path: &Path) -> Result<String> {
    let meta =
        std::fs::metadata(path).map_err(|_| Error::NotFound(format!("file {}", path.display())))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    hasher.update(meta.len().to_le_bytes());
    hasher.update(modified.to_le_bytes());
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An `ETag` for the original file, so even an untransformed read revalidates.
pub fn original_etag(path: &Path) -> Result<String> {
    source_fingerprint(path)
}

/// Render a transform, from cache when it has been asked for before.
///
/// The decode and resize are CPU-bound and happen on a blocking thread: a
/// large image can take tens of milliseconds, which is long enough to matter
/// to every other request sharing the runtime worker.
pub async fn render(
    source: PathBuf,
    cache_root: PathBuf,
    transform: Transform,
) -> Result<Rendered> {
    tokio::task::spawn_blocking(move || render_blocking(&source, &cache_root, transform))
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("image task failed: {e}")))?
}

fn render_blocking(source: &Path, cache_root: &Path, transform: Transform) -> Result<Rendered> {
    let fingerprint = source_fingerprint(source)?;

    let mut hasher = Sha256::new();
    hasher.update(fingerprint.as_bytes());
    hasher.update(transform.cache_key().as_bytes());
    let key = hex(&hasher.finalize());

    let format = transform.format.unwrap_or_else(|| {
        // Without an explicit format, keep the source's — except that GIF
        // becomes PNG, since resizing an animated GIF would silently drop the
        // animation and a still PNG at least does not pretend otherwise.
        match ImageFormat::from_path(source) {
            Ok(ImageFormat::Png | ImageFormat::Gif) => Format::Png,
            Ok(ImageFormat::WebP) => Format::Webp,
            _ => Format::Jpeg,
        }
    });

    // Two levels of directory, so a busy project does not end up with a
    // hundred thousand entries in one folder.
    let bucket = cache_root.join(CACHE_DIR).join(&key[..2]);
    let cached = bucket.join(format!("{key}.{}", format.extension()));
    if let Ok(bytes) = std::fs::read(&cached) {
        return Ok(Rendered {
            bytes,
            mime: format.mime(),
            etag: key,
        });
    }

    let bytes =
        std::fs::read(source).map_err(|_| Error::NotFound(format!("file {}", source.display())))?;
    let rendered = transcode(&bytes, transform, format)?;

    // Best-effort: a cache that cannot be written still serves correctly, and
    // failing the request over it would be the wrong trade.
    let _ = std::fs::create_dir_all(&bucket);
    let temporary = bucket.join(format!("{key}.tmp"));
    if std::fs::write(&temporary, &rendered).is_ok() {
        // Rename rather than write in place, so a concurrent reader sees
        // either nothing or a whole file, never half of one.
        let _ = std::fs::rename(&temporary, &cached);
    }

    Ok(Rendered {
        bytes: rendered,
        mime: format.mime(),
        etag: key,
    })
}

/// Decode, resize and re-encode.
/// A picture made over for server code (`Sluurp.image.resize`): fitted into `width` × `height` (either may be left
/// out), as `format` (`jpeg`, `png`, `webp`) at `quality`, never larger than it was. What it gives, and its type.
pub fn resize_bytes(bytes: &[u8], width: Option<u32>, height: Option<u32>, fit: &str, format: &str, quality: Option<u8>) -> Result<(Vec<u8>, &'static str)> {
    let fit = match fit {
        "" | "contain" => Fit::Contain,
        "cover" => Fit::Cover,
        "stretch" | "fill" => Fit::Stretch,
        other => return Err(Error::bad(format!("unsupported fit {other:?}; expected contain, cover or stretch"))),
    };
    let format = Format::parse(if format.is_empty() { "jpeg" } else { format })?;
    let clamp = |d: Option<u32>| d.map(|d| d.clamp(1, MAX_DIMENSION));
    let transform = Transform { width: clamp(width), height: clamp(height), fit, format: Some(format), quality: quality.unwrap_or(DEFAULT_QUALITY).clamp(1, 100) };
    Ok((transcode(bytes, transform, format)?, format.mime()))
}

fn transcode(bytes: &[u8], transform: Transform, format: Format) -> Result<Vec<u8>> {
    let measure = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| Error::bad(format!("reading the image: {e}")))?;

    // The dimensions are read from the header before anything is decoded, so
    // a bomb is refused rather than allocated.
    let (source_width, source_height) = measure.into_dimensions().map_err(|e| {
        Error::bad(format!(
            "this file is not an image the server can read: {e}"
        ))
    })?;
    if u64::from(source_width) * u64::from(source_height) > MAX_SOURCE_PIXELS {
        return Err(Error::bad(format!(
            "image is {source_width}x{source_height}, above the {MAX_SOURCE_PIXELS} pixel limit"
        )));
    }

    let image = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| Error::bad(format!("reading the image: {e}")))?
        .decode()
        .map_err(|e| Error::bad(format!("decoding the image: {e}")))?;
    let image = resize(image, transform, source_width, source_height);

    let mut out = Vec::new();
    match format {
        Format::Jpeg => {
            // JPEG has no alpha; without this an image with transparency
            // encodes as noise where the transparent pixels were.
            let rgb = image.to_rgb8();
            JpegEncoder::new_with_quality(&mut out, transform.quality)
                .encode(
                    &rgb,
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|e| Error::Other(anyhow::anyhow!("encoding JPEG: {e}")))?;
        }
        Format::Png => {
            image
                .write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png)
                .map_err(|e| Error::Other(anyhow::anyhow!("encoding PNG: {e}")))?;
        }
        Format::Webp => {
            // Lossless: the encoder in `image` does not do lossy WebP. For a
            // screenshot or a logo that is a win over PNG; for a photograph it
            // is not, which is why `format=jpeg` stays the default there.
            let rgba = image.to_rgba8();
            image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                .encode(
                    &rgba,
                    rgba.width(),
                    rgba.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(|e| Error::Other(anyhow::anyhow!("encoding WebP: {e}")))?;
        }
    }
    Ok(out)
}

fn resize(image: DynamicImage, transform: Transform, width: u32, height: u32) -> DynamicImage {
    let (Some(target_width), Some(target_height)) = target(transform, width, height) else {
        return image;
    };
    if target_width == width && target_height == height {
        return image;
    }

    // Lanczos3 for the quality; this runs once per derivative, not per
    // request, so the slower filter is the right trade.
    match transform.fit {
        Fit::Stretch => image.resize_exact(target_width, target_height, FilterType::Lanczos3),
        Fit::Contain => image.resize(target_width, target_height, FilterType::Lanczos3),
        Fit::Cover => image.resize_to_fill(target_width, target_height, FilterType::Lanczos3),
    }
}

/// The box to fit into, given what was asked for and what the source is.
///
/// Missing dimensions are filled from the source's aspect ratio, and nothing
/// is ever upscaled: enlarging an image adds no detail, only bytes.
fn target(transform: Transform, width: u32, height: u32) -> (Option<u32>, Option<u32>) {
    let (w, h) = match (transform.width, transform.height) {
        (None, None) => return (None, None),
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let scaled = (u64::from(height) * u64::from(w) / u64::from(width).max(1)) as u32;
            (w, scaled.max(1))
        }
        (None, Some(h)) => {
            let scaled = (u64::from(width) * u64::from(h) / u64::from(height).max(1)) as u32;
            (scaled.max(1), h)
        }
    };

    if transform.fit == Fit::Stretch {
        return (Some(w.min(width.max(1))), Some(h.min(height.max(1))));
    }
    (Some(w.min(width)), Some(h.min(height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn server_code_resizes_a_picture_never_larger() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(1280, 640, image::Rgb([200, 30, 30])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (jpeg, kind) = resize_bytes(png.get_ref(), Some(640), None, "", "", Some(78)).unwrap();
        assert_eq!(kind, "image/jpeg");
        let made = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((made.width(), made.height()), (640, 320));
        let (_, _) = resize_bytes(png.get_ref(), Some(4000), None, "", "webp", None).unwrap();
        assert!(resize_bytes(b"not a picture", Some(10), None, "", "", None).is_err());
        assert!(resize_bytes(png.get_ref(), Some(10), None, "squash", "", None).is_err());
    }

    #[test]
    fn an_empty_query_is_the_identity() {
        let t = Transform::from_query(&query(&[])).unwrap();
        assert!(t.is_identity());
    }

    #[test]
    fn an_unknown_parameter_is_ignored() {
        // Cache-busters and analytics tags ride along on URLs.
        let t = Transform::from_query(&query(&[("v", "3"), ("utm_source", "x")])).unwrap();
        assert!(t.is_identity());
    }

    #[test]
    fn a_bad_value_for_a_known_parameter_is_refused() {
        // Serving the wrong size silently is worse than an error.
        assert!(Transform::from_query(&query(&[("w", "wide")])).is_err());
        assert!(Transform::from_query(&query(&[("w", "0")])).is_err());
        assert!(Transform::from_query(&query(&[("w", "999999")])).is_err());
        assert!(Transform::from_query(&query(&[("fit", "squish")])).is_err());
        assert!(Transform::from_query(&query(&[("format", "tiff")])).is_err());
        assert!(Transform::from_query(&query(&[("q", "0")])).is_err());
        assert!(Transform::from_query(&query(&[("q", "101")])).is_err());
    }

    #[test]
    fn a_missing_dimension_follows_the_aspect_ratio() {
        let t = Transform {
            width: Some(100),
            ..Transform::default()
        };
        assert_eq!(target(t, 400, 200), (Some(100), Some(50)));

        let t = Transform {
            height: Some(50),
            ..Transform::default()
        };
        assert_eq!(target(t, 400, 200), (Some(100), Some(50)));
    }

    #[test]
    fn nothing_is_upscaled() {
        // Enlarging adds no detail, only bytes.
        let t = Transform {
            width: Some(4000),
            height: Some(4000),
            ..Transform::default()
        };
        assert_eq!(target(t, 100, 80), (Some(100), Some(80)));
    }

    #[test]
    fn different_transforms_have_different_cache_keys() {
        let a = Transform {
            width: Some(100),
            ..Transform::default()
        };
        let b = Transform {
            width: Some(200),
            ..Transform::default()
        };
        let c = Transform {
            width: Some(100),
            quality: 50,
            ..Transform::default()
        };
        assert_ne!(a.cache_key(), b.cache_key());
        assert_ne!(a.cache_key(), c.cache_key());
    }

    #[test]
    fn only_readable_images_are_offered_to_the_decoder() {
        assert!(is_image("photo.jpg"));
        assert!(is_image("logo.PNG"));
        assert!(is_image("loop.gif"));
        assert!(is_image("shot.webp"));
        assert!(!is_image("report.pdf"));
        assert!(!is_image("notes.txt"));
        assert!(!is_image("archive.zip"));
    }
}
