//! Contiguous ink columns and their vertical extent in a horizontal crop.
use crate::pipeline::crop::CroppedImage;

#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) left: usize,
    pub(super) right: usize,
    pub(super) top: usize,
    pub(super) bottom: usize,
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
