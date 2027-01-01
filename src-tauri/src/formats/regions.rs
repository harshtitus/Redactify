//! Manual region redaction (TRD 80): validation, geometry, the page preview and
//! the check of a written output.
//!
//! A region is the rectangle the user drew on a page, as fractions of the page
//! as displayed (origin top left). This module is the only place that turns
//! those fractions into anything else, so the removal code in the PDF and image
//! adapters and the check of the output agree on where a region is.
//!
//! The PDF preview and the PDF output check use PDFium, the library the
//! rehydration path already bundles. If it is missing the preview fails, and
//! the output check reports that it could not run; it never reports a pass.

use crate::error::{RedactifyError, Result};
use crate::models::Region;
use lopdf::dictionary;
use serde::Serialize;
use std::io::Cursor;
use std::path::Path;

/// The most regions held for one document.
pub const MAX_REGIONS: usize = 500;
/// The preview width bounds, in pixels.
pub const MIN_PREVIEW_WIDTH: u32 = 200;
/// The widest page preview that may be asked for, in pixels.
pub const MAX_PREVIEW_WIDTH: u32 = 2000;
/// Tolerance for a region that touches the page edge.
const TOLERANCE: f64 = 1e-6;
/// A pixel at or below this in every channel counts as painted black. A JPEG
/// re-encode of a black block is not exactly zero.
const BLACK: u8 = 24;

/// What kind of page-based document a path holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Image,
}

/// One rendered page, for the user to draw on.
///
/// The image holds the page's original content. It is returned only for an
/// explicit command and is never logged, cached or written by the backend.
#[derive(Debug, Clone, Serialize)]
pub struct PagePreview {
    pub page: u32,
    pub page_count: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub png_base64: String,
}

fn refuse(message: impl Into<String>) -> RedactifyError {
    RedactifyError::InvalidRule(message.into())
}

/// PDF or image, decided by content (not by file name). Anything else is
/// refused with `UnsupportedFileType`.
pub fn kind_of(path: &Path) -> Result<Kind> {
    use std::io::Read;
    let mut head = [0u8; 1024];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .map_err(|_| RedactifyError::InvalidDocument)?;
    let head = &head[..read];
    if head.windows(5).any(|window| window == b"%PDF-") {
        return Ok(Kind::Pdf);
    }
    if image::guess_format(head).is_ok() {
        return Ok(Kind::Image);
    }
    Err(RedactifyError::UnsupportedFileType)
}

/// The number of pages: 1 for an image.
pub fn page_count(path: &Path, kind: Kind) -> Result<u32> {
    match kind {
        Kind::Image => Ok(1),
        Kind::Pdf => {
            let document =
                lopdf::Document::load(path).map_err(|_| RedactifyError::CorruptedDocument)?;
            Ok(document.get_pages().len() as u32)
        }
    }
}

/// Check every region against the rules in the draft TRD amendment, 2.2.
/// Nothing is stored by this function; a caller stores only after it returns Ok.
pub fn validate(regions: &[Region], page_count: u32) -> Result<()> {
    if regions.len() > MAX_REGIONS {
        return Err(refuse(format!(
            "At most {MAX_REGIONS} boxes can be held for one document."
        )));
    }
    for region in regions {
        let numbers = [region.x, region.y, region.width, region.height];
        if numbers.iter().any(|value| !value.is_finite()) {
            return Err(refuse("A box has a position or size that is not a number."));
        }
        if region.page == 0 || region.page > page_count {
            return Err(refuse(format!(
                "A box names page {}, but the document has pages 1 to {page_count}.",
                region.page
            )));
        }
        if region.x < 0.0 || region.y < 0.0 {
            return Err(refuse("A box starts outside the page."));
        }
        if region.width <= 0.0 || region.height <= 0.0 {
            return Err(refuse("A box has no area."));
        }
        if region.x + region.width > 1.0 + TOLERANCE || region.y + region.height > 1.0 + TOLERANCE {
            return Err(refuse("A box extends past the edge of the page."));
        }
    }
    Ok(())
}

/// A displayed-page point (fractions, origin top left) in the page's unrotated
/// user space, for a page whose `/Rotate` is `rotate` and whose box is
/// `page_box` = `[left, bottom, right, top]`.
pub fn display_to_user(rotate: i32, page_box: [f32; 4], fx: f64, fy: f64) -> (f64, f64) {
    let [left, bottom, right, top] = page_box.map(f64::from);
    let (width, height) = (right - left, top - bottom);
    match rotate.rem_euclid(360) {
        90 => (left + fy * width, bottom + fx * height),
        180 => (right - fx * width, bottom + fy * height),
        270 => (right - fy * width, top - fx * height),
        _ => (left + fx * width, top - fy * height),
    }
}

