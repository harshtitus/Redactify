//! Where the text is in an image: the PP-OCRv6 tiny detector (TRD section 34).
//!
//! `ocrs` ships a detector that shrinks every page to 600 x 800 pixels, so it
//! misses small text on a full page, and a missed word is a value left in the
//! file. This model reads the page at a larger size that keeps its shape. It
//! runs in the same `rten` runtime; `ocrs` still finds the lines and reads them.
//!
//! The numbers come from the model's own `inference.yml` (`DBPostProcess`).

use std::collections::BTreeMap;

use image::imageops::FilterType;
use image::RgbImage;
use rten_imageproc::{min_area_rect, BoundingRect, Point, PointF, RectF, RotatedRect};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};

/// A page's long side is brought down to this, and never enlarged.
const LONG_SIDE: f32 = 1280.0;
/// Unless that would take the short side below this: a strip keeps its height.
const SHORT_SIDE: f32 = 736.0;
/// The longest side the model is run at, which bounds the memory it needs.
const MAX_SIDE: f32 = 4000.0;
/// The model halves its input five times, so each side is a multiple of this.
const STRIDE: u32 = 32;

/// A pixel at least this likely to be text is text.
const PIXEL_THRESHOLD: f32 = 0.2;
/// A region whose mean is below this is noise.
const BOX_THRESHOLD: f32 = 0.4;
/// The model marks a shrunken core of each line; the box grows back by
/// `area * UNCLIP_RATIO / perimeter` on every side.
const UNCLIP_RATIO: f32 = 1.4;

/// A box whose upright version is at most this much thicker is level.
const MAX_LEVEL_GROWTH: f32 = 1.3;

/// Mean and standard deviation per channel, in the model's blue, green, red
/// order.
const NORMALISE: [(f32, f32); 3] = [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)];

