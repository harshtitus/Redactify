//! Manual region commands (TRD 80): hold the boxes a user drew on a PDF or an
//! image, and render a page for them to draw on.
//!
//! The boxes live in session memory only, keyed by the document's validated
//! path, and are never written to disk. The page image holds original content:
//! it is returned only by `render_page_preview`, and nothing here logs, caches
//! or writes it.

use std::path::{Path, PathBuf};

use tauri::State;

use super::document::Session;
use super::validate_path;
use crate::error::{RedactifyError, Result};
use crate::formats::regions::{self, PagePreview};
use crate::models::Region;

fn resolve(document_id: &str, session: &Session) -> Result<PathBuf> {
    let root = session
        .allowed_root
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    validate_path(document_id, root.as_deref())
}

/// Replace the boxes held for a PDF or image. A refusal stores nothing.
#[tauri::command]
pub fn set_manual_regions(
    document_id: String,
    regions: Vec<Region>,
    session: State<'_, Session>,
) -> std::result::Result<usize, crate::error::ErrorPayload> {
    set_manual_regions_impl(&document_id, regions, &session).map_err(Into::into)
}

/// Hold the boxes drawn on a document, replacing any held before (TRD 80).
/// Returns how many are held.
pub fn set_manual_regions_impl(
    document_id: &str,
    boxes: Vec<Region>,
    session: &Session,
) -> Result<usize> {
    let path = resolve(document_id, session)?;
    let kind = regions::kind_of(&path)?;
    regions::validate(&boxes, regions::page_count(&path, kind)?)?;
    let count = boxes.len();
    session
        .manual_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .insert(path.to_string_lossy().to_string(), boxes);
    Ok(count)
}

/// Empty the boxes held for a document.
#[tauri::command]
pub fn clear_manual_regions(
    document_id: String,
    session: State<'_, Session>,
) -> std::result::Result<(), crate::error::ErrorPayload> {
    clear_manual_regions_impl(&document_id, &session).map_err(Into::into)
}

/// Forget the boxes held for a document.
pub fn clear_manual_regions_impl(document_id: &str, session: &Session) -> Result<()> {
    let path = resolve(document_id, session)?;
    session
        .manual_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .remove(path.to_string_lossy().as_ref());
    Ok(())
}

/// One page as a PNG for the user to draw on. `async` because a PDF page is
/// rendered.
#[tauri::command(async)]
pub fn render_page_preview(
    document_id: String,
    page: u32,
    max_width_px: u32,
    session: State<'_, Session>,
) -> std::result::Result<PagePreview, crate::error::ErrorPayload> {
    render_page_preview_impl(&document_id, page, max_width_px, &session).map_err(Into::into)
}

/// Render one page as a PNG for the user to draw on (TRD 80.3).
pub fn render_page_preview_impl(
    document_id: &str,
    page: u32,
    max_width_px: u32,
    session: &Session,
) -> Result<PagePreview> {
    regions::render_preview(&resolve(document_id, session)?, page, max_width_px)
}

/// The boxes held for `path`, for `apply_redactions`.
pub fn regions_for(path: &Path, session: &Session) -> Result<Vec<Region>> {
    Ok(session
        .manual_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .get(path.to_string_lossy().as_ref())
        .cloned()
        .unwrap_or_default())
}

/// Forget every held box (a document opened or closed).
pub fn clear_all(session: &Session) -> Result<()> {
    session
        .manual_regions
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clear();
    Ok(())
}