/// A region as `[left, bottom, right, top]` in the page's unrotated user space.
pub fn user_rect(rotate: i32, page_box: [f32; 4], region: &Region) -> [f32; 4] {
    let (x0, y0) = display_to_user(rotate, page_box, region.x, region.y);
    let (x1, y1) = display_to_user(
        rotate,
        page_box,
        region.x + region.width,
        region.y + region.height,
    );
    [
        x0.min(x1) as f32,
        y0.min(y1) as f32,
        x0.max(x1) as f32,
        y0.max(y1) as f32,
    ]
}

/// The pixels a region covers in a `width` x `height` image, as
/// `(x0, y0, x1, y1)` with the end exclusive. Rounded outward, so the painted
/// area is never smaller than the box the user drew.
pub fn pixel_rect(region: &Region, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let edge = |fraction: f64, size: u32, up: bool| -> u32 {
        let value = fraction * f64::from(size);
        let rounded = if up {
            (value - 1e-6).ceil()
        } else {
            (value + 1e-6).floor()
        };
        rounded.clamp(0.0, f64::from(size)) as u32
    };
    (
        edge(region.x, width, false),
        edge(region.y, height, false),
        edge(region.x + region.width, width, true),
        edge(region.y + region.height, height, true),
    )
}

fn encode_png(image: image::RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|_| RedactifyError::IoError)?;
    Ok(bytes)
}

/// Render one page as a PNG no wider than `max_width_px` (clamped to 200..=2000).
/// An image is scaled down only; a PDF page is drawn at exactly that width.
pub fn render_preview(path: &Path, page: u32, max_width_px: u32) -> Result<PagePreview> {
    let kind = kind_of(path)?;
    let count = page_count(path, kind)?;
    if page == 0 || page > count {
        return Err(refuse(format!(
            "Page {page} is outside the document (pages 1 to {count})."
        )));
    }
    let target = max_width_px.clamp(MIN_PREVIEW_WIDTH, MAX_PREVIEW_WIDTH);
    let rendered = match kind {
        Kind::Image => {
            let (width, height) = image::ImageReader::open(path)
                .map_err(|_| RedactifyError::InvalidDocument)?
                .with_guessed_format()
                .map_err(|_| RedactifyError::CorruptedDocument)?
                .into_dimensions()
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            if !super::image::within_pixel_limit(width, height) {
                return Err(RedactifyError::ResourceLimitExceeded);
            }
            let decoded = image::open(path)
                .map_err(|_| RedactifyError::CorruptedDocument)?
                .to_rgba8();
            if width <= target {
                decoded
            } else {
                let scaled_height = ((f64::from(height) * f64::from(target)) / f64::from(width))
                    .round()
                    .max(1.0) as u32;
                image::imageops::resize(
                    &decoded,
                    target,
                    scaled_height,
                    image::imageops::FilterType::Triangle,
                )
            }
        }
        Kind::Pdf => render_pdf_page(path, page - 1, target)?,
    };
    let (width_px, height_px) = rendered.dimensions();
    use base64::Engine;
    Ok(PagePreview {
        page,
        page_count: count,
        width_px,
        height_px,
        png_base64: base64::engine::general_purpose::STANDARD.encode(encode_png(rendered)?),
    })
}

fn render_pdf_page(path: &Path, index: u32, width: u32) -> Result<image::RgbaImage> {
    use pdfium_render::prelude::PdfRenderConfig;
    let pdfium = super::pdf_rehydrate::library()?;
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    let page = document
        .pages()
        .get(index as i32)
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    let bitmap = page
        .render_with_config(&PdfRenderConfig::new().set_target_width(width as i32))
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
    image::RgbaImage::from_raw(w, h, bitmap.as_rgba_bytes())
        .ok_or(RedactifyError::CorruptedDocument)
}

/// What the check of a written output found.
#[derive(Debug, Default)]
pub struct RegionCheck {
    /// 1-based indexes (in the order the regions were given) of regions that
    /// still hold content.
    pub failed: Vec<usize>,
    /// Set when the check could not run (for example PDFium is missing). A
    /// check that did not run is never a pass.
    pub unchecked: Option<String>,
}

