//! Image transforms on file downloads.

use crate::harness::{Server, USER_PASSWORD};

const LISA: &str = "lisa@springfield.k12.us";
const AVATAR: &str = "/api/files/users/lisasimpson00/avatar";

/// A real PNG, so the decoder has something to decode.
///
/// Generated rather than committed: a binary fixture in the tree is a file
/// nobody can read in a diff, and the gradient makes a resize visibly wrong if
/// it ever picks the wrong axis.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut image = image::RgbImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = image::Rgb([
            (x * 255 / width.max(1)) as u8,
            (y * 255 / height.max(1)) as u8,
            128,
        ]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Read back what the server actually served.
fn dimensions(bytes: &[u8]) -> (u32, u32) {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .into_dimensions()
        .unwrap()
}

fn format_of(bytes: &[u8]) -> image::ImageFormat {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .format()
        .unwrap()
}

async fn with_avatar(s: &Server) -> crate::harness::Client {
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, record) = lisa.upload(AVATAR, "portrait.png", png(400, 200)).await;
    assert_eq!(status, 200, "{record}");
    lisa
}

#[tokio::test]
async fn a_width_scales_and_keeps_the_aspect_ratio() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    let (status, bytes, _) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(status, 200);
    assert_eq!(dimensions(&bytes), (100, 50));
}

#[tokio::test]
async fn a_height_alone_works_the_same_way() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    let (status, bytes, _) = lisa.download(&format!("{AVATAR}?h=50")).await;
    assert_eq!(status, 200);
    assert_eq!(dimensions(&bytes), (100, 50));
}

#[tokio::test]
async fn cover_fills_the_box_and_contain_fits_inside_it() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    // The source is 400x200, so a square box has to crop to be filled.
    let (_, covered, _) = lisa
        .download(&format!("{AVATAR}?w=100&h=100&fit=cover"))
        .await;
    assert_eq!(dimensions(&covered), (100, 100));

    // Contain never crops, so the result is as wide as it can be.
    let (_, contained, _) = lisa
        .download(&format!("{AVATAR}?w=100&h=100&fit=contain"))
        .await;
    assert_eq!(dimensions(&contained), (100, 50));
}

#[tokio::test]
async fn nothing_is_upscaled() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    // Asking for more than the source has adds no detail, only bytes.
    let (status, bytes, _) = lisa.download(&format!("{AVATAR}?w=2000")).await;
    assert_eq!(status, 200);
    assert_eq!(dimensions(&bytes), (400, 200));
}

#[tokio::test]
async fn a_format_conversion_changes_the_bytes_and_the_type() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    for (asked, expected, mime) in [
        ("jpeg", image::ImageFormat::Jpeg, "image/jpeg"),
        ("webp", image::ImageFormat::WebP, "image/webp"),
        ("png", image::ImageFormat::Png, "image/png"),
    ] {
        let (status, bytes, headers) = lisa
            .download(&format!("{AVATAR}?w=100&format={asked}"))
            .await;
        assert_eq!(status, 200, "format={asked}");
        assert_eq!(format_of(&bytes), expected, "format={asked}");
        assert_eq!(
            headers.get("content-type").unwrap().to_str().unwrap(),
            mime,
            "format={asked}"
        );
    }
}

#[tokio::test]
async fn a_smaller_image_is_smaller_on_the_wire() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let original = png(1200, 900);
    lisa.upload(AVATAR, "big.png", original.clone()).await;

    // The whole point: fewer bytes reach the browser.
    let (_, thumbnail, _) = lisa.download(&format!("{AVATAR}?w=120&format=jpeg")).await;
    assert!(
        thumbnail.len() * 4 < original.len(),
        "a 120px thumbnail ({} bytes) should be far smaller than a 1200px source ({} bytes)",
        thumbnail.len(),
        original.len()
    );
}

