//! Fitting a replacement tag into the width of the value it replaced.
//!
//! A labelled tag is usually wider than the value it replaces: `Proposal`
//! becomes `[REDACTED-NOUN-0001]`, roughly three and a third times as wide.
//! Written into the value's own run, the tag makes the paragraph re-wrap, and
//! in a document with a fixed geometry that grows the page count: `test.docx`
//! went from 21 pages to 22 and pushed its deadline paragraph off page 1.
//!
//! The fix is to give the tag its own run whose font size is scaled so the tag
//! is no wider than the value. Only the RATIO of the two widths matters, and
//! both strings are drawn in the same font at the same size, so one
//! advance-width table serves both.
//!
//! The table is the Times New Roman one the PDF engine already carries
//! ([`super::pdf::TIMES_ROMAN_WIDTHS`], in 1/1000 em). It is reused rather than
//! re-derived so no dependency is added and no installed font is consulted: a
//! test must not depend on the fonts a machine happens to have. The width is
//! only ever used as a ratio, so the exact face does not change the decision --
//! only the number of half-points the tag is written at.

use super::pdf::TIMES_ROMAN_WIDTHS;

/// The advance width used for a character outside the table (codes 32..=126).
///
/// Every non-ASCII character is treated as this wide. The alternative -- a
/// missing-glyph width of zero -- would make a tag of non-ASCII characters look
/// free and leave it at the run's own size, which is the defect this module
/// exists to fix.
const DEFAULT_ADVANCE: u32 = 500;

/// The lowest fraction of its run's size a tag may be written at.
///
/// Expressed as a fraction of the run's own size, like the PDF engine's
/// `scale.clamp(0.05, 1.0)` (TRD section 29.1): a 36 pt title writes a tag no
/// smaller than 9 pt, so the tag stays legible instead of vanishing.
const MIN_SCALE: f32 = 0.25;

/// The absolute minimum tag size, in half-points, regardless of the run's own size.
///
/// Prevents tags from being written at unreadably small sizes. A 9 pt floor
/// (`sz=18`) keeps the page count at 21 with the deadline on page 1 (assessed
/// against `test.docx`), as measured in LibreOffice and per the assessment
/// `redactify_25102026_assessment_prompt.md` §2.3.
const MIN_TAG_HALF_POINTS: u32 = 18;

/// The advance width of `text`, in 1/1000 em.
pub(crate) fn advance_width(text: &str) -> u32 {
    text.chars()
        .map(|character| {
            let code = character as u32;
            if (32..=126).contains(&code) {
                u32::from(TIMES_ROMAN_WIDTHS[(code - 32) as usize])
            } else {
                DEFAULT_ADVANCE
            }
        })
        .sum()
}

/// The factor a run's own font size is multiplied by so that `tag` is no wider
/// than `value`.
///
/// Never more than 1.0 -- a tag is never enlarged -- and never less than
/// [`MIN_SCALE`]. A value wider than its tag yields 1.0, i.e. no fitting.
pub(crate) fn fit_scale(value: &str, tag: &str) -> f32 {
    let tag_width = advance_width(tag);
    if tag_width == 0 {
        return 1.0;
    }
    (advance_width(value) as f32 / tag_width as f32).clamp(MIN_SCALE, 1.0)
}