fn inset(x0: u32, y0: u32, x1: u32, y1: u32) -> (u32, u32, u32, u32) {
    // Stay two pixels inside the box: antialiasing and JPEG ringing live on
    // its border. A box too small to inset is checked whole.
    if x1 > x0 + 4 && y1 > y0 + 4 {
        (x0 + 2, y0 + 2, x1 - 2, y1 - 2)
    } else {
        (x0, y0, x1, y1)
    }
}

fn all_dark(pixels: &image::RgbaImage, rect: (u32, u32, u32, u32)) -> bool {
    let (x0, y0, x1, y1) = rect;
    (y0..y1.min(pixels.height())).all(|y| {
        (x0..x1.min(pixels.width())).all(|x| {
            let p = pixels.get_pixel(x, y).0;
            p[0] <= BLACK && p[1] <= BLACK && p[2] <= BLACK
        })
    })
}

/// Pixels per inch a boxed page is redrawn at (D-181).
const RASTER_DPI: f32 = 200.0;
/// The longest side a boxed page is redrawn at, so a huge page box cannot ask
/// for an unbounded bitmap.
const MAX_RASTER_SIDE: i32 = 6000;

/// F31 (D-181): replace every page of the written PDF at `output` that carries
/// a drawn box with a picture of that page, as PDFium draws it.
///
/// The removal clears text and page-level images under a box, but vector
/// drawings, inline images and images inside forms stay in the content under
/// the black rectangle. A picture of the page holds only what is visible, so
/// nothing under a box survives. The page's text, annotations and old content
/// are dropped and every object nothing refers to any more is removed.
/// Fails closed: without PDFium the job fails rather than ship the page.
pub fn rasterise_pdf_pages(output: &Path, regions: &[Region]) -> Result<()> {
    use pdfium_render::prelude::PdfRenderConfig;
    let mut pages: Vec<u32> = regions.iter().map(|region| region.page).collect();
    pages.sort_unstable();
    pages.dedup();
    if pages.is_empty() {
        return Ok(());
    }
    let pdfium = super::pdf_rehydrate::library()?;
    let mut drawn = Vec::new();
    {
        let document = pdfium
            .load_pdf_from_file(output, None)
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        for &number in &pages {
            let page = document
                .pages()
                .get(number as i32 - 1)
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            let (width, height) = (page.width().value, page.height().value);
            let longest = (width.max(height) * RASTER_DPI / 72.0).round() as i32;
            let longest = longest.clamp(1, MAX_RASTER_SIDE);
            let bitmap = page
                .render_with_config(
                    &PdfRenderConfig::new()
                        .set_target_width(longest)
                        .set_maximum_height(longest)
                        .set_maximum_width(longest),
                )
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
            let rgba = image::RgbaImage::from_raw(w, h, bitmap.as_rgba_bytes())
                .ok_or(RedactifyError::CorruptedDocument)?;
            // Points per pixel: the page keeps its displayed size.
            let scale = width.max(height) / w.max(h) as f32;
            let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
            drawn.push((number, rgb, w as f32 * scale, h as f32 * scale));
        }
    }

    let mut document =
        lopdf::Document::load(output).map_err(|_| RedactifyError::CorruptedDocument)?;
    let ids = document.get_pages();
    for (number, rgb, width, height) in drawn {
        let page_id = *ids.get(&number).ok_or(RedactifyError::CorruptedDocument)?;
        let (w, h) = rgb.dimensions();
        let mut picture = lopdf::Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image",
                "Width" => i64::from(w), "Height" => i64::from(h),
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
            },
            rgb.into_raw(),
        );
        picture
            .compress()
            .map_err(|_| RedactifyError::CorruptedDocument)?;
        let picture = document.add_object(picture);
        let content = document.add_object(lopdf::Stream::new(
            dictionary! {},
            format!("q {width} 0 0 {height} 0 0 cm /Im0 Do Q").into_bytes(),
        ));
        let Ok(lopdf::Object::Dictionary(page)) = document.get_object_mut(page_id) else {
            return Err(RedactifyError::CorruptedDocument);
        };
        for key in [
            b"CropBox".as_slice(),
            b"BleedBox",
            b"TrimBox",
            b"ArtBox",
            b"Rotate",
            b"Annots",
            b"Group",
            b"Thumb",
            b"PieceInfo",
            b"B",
            b"StructParents",
        ] {
            page.remove(key);
        }
        page.set(
            "MediaBox",
            vec![
                0.into(),
                0.into(),
                lopdf::Object::Real(width),
                lopdf::Object::Real(height),
            ],
        );
        page.set("Contents", lopdf::Object::Reference(content));
        page.set(
            "Resources",
            dictionary! { "XObject" => dictionary! { "Im0" => picture } },
        );
    }
    document.prune_objects();
    document
        .save(output)
        .map_err(|_| RedactifyError::CorruptedDocument)?;
    Ok(())
}