#[tokio::test]
async fn the_original_is_served_untouched_when_nothing_is_asked_for() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let original = png(40, 30);
    lisa.upload(AVATAR, "small.png", original.clone()).await;

    let (status, bytes, _) = lisa.download(AVATAR).await;
    assert_eq!(status, 200);
    assert_eq!(
        bytes, original,
        "the untransformed path re-encoded the file"
    );
}

#[tokio::test]
async fn a_repeated_transform_is_served_from_cache() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    let (_, first, headers) = lisa.download(&format!("{AVATAR}?w=100")).await;
    let etag = headers.get("etag").unwrap().to_str().unwrap().to_string();

    let (_, second, again) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(first, second, "the cache returned different bytes");
    assert_eq!(etag, again.get("etag").unwrap().to_str().unwrap());
}

#[tokio::test]
async fn replacing_the_file_replaces_the_derivative() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    lisa.upload(AVATAR, "portrait.png", png(400, 200)).await;
    let (_, before, before_headers) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(dimensions(&before), (100, 50));

    // A cache keyed only on the transform would serve the old image here,
    // which looks exactly like the upload having failed.
    lisa.upload(AVATAR, "portrait.png", png(200, 200)).await;
    let (_, after, after_headers) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(dimensions(&after), (100, 100), "stale derivative served");
    assert_ne!(
        before_headers.get("etag").unwrap(),
        after_headers.get("etag").unwrap(),
        "the ETag did not change with the file"
    );
}

#[tokio::test]
async fn a_known_etag_answers_304_without_a_body() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    let (_, _, headers) = lisa.download(&format!("{AVATAR}?w=100")).await;
    let etag = headers.get("etag").unwrap().to_str().unwrap().to_string();

    let (status, bytes, _) = lisa
        .download_if_none_match(&format!("{AVATAR}?w=100"), &etag)
        .await;
    assert_eq!(status, 304);
    assert!(bytes.is_empty(), "a 304 carried a body");

    // The same applies to the original, which is the common case for a page
    // that reloads.
    let (_, _, headers) = lisa.download(AVATAR).await;
    let etag = headers.get("etag").unwrap().to_str().unwrap().to_string();
    let (status, _, _) = lisa.download_if_none_match(AVATAR, &etag).await;
    assert_eq!(status, 304);
}

#[tokio::test]
async fn a_transform_cannot_reach_a_file_the_plain_url_could_not() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;
    let _ = lisa;

    // `users.view` requires a signed-in caller, and a query string does not
    // change that.
    let anon = s.anon();
    let (status, _, _) = anon.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(status, 404);

    let (status, _, _) = anon.download(AVATAR).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn an_absurd_transform_is_refused() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = with_avatar(&s).await;

    // Without a ceiling this turns a small upload into gigabytes of work.
    let (status, _, _) = lisa.download(&format!("{AVATAR}?w=40000")).await;
    assert_eq!(status, 400);

    let (status, _, _) = lisa.download(&format!("{AVATAR}?fit=squish&w=10")).await;
    assert_eq!(status, 400);

    let (status, _, _) = lisa.download(&format!("{AVATAR}?format=tiff")).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn resizing_something_that_is_not_an_image_says_so() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    lisa.upload(AVATAR, "notes.txt", b"not an image".to_vec())
        .await;

    // Quietly returning the text file would look like the resize worked.
    let (status, _, _) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(status, 400);

    // Without a transform it is still an ordinary file.
    let (status, bytes, _) = lisa.download(AVATAR).await;
    assert_eq!(status, 200);
    assert_eq!(bytes, b"not an image");
}

#[tokio::test]
async fn a_file_that_claims_to_be_an_image_but_is_not_fails_cleanly() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    lisa.upload(AVATAR, "lies.png", b"\x89PNG\r\n\x1a\nrubbish".to_vec())
        .await;

    let (status, _, _) = lisa.download(&format!("{AVATAR}?w=100")).await;
    assert_eq!(status, 400, "a corrupt image should not be a 500");
}