/// The size, in half-points, a run of `source_half_points` writes `tag` at so
/// the tag is no wider than `value`; `None` when no fitting is needed.
///
/// `w:sz` is an integer in half-points, so the scaled size is rounded to
/// nearest and then clamped to the run's own size: a tag is never written
/// larger than the text it replaces. A scaled size that rounds back up to the
/// run's own size is not a fit, so it yields `None` and the caller leaves the
/// run alone.
pub fn fitted_half_points(source_half_points: u32, value: &str, tag: &str) -> Option<u32> {
    if source_half_points == 0 {
        return None;
    }
    let scale = fit_scale(value, tag);
    if scale >= 1.0 {
        return None;
    }
    let scaled = (source_half_points as f32 * scale).round() as u32;
    let fitted = scaled.clamp(1, source_half_points);
    let fitted = fitted.max(MIN_TAG_HALF_POINTS.min(source_half_points));
    if fitted >= source_half_points {
        None
    } else {
        Some(fitted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ratio is size-independent: it is a property of the two strings, not
    /// of the size they are drawn at, so scaling a value and its tag by the
    /// same factor leaves the ratio alone.
    #[test]
    fn the_ratio_is_size_independent() {
        let one = fit_scale("Proposal", "[REDACTED-NOUN-0001]");
        let ten = fit_scale(&"Proposal".repeat(10), &"[REDACTED-NOUN-0001]".repeat(10));
        assert!(
            (one - ten).abs() < 1e-6,
            "a longer pair of strings with the same ratio must fit the same: {one} vs {ten}"
        );
        // And the ratio is exactly the width ratio, so the fitted tag is no
        // wider than the value it replaces.
        let value_width = advance_width("Proposal") as f32;
        let tag_width = advance_width("[REDACTED-NOUN-0001]") as f32;
        assert!((one - value_width / tag_width).abs() < 1e-6);
        assert!(tag_width * one <= value_width + 1e-3);
    }

    /// A tag already narrower than its value is not fitted: there is nothing to
    /// gain, and shrinking a short tag would make it harder to read.
    #[test]
    fn a_tag_narrower_than_its_value_means_no_fit() {
        assert_eq!(fit_scale("a very long value", "[X]"), 1.0);
        assert_eq!(fitted_half_points(72, "a very long value", "[X]"), None);
    }

    /// The floor binds: a tag far wider than its value is written at
    /// [`MIN_SCALE`] of the run's size, never smaller.
    #[test]
    fn the_floor_binds() {
        let scale = fit_scale("i", "[REDACTED-SOMETHING-VERY-LONG-0001]");
        assert_eq!(
            scale, MIN_SCALE,
            "a tiny value must not shrink the tag past the floor"
        );
        assert_eq!(
            fitted_half_points(72, "i", "[REDACTED-SOMETHING-VERY-LONG-0001]"),
            Some(18)
        );
    }

    /// An absolute floor on tag size prevents tags from being written at
    /// unreadably small absolute heights. A 12 pt body run (24 half-points)
    /// with a tag three times wider than its value would otherwise be fitted
    /// at 6 or 7 half-points; with the floor it is written at 18 half-points
    /// (9 pt). Runs at or below the floor size are left unfitted (None).
    #[test]
    fn the_absolute_floor_binds() {
        // A body-scale run with a wide tag: currently 6–7 hp, floored to 18 hp.
        assert_eq!(
            fitted_half_points(24, "proposal", "[REDACTED-NOUN-0001]"),
            Some(18),
            "a 12 pt body run must not yield a tag smaller than the floor"
        );
        // A Total-scale run with a wide tag: currently 6 hp (below MIN_SCALE clamps to 0.25 → 6), floored to 18 hp.
        assert_eq!(
            fitted_half_points(24, "Total", "[REDACTED-NOUN-0003]"),
            Some(18),
            "a 12 pt body run must not yield a tag smaller than the floor"
        );
        // Runs at or below the floor size are left unfitted.
        assert_eq!(
            fitted_half_points(18, "Proposal", "[REDACTED-NOUN-0001]"),
            None,
            "a run at the floor size must not be fitted smaller"
        );
    }

    /// The ceiling binds: a tag only just wider than its value is written at
    /// very nearly the run's own size, and never larger.
    #[test]
    fn the_ceiling_binds() {
        let scale = fit_scale("proposal", "proposa1");
        assert!(
            scale < 1.0 && scale > 0.9,
            "expected a near-1.0 scale, got {scale}"
        );
        let fitted = fitted_half_points(72, "proposal", "proposa1").expect("a fit");
        assert!(
            fitted < 72 && fitted > 64,
            "expected a size just below 72, got {fitted}"
        );
    }

    /// A size that rounds back up to the run's own size is not a fit: the run
    /// must be left exactly as it was rather than split for no gain.
    #[test]
    fn a_fit_that_rounds_to_the_same_size_is_no_fit() {
        assert_eq!(fitted_half_points(2, "proposal", "proposa1"), None);
        assert_eq!(fitted_half_points(0, "proposal", "proposa1"), None);
    }

    /// The fitted size is never larger than the run's own, whatever the inputs.
    #[test]
    fn the_fitted_size_is_never_larger_than_the_run() {
        for source in [1u32, 2, 20, 22, 28, 72, 1000] {
            for (value, tag) in [
                ("Proposal", "[REDACTED-NOUN-0001]"),
                ("a", "[REDACTED-NOUN-0001]"),
                ("proposal", "proposa1"),
                ("Total", "[REDACTED-NOUN-0002]"),
            ] {
                if let Some(fitted) = fitted_half_points(source, value, tag) {
                    assert!(fitted <= source, "{fitted} must not exceed {source}");
                    assert!(fitted >= 1, "a size of zero half-points is not a size");
                }
            }
        }
    }

    /// A non-ASCII value or tag must not panic, and must be measured as
    /// something rather than nothing.
    #[test]
    fn a_non_ascii_string_does_not_panic() {
        assert!(advance_width("na\u{ef}ve \u{2014} \u{2713}") > 0);
        assert!(advance_width("") == 0);
        let scale = fit_scale("na\u{ef}ve", "[\u{2014}\u{2713}-0001]");
        assert!(
            (MIN_SCALE..=1.0).contains(&scale),
            "scale out of range: {scale}"
        );
        let _ = fitted_half_points(24, "na\u{ef}ve", "[\u{2014}\u{2713}-0001]");
    }

    /// The table's own numbers are the Times New Roman ones the PDF engine
    /// carries, so a change to either table is caught here.
    #[test]
    fn the_table_is_the_shared_times_roman_one() {
        assert_eq!(advance_width(" "), 250);
        assert_eq!(advance_width("M"), 889);
        assert_eq!(advance_width("i"), 278);
        assert_eq!(advance_width("MM"), 2 * advance_width("M"));
    }

    /// The worked example from the defect: the 36 pt cover title's value
    /// (`Proposal`) against the tag it becomes.
    #[test]
    fn the_cover_title_fits_at_22_half_points() {
        assert_eq!(
            fitted_half_points(72, "Proposal", "[REDACTED-NOUN-0001]"),
            Some(22),
            "the hand-built variant that held 21 pages used w:sz=22"
        );
    }
}