/// Run [`check_output`] and record its result in `report`: a box that still
/// holds content fails the report. Shared by the job and "Verify Redaction"
/// (F34), so re-verifying cannot drop the check.
pub fn add_output_check(
    report: &mut crate::models::VerificationReport,
    output: &Path,
    regions: &[Region],
) -> Result<()> {
    if regions.is_empty() {
        return Ok(());
    }
    let check = check_output(output, regions)?;
    if !check.failed.is_empty() {
        report.passed = false;
        report.warnings.push(crate::models::VerificationWarning::general(format!(
            "{} drawn box(es) still hold content in the output (box numbers {:?}); the document is not marked as verified.",
            check.failed.len(),
            check.failed
        )));
    }
    if let Some(reason) = check.unchecked {
        report
            .warnings
            .push(crate::models::VerificationWarning::notice(format!(
                "The drawn boxes could not be checked in the output: {reason}."
            )));
    }
    Ok(())
}

/// Read the written output again and confirm every region is clear: for an
/// image, every pixel inside it is black; for a PDF, the page is drawn black
/// there and no text is left under it. Counts only, never content.
pub fn check_output(output: &Path, regions: &[Region]) -> Result<RegionCheck> {
    let mut result = RegionCheck::default();
    match kind_of(output)? {
        Kind::Image => {
            let pixels = image::open(output)
                .map_err(|_| RedactifyError::CorruptedDocument)?
                .to_rgba8();
            for (index, region) in regions.iter().enumerate() {
                let rect = pixel_rect(region, pixels.width(), pixels.height());
                if !all_dark(&pixels, inset(rect.0, rect.1, rect.2, rect.3)) {
                    result.failed.push(index + 1);
                }
            }
        }
        Kind::Pdf => {
            use pdfium_render::prelude::{PdfRect, PdfRenderConfig};
            let Ok(pdfium) = super::pdf_rehydrate::library() else {
                result.unchecked = Some("the PDFium library was not found".to_string());
                return Ok(result);
            };
            let document = pdfium
                .load_pdf_from_file(output, None)
                .map_err(|_| RedactifyError::CorruptedDocument)?;
            for (index, region) in regions.iter().enumerate() {
                let page = document
                    .pages()
                    .get(region.page as i32 - 1)
                    .map_err(|_| RedactifyError::CorruptedDocument)?;
                let bitmap = page
                    .render_with_config(&PdfRenderConfig::new().set_target_width(1000))
                    .map_err(|_| RedactifyError::CorruptedDocument)?;
                let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
                let pixels = image::RgbaImage::from_raw(w, h, bitmap.as_rgba_bytes())
                    .ok_or(RedactifyError::CorruptedDocument)?;
                let rect = pixel_rect(region, w, h);
                let mut clear = all_dark(&pixels, inset(rect.0, rect.1, rect.2, rect.3));

                // F44: the displayed box, as the preview and the removal use:
                // the crop box clipped to the media box.
                let boundaries = page.boundaries();
                let media = boundaries
                    .media()
                    .map_err(|_| RedactifyError::CorruptedDocument)?
                    .bounds;
                let crop = boundaries.crop().map(|crop| crop.bounds).unwrap_or(media);
                let edges = |r: PdfRect| {
                    let (l, b, rr, t) = (
                        r.left().value,
                        r.bottom().value,
                        r.right().value,
                        r.top().value,
                    );
                    [l.min(rr), b.min(t), l.max(rr), b.max(t)]
                };
                let (m, c) = (edges(media), edges(crop));
                let clipped = [
                    c[0].max(m[0]),
                    c[1].max(m[1]),
                    c[2].min(m[2]),
                    c[3].min(m[3]),
                ];
                let page_box = if clipped[0] < clipped[2] && clipped[1] < clipped[3] {
                    clipped
                } else {
                    m
                };
                let rotate = page.rotation().map(|r| r.as_degrees() as i32).unwrap_or(0);
                let [l, b, r, t] = user_rect(rotate, page_box, region);
                let text = page.text().map_err(|_| RedactifyError::CorruptedDocument)?;
                if text
                    .inside_rect(PdfRect::new_from_values(b, l, t, r))
                    .chars()
                    .any(|c| !c.is_whitespace())
                {
                    clear = false;
                }
                if !clear {
                    result.failed.push(index + 1);
                }
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(x: f64, y: f64, width: f64, height: f64) -> Region {
        Region {
            page: 1,
            x,
            y,
            width,
            height,
        }
    }

    const LETTER: [f32; 4] = [0.0, 0.0, 600.0, 800.0];

    #[test]
    fn an_unrotated_page_maps_top_left_to_the_top_left_of_user_space() {
        assert_eq!(display_to_user(0, LETTER, 0.0, 0.0), (0.0, 800.0));
        assert_eq!(display_to_user(0, LETTER, 1.0, 1.0), (600.0, 0.0));
    }

    #[test]
    fn each_rotation_sends_the_displayed_corners_to_the_right_user_corners() {
        // Displayed top left, for a clockwise rotation of the page.
        assert_eq!(display_to_user(90, LETTER, 0.0, 0.0), (0.0, 0.0));
        assert_eq!(display_to_user(180, LETTER, 0.0, 0.0), (600.0, 0.0));
        assert_eq!(display_to_user(270, LETTER, 0.0, 0.0), (600.0, 800.0));
        // Displayed bottom left.
        assert_eq!(display_to_user(90, LETTER, 0.0, 1.0), (600.0, 0.0));
        assert_eq!(display_to_user(270, LETTER, 0.0, 1.0), (0.0, 800.0));
        // A negative or large /Rotate means the same as its remainder.
        assert_eq!(
            display_to_user(-90, LETTER, 0.3, 0.6),
            display_to_user(270, LETTER, 0.3, 0.6)
        );
        assert_eq!(
            display_to_user(450, LETTER, 0.3, 0.6),
            display_to_user(90, LETTER, 0.3, 0.6)
        );
    }

    #[test]
    fn a_user_rect_is_ordered_left_bottom_right_top() {
        let rect = user_rect(90, LETTER, &region(0.1, 0.2, 0.3, 0.4));
        assert!(rect[0] < rect[2] && rect[1] < rect[3], "{rect:?}");
    }

    #[test]
    fn pixel_rect_rounds_outward_and_stays_on_the_image() {
        assert_eq!(
            pixel_rect(&region(0.15, 0.15, 0.30, 0.30), 100, 100),
            (15, 15, 45, 45)
        );
        assert_eq!(pixel_rect(&region(0.0, 0.0, 1.0, 1.0), 7, 9), (0, 0, 7, 9));
        // 0.333 of 10 px is 3.33, so the box covers pixels 0 through 3.
        assert_eq!(
            pixel_rect(&region(0.0, 0.0, 0.333, 0.333), 10, 10),
            (0, 0, 4, 4)
        );
    }

    #[test]
    fn validate_applies_every_rule() {
        assert!(validate(&[region(0.0, 0.0, 1.0, 1.0)], 1).is_ok());
        assert!(
            validate(&[region(0.5, 0.5, 0.5 + 5e-7, 0.5)], 1).is_ok(),
            "tolerance at the edge"
        );
        for bad in [
            region(f64::NAN, 0.0, 0.1, 0.1),
            region(0.0, 0.0, f64::INFINITY, 0.1),
            region(-0.01, 0.0, 0.1, 0.1),
            region(0.0, 0.0, 0.0, 0.1),
            region(0.0, 0.0, 0.1, -0.1),
            region(0.95, 0.0, 0.1, 0.1),
        ] {
            assert!(validate(&[bad], 1).is_err(), "{bad:?}");
        }
        let mut page_zero = region(0.0, 0.0, 0.1, 0.1);
        page_zero.page = 0;
        assert!(validate(&[page_zero], 1).is_err());
        let mut page_two = region(0.0, 0.0, 0.1, 0.1);
        page_two.page = 2;
        assert!(validate(&[page_two], 1).is_err());
        assert!(validate(&[page_two], 2).is_ok());
        assert!(validate(&vec![region(0.0, 0.0, 0.1, 0.1); MAX_REGIONS], 1).is_ok());
        assert!(validate(&vec![region(0.0, 0.0, 0.1, 0.1); MAX_REGIONS + 1], 1).is_err());
    }
}
