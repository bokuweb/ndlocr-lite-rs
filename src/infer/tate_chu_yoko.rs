//! Horizontal letters and digits embedded in a vertical text column.
// Projection-based segmentation adapted from NDLOCR-Lite 2.0.0 (NDL, CC BY 4.0).
// https://github.com/ndl-lab/ndlocr-lite/blob/2.0.0/src/tcy_wrapper.py
use crate::infer::parseq::{ParseqOrientation, RecognizeResult};
use crate::pipeline::crop::{BBox, CroppedImage, crop_rgb_u8};

pub(crate) fn recover(
    base: &RecognizeResult,
    rgb: &[u8],
    width: usize,
    height: usize,
    threshold: u8,
    mut recognize: impl FnMut(&CroppedImage, ParseqOrientation) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    if width < 24 || height / width < 3 || width.checked_mul(height)?.checked_mul(3)? != rgb.len() {
        return None;
    }
    let ink =
        |pixel: &[u8]| pixel.iter().map(|&x| u16::from(x)).sum::<u16>() < u16::from(threshold) * 3;
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let min_gap = width.div_ceil(12);
    for (y, row) in rgb.chunks_exact(width * 3).enumerate() {
        if !row.chunks_exact(3).any(ink) {
            continue;
        }
        match blocks.last_mut() {
            Some((_, end)) if y - *end < min_gap => *end = y + 1,
            _ => blocks.push((y, y + 1)),
        }
    }
    let mut candidates = blocks.windows(3).filter(|window| {
        let (start, end) = window[1];
        let glyph_height = end - start;
        if glyph_height < (width / 8).max(3) || glyph_height * 4 > width * 3 {
            return false;
        }
        let mut counts = vec![0usize; width];
        for row in rgb[start * width * 3..end * width * 3].chunks_exact(width * 3) {
            for (count, pixel) in counts.iter_mut().zip(row.chunks_exact(3)) {
                *count += usize::from(ink(pixel));
            }
        }
        let minimum = counts.iter().copied().max().unwrap_or_default() / 10;
        let mut previously_occupied = false;
        let mut components = 0;
        for count in counts {
            let occupied = count > minimum;
            components += usize::from(occupied && !previously_occupied);
            previously_occupied = occupied;
        }
        (2..=4).contains(&components)
    });
    let [(_, preceding_end), (start, end), (following_start, _)] = *candidates.next()? else {
        return None;
    };
    if candidates.next().is_some() {
        return None;
    }
    let top = start - (start - preceding_end) / 2;
    let bottom = end + (following_start - end) / 2;
    if top <= width || height - bottom <= width {
        return None;
    }
    let mut read = |y0, y1, orientation| {
        let crop = crop_rgb_u8(rgb, width, height, BBox::new(0, y0, width, y1)).ok()?;
        recognize(&crop, orientation).ok()
    };
    let middle = read(top, bottom, ParseqOrientation::Horizontal)?;
    if !(0.95..=1.0).contains(&middle.mean_confidence)
        || !(2..=4).contains(&middle.text.len())
        || !middle.text.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    let before = read(0, top, ParseqOrientation::Auto)?;
    let after = read(bottom, height, ParseqOrientation::Auto)?;
    if [&before, &after]
        .iter()
        .any(|r| r.text.chars().count() < 2 || !(0.9..=1.0).contains(&r.mean_confidence))
    {
        return None;
    }
    let original = base
        .text
        .strip_prefix(&before.text)?
        .strip_suffix(&after.text)?;
    if original.trim() == middle.text
        || original.chars().count() > 4
        || (original.chars().count() > 1
            && !original
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_whitespace()))
    {
        return None;
    }
    let parts = [&before, &middle, &after];
    let total: usize = parts.iter().map(|part| part.text.chars().count()).sum();
    let weighted: f32 = parts
        .iter()
        .map(|part| part.text.chars().count() as f32 * part.mean_confidence)
        .sum();
    Some(RecognizeResult {
        text: format!("{}{}{}", before.text, middle.text, after.text),
        mean_confidence: weighted / total as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infer::parseq::{ParseqOrientation, RecognizeResult};

    fn column() -> Vec<u8> {
        let mut rgb = vec![255; 40 * 120 * 3];
        for (x0, x1, y0, y1) in [
            (4, 36, 3, 37),
            (8, 15, 49, 69),
            (22, 30, 49, 69),
            (4, 36, 83, 117),
        ] {
            for y in y0..y1 {
                for x in x0..x1 {
                    let pixel = (y * 40 + x) * 3;
                    rgb[pixel..pixel + 3].fill(0);
                }
            }
        }
        rgb
    }

    fn rec(text: &str, mean_confidence: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence,
        }
    }

    #[test]
    fn upright_alphanumerics_replace_only_the_embedded_span() {
        let mut calls = Vec::new();
        let result = recover(
            &rec("案内1月号", 0.99),
            &column(),
            40,
            120,
            220,
            |_, orientation| {
                calls.push(orientation);
                Ok(match calls.len() {
                    1 => rec("12", 0.99),
                    2 => rec("案内", 0.97),
                    _ => rec("月号", 0.99),
                })
            },
        );
        assert_eq!(result.unwrap().text, "案内12月号");
        assert_eq!(
            calls,
            [
                ParseqOrientation::Horizontal,
                ParseqOrientation::Auto,
                ParseqOrientation::Auto
            ]
        );
    }

    #[test]
    fn adjacent_vertical_text_must_agree_and_plain_columns_need_no_retry() {
        let mut calls = 0;
        assert!(
            recover(
                &rec("案内6月号", 0.99),
                &column(),
                40,
                120,
                220,
                |_, _| {
                    calls += 1;
                    Ok(match calls {
                        1 => rec("12", 0.99),
                        2 => rec("参考", 0.99),
                        _ => rec("月号", 0.99),
                    })
                }
            )
            .is_none()
        );
        let mut plain = column();
        for y in 45..74 {
            let a = (y * 40 + 8) * 3;
            let b = (y * 40 + 31) * 3;
            plain[a..b].fill(0);
        }
        assert!(
            recover(
                &rec("案内の月号", 0.99),
                &plain,
                40,
                120,
                220,
                |_, _| {
                    panic!("a tall, connected glyph must not trigger re-recognition");
                }
            )
            .is_none()
        );
    }
}
