//! Contiguous ink columns and their vertical extent in a horizontal crop.
use crate::pipeline::crop::CroppedImage;

#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) left: usize,
    pub(super) right: usize,
    pub(super) top: usize,
    pub(super) bottom: usize,
}

pub(super) fn aligned_digit(r: Run, anchor: Run, h: usize) -> bool {
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    width * 6 >= h
        && width * 3 <= h * 2
        && height * 5 >= h * 3
        && height * 10 <= h * 9
        && r.top.abs_diff(anchor.top) <= h / 8
        && r.bottom.abs_diff(anchor.bottom) <= h / 8
}

pub(super) fn separated_digits(previous: Run, digits: &[Run], anchor: Run, h: usize) -> bool {
    let Some(first) = digits.first() else {
        return false;
    };
    let gap = first.left - previous.right;
    gap * 10 >= h * 3
        && gap <= h
        && digits.iter().all(|&r| aligned_digit(r, anchor, h))
        && digits.windows(2).all(|p| (p[1].left - p[0].right) * 3 <= h)
}

pub(super) fn runs(crop: &CroppedImage) -> Vec<Run> {
    runs_at(crop, 160)
}

pub(super) fn runs_at(crop: &CroppedImage, threshold: u8) -> Vec<Run> {
    runs_with(crop, |pixel| pixel.iter().all(|&v| v < threshold))
}

pub(super) fn runs_with(crop: &CroppedImage, ink: impl Fn(&[u8]) -> bool) -> Vec<Run> {
    let mut groups = Vec::new();
    let mut current: Option<Run> = None;
    for x in 0..crop.width {
        for y in 0..crop.height {
            let i = (y * crop.width + x) * 3;
            if ink(&crop.data[i..i + 3]) {
                let run = current.get_or_insert(Run {
                    left: x,
                    right: x + 1,
                    top: y,
                    bottom: y + 1,
                });
                run.right = x + 1;
                run.top = run.top.min(y);
                run.bottom = run.bottom.max(y + 1);
            }
        }
        if let Some(run) = current
            && run.right == x
        {
            groups.push(run);
            current = None;
        }
    }
    groups.extend(current);
    groups
}