/// The size the model sees a `width` x `height` image at.
fn model_size(width: u32, height: u32) -> (u32, u32) {
    let (long, short) = (width.max(height) as f32, width.min(height) as f32);
    let scale = (LONG_SIDE / long)
        .max(SHORT_SIDE / short)
        .min(MAX_SIDE / long)
        .min(1.0);
    let side = |length: u32| ((length as f32 * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// The boxes around the text in `image`, in its own pixels, in no order.
///
/// A box holds a line or part of one, not always a single word.
pub(super) fn detect(model: &rten::Model, image: &RgbImage) -> Option<Vec<RotatedRect>> {
    let (width, height) = model_size(image.width(), image.height());
    let resized;
    let page = if (width, height) == image.dimensions() {
        image
    } else {
        resized = image::imageops::resize(image, width, height, FilterType::Triangle);
        &resized
    };

    // The page sits in the top left corner; what is left over stays black.
    let (across, down) = (
        width.next_multiple_of(STRIDE) as usize,
        height.next_multiple_of(STRIDE) as usize,
    );
    let plane = across * down;
    let mut input = Vec::with_capacity(3 * plane);
    for (mean, deviation) in NORMALISE {
        input.resize(input.len() + plane, -mean / deviation);
    }
    for (x, y, pixel) in page.enumerate_pixels() {
        let at = y as usize * across + x as usize;
        for (channel, (mean, deviation)) in NORMALISE.into_iter().enumerate() {
            let value = f32::from(pixel.0[2 - channel]) / 255.0;
            input[channel * plane + at] = (value - mean) / deviation;
        }
    }
    let input = NdTensor::from_data([1, 3, down, across], input);
    let output: Tensor<f32> = model
        .run_one(input.view().into(), None)
        .ok()?
        .try_into()
        .ok()?;
    if output.shape() != [1, 1, down, across] {
        return None;
    }
    let map = NdTensor::from_data([down, across], output.to_vec());

    let (scale_x, scale_y) = (
        image.width() as f32 / width as f32,
        image.height() as f32 / height as f32,
    );
    let boxes = regions(&map)
        .iter()
        .filter_map(|points| {
            // The points are the middles of pixels: half a pixel is missing on
            // every side.
            let mut core = min_area_rect(points)?;
            core.resize(core.width() + 1.0, core.height() + 1.0);
            if core.width().min(core.height()) < 2.0 || mean_inside(&map, &core) < BOX_THRESHOLD {
                return None;
            }
            let grow = core.area() * UNCLIP_RATIO / (core.width() + core.height());
            let mut found = core;
            found.resize(core.width() + grow, core.height() + grow);
            let corners = found.corners().map(|corner| {
                Point::from_yx((corner.y + 0.5) * scale_y, (corner.x + 0.5) * scale_x)
            });
            let fitted = min_area_rect(&corners)?;
            // A fraction of a degree is noise in the outline, and over a whole line
            // it cuts through the letters: such a box is made upright.
            let upright = RotatedRect::from_rect(fitted.bounding_rect());
            let thickness = |area: &RotatedRect| area.width().min(area.height());
            let level = thickness(&upright) <= thickness(&fitted) * MAX_LEVEL_GROWTH;
            Some(if level { upright } else { fitted })
        })
        .collect();
    Some(boxes)
}

/// Every connected region of text pixels, as the two ends of each of its rows.
///
/// Not `rten_imageproc::find_contours`: it can stop part of the way round a long
/// line, which leaves half the line's height out of its box.
fn regions(map: &NdTensor<f32, 2>) -> Vec<Vec<PointF>> {
    let [down, across] = map.shape();
    let mut open = map.map(|&p| p > PIXEL_THRESHOLD);
    let mut found = Vec::new();
    for start_y in 0..down {
        for start_x in 0..across {
            if !std::mem::take(&mut open[[start_y, start_x]]) {
                continue;
            }
            let mut rows: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
            let mut pending = vec![(start_y, start_x)];
            while let Some((y, x)) = pending.pop() {
                let ends = rows.entry(y).or_insert((x, x));
                *ends = (ends.0.min(x), ends.1.max(x));
                for near_y in y.saturating_sub(1)..=(y + 1).min(down - 1) {
                    for near_x in x.saturating_sub(1)..=(x + 1).min(across - 1) {
                        if std::mem::take(&mut open[[near_y, near_x]]) {
                            pending.push((near_y, near_x));
                        }
                    }
                }
            }
            found.push(
                rows.into_iter()
                    .flat_map(|(y, (left, right))| [(y, left), (y, right)])
                    .map(|(y, x)| Point::from_yx(y as f32, x as f32))
                    .collect(),
            );
        }
    }
    found
}

/// The mean of `map` over the pixels inside `area`.
fn mean_inside(map: &NdTensor<f32, 2>, area: &RotatedRect) -> f32 {
    let bounds: RectF = area.bounding_rect();
    let [down, across] = map.shape();
    let (mut total, mut count) = (0.0, 0u32);
    for y in bounds.top().max(0.0) as usize..=(bounds.bottom().max(0.0) as usize).min(down - 1) {
        for x in
            bounds.left().max(0.0) as usize..=(bounds.right().max(0.0) as usize).min(across - 1)
        {
            if area.contains(Point::from_yx(y as f32, x as f32)) {
                total += map[[y, x]];
                count += 1;
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        total / count as f32
    }
}

#[cfg(test)]
mod tests {
    use super::{model_size, regions};
    use rten_tensor::NdTensor;

    #[test]
    fn a_page_is_brought_down_and_a_small_image_is_left_alone() {
        assert_eq!(model_size(1654, 2339), (905, 1280));
        assert_eq!(model_size(300, 88), (300, 88));
    }

    #[test]
    fn a_strip_keeps_its_height_within_the_memory_limit() {
        assert_eq!(model_size(3960, 80), (3960, 80));
        assert_eq!(model_size(20_000, 1000), (4000, 200));
    }

    #[test]
    fn a_long_line_keeps_its_height_and_touching_corners_stay_together() {
        // A ragged line eight pixels high, and two pixels that meet at a corner.
        let mut map = NdTensor::zeros([20, 400]);
        for x in 5..395 {
            for y in 4 + x % 2..12 - x % 3 {
                map[[y, x]] = 1.0;
            }
        }
        map[[16, 30]] = 1.0;
        map[[17, 31]] = 1.0;
        let found = regions(&map);
        assert_eq!(found.len(), 2);
        let rows: Vec<f32> = found[0].iter().map(|point| point.y).collect();
        assert_eq!((rows[0], rows[rows.len() - 1]), (4.0, 11.0));
        assert_eq!(found[1].len(), 4);
    }
}
