use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

use crate::cli::{Cli, Command, LineOrientation, MockPageArgs, RecognizePageArgs};
#[cfg(feature = "inference")]
use crate::infer::cached::{ParseqPool, default_parseq_parallelism};
#[cfg(feature = "inference")]
use crate::infer::tate_chu_yoko::Read as TcyRead;
use crate::infer::{deim, parseq};
use crate::output::artifacts::save_page_artifacts;
use crate::output::docx::save_text_as_docx;
use crate::pipeline::connect::RecognizedLine;
use crate::pipeline::crop::{BBox, crop_rgb_u8, expand_bbox_xyxy_clamped};
use crate::pipeline::line_detections::line_recognition_regions;
use crate::pipeline::run_page::{PageInput, run_page};
use crate::postprocess::dict::PostprocessDict;
use crate::postprocess::page_rules::apply_page_structure;
use crate::postprocess::rule_pack::RulePack;

/// Options for [`recognize_page_rgb_u8`]. [`Default`] matches the `recognize-page` CLI defaults.
#[derive(Clone, Debug)]
pub struct PageOptions {
    pub det_model: PathBuf,
    pub det_conf_threshold: f32,
    pub use_deim_detection: bool,
    pub detect_tiles: usize,
    pub model: PathBuf,
    pub model30: PathBuf,
    pub model50: PathBuf,
    pub charset: PathBuf,
    pub line_crop_padding: u32,
    pub binarize_threshold: u8,
    pub min_line_confidence: f32,
    pub enable_cascade: bool,
    pub enable_tcy: bool,
    pub restore_digit_width: bool,
    pub cascade_threshold_30_to_50: usize,
    pub cascade_threshold_50_to_100: usize,
    pub split_long_lines: bool,
    pub split_long_line_char_threshold: usize,
    pub quality_boost: bool,
    pub quality_boost_min_delta: f32,
    pub structure_rules: bool,
    pub character_inclusion: bool,
    pub post_dict: Option<PostprocessDict>,
    pub rule_pack: Option<RulePack>,
    /// Build the `--trace-json` document in [`PageResult::trace`].
    pub trace: bool,
}

impl Default for PageOptions {
    fn default() -> Self {
        use crate::cli::*;
        Self {
            det_model: DEFAULT_DETECT_MODEL_PATH.into(),
            det_conf_threshold: 0.25,
            use_deim_detection: true,
            detect_tiles: 1,
            model: DEFAULT_RECOGNIZE_MODEL_PATH.into(),
            model30: DEFAULT_RECOGNIZE_MODEL30_PATH.into(),
            model50: DEFAULT_RECOGNIZE_MODEL50_PATH.into(),
            charset: DEFAULT_CHARSET_PATH.into(),
            line_crop_padding: 0,
            binarize_threshold: 220,
            min_line_confidence: 0.30,
            enable_cascade: true,
            enable_tcy: false,
            restore_digit_width: false,
            cascade_threshold_30_to_50: 25,
            cascade_threshold_50_to_100: 45,
            split_long_lines: true,
            split_long_line_char_threshold: 80,
            quality_boost: false,
            quality_boost_min_delta: 0.03,
            structure_rules: true,
            character_inclusion: false,
            post_dict: None,
            rule_pack: None,
            trace: false,
        }
    }
}

impl PageOptions {
    /// Start with the page defaults for the selected official model bundle.
    pub fn for_model_set(model_set: crate::cli::ModelSet) -> Self {
        use crate::cli::*;
        match model_set {
            ModelSet::V1 => Self::default(),
            ModelSet::V2 => Self {
                det_model: V2_DETECT_MODEL_PATH.into(),
                model: V2_RECOGNIZE_MODEL_PATH.into(),
                model30: V2_RECOGNIZE_MODEL30_PATH.into(),
                model50: V2_RECOGNIZE_MODEL50_PATH.into(),
                charset: V2_CHARSET_PATH.into(),
                ..Self::default()
            },
        }
    }
}

impl RecognizePageArgs {
    /// The library options equivalent to these CLI arguments.
    pub fn page_options(
        &self,
        post_dict: Option<PostprocessDict>,
        rule_pack: Option<RulePack>,
    ) -> PageOptions {
        PageOptions {
            det_model: self.det_model.clone(),
            det_conf_threshold: self.det_conf_threshold,
            use_deim_detection: self.use_deim_detection,
            detect_tiles: self.detect_tiles,
            model: self.model.clone(),
            model30: self.model30.clone(),
            model50: self.model50.clone(),
            charset: self.charset.clone(),
            line_crop_padding: self.line_crop_padding,
            binarize_threshold: self.binarize_threshold,
            min_line_confidence: self.min_line_confidence,
            enable_cascade: self.enable_cascade,
            enable_tcy: self.enable_tcy,
            restore_digit_width: self.restore_digit_width,
            cascade_threshold_30_to_50: self.cascade_threshold_30_to_50,
            cascade_threshold_50_to_100: self.cascade_threshold_50_to_100,
            split_long_lines: self.split_long_lines,
            split_long_line_char_threshold: self.split_long_line_char_threshold,
            quality_boost: self.quality_boost,
            quality_boost_min_delta: self.quality_boost_min_delta,
            structure_rules: self.structure_rules,
            character_inclusion: self.character_inclusion,
            post_dict,
            rule_pack,
            trace: self.trace_json.is_some(),
        }
    }
}

/// Output of [`recognize_page_rgb_u8`].
#[derive(Clone, Debug)]
pub struct PageResult {
    /// Final text lines in reading order (what `--output-docx` writes).
    pub lines: Vec<String>,
    /// `lines` joined by `\n` (what the CLI prints and `--output-txt` writes).
    pub body: String,
    /// The `--trace-json` document when [`PageOptions::trace`] is set:
    /// `schema_version`, `width`, `height`, `settings`, `stages.*` and `body`.
    pub trace: Option<serde_json::Value>,
}

impl PageResult {
    /// The trace serialized exactly as `--trace-json` writes it.
    pub fn trace_json(&self) -> Option<Vec<u8>> {
        self.trace
            .as_ref()
            .map(|t| serde_json::to_vec_pretty(t).expect("trace values are always serializable"))
    }
}

#[derive(Clone, Debug)]
pub struct PreparedLineCrop {
    pub crop: crate::pipeline::crop::CroppedImage,
    pub bbox_xyxy: [i32; 4],
    pub confidence: f32,
    pub pred_char_count: f32,
    pub is_vertical: bool,
}

pub fn prepare_line_crops(
    rgb: &[u8],
    width: usize,
    height: usize,
    detections: Vec<deim::Detection>,
    pad: usize,
) -> Result<Vec<PreparedLineCrop>> {
    let mut crops = Vec::new();
    for (det, bounds) in line_recognition_regions(&detections, rgb, width, height) {
        let [x0, y0, x1, y1] = [
            bounds[0].max(0) as usize,
            bounds[1].max(0) as usize,
            bounds[2].max(0) as usize,
            bounds[3].max(0) as usize,
        ];
        if x0 >= x1 || y0 >= y1 || x1 > width || y1 > height {
            continue;
        }
        let (x0, y0, x1, y1) = expand_bbox_xyxy_clamped(x0, y0, x1, y1, pad, width, height);
        let crop = crop_rgb_u8(rgb, width, height, BBox::new(x0, y0, x1, y1))?;
        crops.push(PreparedLineCrop {
            crop,
            bbox_xyxy: [x0 as i32, y0 as i32, x1 as i32, y1 as i32],
            confidence: det.confidence,
            pred_char_count: det.pred_char_count,
            is_vertical: (y1.saturating_sub(y0)) > (x1.saturating_sub(x0)),
        });
    }
    Ok(crops)
}

#[cfg(feature = "inference")]
fn sorted_batch_results(
    mut indexed: Vec<(usize, parseq::RecognizeResult)>,
) -> Vec<parseq::RecognizeResult> {
    indexed.sort_by_key(|(i, _)| *i);
    indexed.into_iter().map(|(_, r)| r).collect()
}

pub fn build_mock_line_detections(
    width: usize,
    height: usize,
    requested_count: usize,
    confidence: f32,
) -> Vec<deim::Detection> {
    let mx = (width / 50).max(1);
    let my = (height / 50).max(1);
    let (x0, x1) = if width > 2 * mx {
        (mx, width - mx)
    } else {
        (0, width.max(1))
    };
    let inner_top = my.min(height.saturating_sub(1));
    let inner_bottom = height.saturating_sub(my).max(inner_top + 1);
    let inner_h = (inner_bottom - inner_top).max(1);
    let count = requested_count.max(1).min(inner_h);

    (0..count)
        .map(|i| {
            let y0 = inner_top + i * inner_h / count;
            let mut y1 = inner_top + (i + 1) * inner_h / count;
            if y1 <= y0 {
                y1 = (y0 + 1).min(height.max(1));
            }
            deim::Detection {
                class_index: 1,
                confidence,
                box_xyxy: [x0 as i32, y0 as i32, x1 as i32, y1 as i32],
                pred_char_count: 100.0,
                class_name: "line_main".to_string(),
            }
        })
        .collect()
}

pub fn normalize_line_count(requested_count: usize, image_height: usize) -> usize {
    requested_count.max(1).min(image_height.max(1))
}

pub fn normalize_line_confidence(requested_confidence: f32) -> f32 {
    requested_confidence.clamp(0.0, 1.0)
}

pub fn fallback_line_detections_from_bands(
    rgb: &[u8],
    width: usize,
    height: usize,
    binarize_threshold: u8,
    cascade_threshold_30_to_50: usize,
    cascade_threshold_50_to_100: usize,
) -> Vec<deim::Detection> {
    let columns =
        crate::pipeline::horizontal_columns::detect(rgb, width, height, binarize_threshold);
    let bands = crate::pipeline::horizontal_columns::page_bands(
        rgb,
        width,
        height,
        binarize_threshold,
        &columns,
    );
    detections_from_bands(
        bands,
        cascade_threshold_30_to_50,
        cascade_threshold_50_to_100,
    )
}

fn detections_from_bands(
    bands: Vec<[usize; 4]>,
    cascade_threshold_30_to_50: usize,
    cascade_threshold_50_to_100: usize,
) -> Vec<deim::Detection> {
    bands
        .into_iter()
        .map(|[x0, y0, x1, y1]| deim::Detection {
            class_index: 1,
            confidence: 1.0,
            box_xyxy: [x0 as i32, y0 as i32, x1 as i32, y1 as i32],
            pred_char_count: estimate_pred_char_bucket(
                x1.saturating_sub(x0),
                y1.saturating_sub(y0),
                cascade_threshold_30_to_50,
                cascade_threshold_50_to_100,
            ),
            class_name: "line_main".to_string(),
        })
        .collect()
}

/// Prefer image-supported horizontal rows over partial or nested DEIM hypotheses.
/// The returned reason is also used by the optional page trace.
pub fn prepare_page_line_detections(
    rgb: &[u8],
    width: usize,
    height: usize,
    detections: Vec<deim::Detection>,
    threshold: u8,
    threshold30: usize,
    threshold50: usize,
) -> (Vec<deim::Detection>, &'static str) {
    let columns = crate::pipeline::horizontal_columns::detect(rgb, width, height, threshold);
    if columns.len() >= 2 && has_distinct_vertical_columns(&detections, width, height) {
        return (detections, "deim");
    }
    let bands =
        crate::pipeline::horizontal_columns::page_bands(rgb, width, height, threshold, &columns);
    let uniform_rows = bands
        .iter()
        .map(|b| b[3] - b[1])
        .min()
        .is_some_and(|shortest| {
            shortest > 0
                && bands
                    .iter()
                    .all(|b| b[3] - b[1] <= shortest.saturating_mul(2))
        });
    let reason = if detections.is_empty() {
        "empty_deim"
    } else if columns.len() >= 2 {
        "horizontal_columns"
    } else if let [band] = bands.as_slice()
        && crate::pipeline::horizontal_columns::clipped_long_row(
            rgb,
            width,
            height,
            threshold,
            *band,
            &detections,
        )
    {
        "clipped_long_row"
    } else if uniform_rows
        && bands
            .iter()
            .filter(|b| b[2] - b[0] >= 3 * (b[3] - b[1]))
            .count()
            >= 3
        && bands
            .iter()
            .filter(|band| competing_horizontal_regions(&detections, **band, width, height))
            .take(2)
            .count()
            >= 2
    {
        "duplicate_horizontal_rows"
    } else {
        return (detections, "deim");
    };
    (
        detections_from_bands(bands, threshold30, threshold50),
        reason,
    )
}

fn has_distinct_vertical_columns(
    detections: &[deim::Detection],
    width: usize,
    height: usize,
) -> bool {
    let mut spans = Vec::new();
    for detection in detections {
        let [x0, y0, x1, y1] = detection.box_xyxy;
        if !detection.class_name.starts_with("line_")
            || !(0.5..=1.0).contains(&detection.confidence)
            || x0 < 0
            || y0 < 0
            || x0 >= x1
            || y0 >= y1
            || x1 as usize > width
            || y1 as usize > height
        {
            continue;
        }
        let line_width = i64::from(x1 - x0);
        let line_height = i64::from(y1 - y0);
        if line_width >= 3 * line_height {
            return false;
        }
        if line_height >= 3 * line_width {
            spans.push((x0, x1));
        }
    }

    // Earliest right edge first gives the maximum number of disjoint spans.
    spans.sort_unstable_by_key(|&(_, right)| right);
    let mut last_right = 0;
    let mut count = 0;
    for (left, right) in spans {
        if left >= last_right {
            last_right = right;
            count += 1;
        }
    }
    count >= 3
}

fn competing_horizontal_regions(
    detections: &[deim::Detection],
    band: [usize; 4],
    width: usize,
    height: usize,
) -> bool {
    let band = band.map(|v| v as i64);
    let band_width = band[2] - band[0];
    let band_height = band[3] - band[1];
    if band_width < 3 * band_height {
        return false;
    }
    let pad = (band_height / 4).max(1);
    let aligned = |d: &deim::Detection| {
        let b = d.box_xyxy.map(i64::from);
        d.class_name.starts_with("line_")
            && d.confidence.is_finite()
            && d.confidence <= 1.0
            && b[0] >= 0
            && b[1] >= 0
            && b[2] <= width as i64
            && b[3] <= height as i64
            && b[2] > b[0]
            && b[3] > b[1]
            && b[2] - b[0] > b[3] - b[1]
            && (b[1] - band[1]).abs() <= pad
            && (b[3] - band[3]).abs() <= pad
            && b[0] >= band[0] - pad
            && b[2] <= band[2] + pad
    };
    detections.iter().any(|parent| {
        if !aligned(parent) || parent.confidence < 0.5 {
            return false;
        }
        let p = parent.box_xyxy.map(i64::from);
        let parent_width = p[2] - p[0];
        parent_width * 4 >= band_width * 3
            && detections.iter().any(|child| {
                let c = child.box_xyxy.map(i64::from);
                aligned(child)
                    && child.confidence >= 0.25
                    && (c[2] - c[0]) * 4 <= parent_width * 3
                    && c[0] >= p[0]
                    && c[2] <= p[2]
            })
    })
}

struct MockConfig {
    line_text: String,
    line_count: usize,
    line_confidence: f32,
    output_stem: Option<String>,
    line_orientation: Option<LineOrientation>,
}

impl MockConfig {
    fn from_args(args: &MockPageArgs, image_height: usize) -> Self {
        Self {
            line_text: args
                .line_text
                .clone()
                .unwrap_or_else(|| "mock100".to_string()),
            line_count: normalize_line_count(args.line_count.unwrap_or(1), image_height),
            line_confidence: normalize_line_confidence(args.line_confidence.unwrap_or(1.0)),
            output_stem: args.output_stem.clone(),
            line_orientation: args.line_orientation.clone(),
        }
    }

    fn validate(self) -> Result<Self> {
        if self.line_text.trim().is_empty() {
            bail!("line_text must not be empty");
        }
        if self
            .output_stem
            .as_ref()
            .map(|s| s.trim().is_empty())
            .unwrap_or(false)
        {
            bail!("output_stem must not be empty");
        }
        Ok(self)
    }
}

#[cfg(feature = "inference")]
struct CachedPageRecognizer {
    pool100: ParseqPool,
    pool30: Option<ParseqPool>,
    pool50: Option<ParseqPool>,
}

#[cfg(feature = "inference")]
impl CachedPageRecognizer {
    fn context_input_dimensions(&self) -> (usize, usize) {
        [
            Some(&self.pool100),
            self.pool30.as_ref(),
            self.pool50.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|pool| pool.input_dimensions())
        .min_by(|&(aw, ah), &(bw, bh)| (aw as u128 * bh as u128).cmp(&(bw as u128 * ah as u128)))
        .unwrap()
    }

    fn load(options: &PageOptions) -> Result<Self> {
        let parallelism = default_parseq_parallelism();
        let pool100 =
            ParseqPool::load_for_fragments(&options.model, &options.charset, parallelism)?;
        let pool30 = if crate::infer::backend::backend().is_file(&options.model30) {
            Some(ParseqPool::load_for_fragments(
                &options.model30,
                &options.charset,
                parallelism,
            )?)
        } else {
            None
        };
        let pool50 = if crate::infer::backend::backend().is_file(&options.model50) {
            Some(ParseqPool::load_for_fragments(
                &options.model50,
                &options.charset,
                parallelism,
            )?)
        } else {
            None
        };
        Ok(Self {
            pool100,
            pool30,
            pool50,
        })
    }

    fn recognize_for_page_batch(
        &self,
        crops: &[PreparedLineCrop],
        options: &PageOptions,
    ) -> Result<Vec<parseq::RecognizeResult>> {
        let recognized = self.recognize_initial_batch(crops, options)?;
        self.finish_for_page_batch(crops, recognized, options)
    }

    fn finish_for_page_batch(
        &self,
        crops: &[PreparedLineCrop],
        mut recognized: Vec<parseq::RecognizeResult>,
        options: &PageOptions,
    ) -> Result<Vec<parseq::RecognizeResult>> {
        let bounds: Vec<_> = crops.iter().map(|line| line.bbox_xyxy).collect();
        let isolated = crate::infer::dense_line_recovery::isolated_recovery_regions(&bounds);
        for ((line, result), &isolated) in crops.iter().zip(recognized.iter_mut()).zip(&isolated) {
            if options.enable_cascade
                && isolated
                && normalize_pred_char_bucket(line.pred_char_count) == 2.0
                && let Some(pool50) = self.pool50.as_ref()
                && let Some(recovered) =
                    crate::infer::dense_line_recovery::recover_wide_ascii_prefix(
                        result,
                        line.crop.width,
                        line.crop.height,
                        pool50.input_dimensions(),
                        || {
                            self.pool100.recognize_horizontal_rgb_u8(
                                &line.crop.data,
                                line.crop.width,
                                line.crop.height,
                            )
                        },
                    )
            {
                *result = recovered;
            }
            if options.enable_cascade
                && normalize_pred_char_bucket(line.pred_char_count) == 3.0
                && let Some(pool30) = self.pool30.as_ref()
                && let Some(pool50) = self.pool50.as_ref()
            {
                if isolated
                    && !line.is_vertical
                    && let Some(recovered) =
                        crate::infer::dense_line_recovery::recover_short_kana_prefix(
                            result,
                            line.crop.width,
                            line.crop.height,
                            pool30.input_dimensions(),
                            || {
                                pool50.recognize_horizontal_rgb_u8(
                                    &line.crop.data,
                                    line.crop.width,
                                    line.crop.height,
                                )
                            },
                            || {
                                self.pool100.recognize_horizontal_rgb_u8(
                                    &line.crop.data,
                                    line.crop.width,
                                    line.crop.height,
                                )
                            },
                        )
                {
                    *result = recovered;
                }
                *result = crate::infer::short_line_order::check_short_line_order(
                    result.clone(),
                    line.crop.width,
                    line.crop.height,
                    || pool50.recognize_rgb_u8(&line.crop.data, line.crop.width, line.crop.height),
                    || {
                        self.pool100.recognize_rgb_u8(
                            &line.crop.data,
                            line.crop.width,
                            line.crop.height,
                        )
                    },
                );
            }
            let after_split = self.maybe_split_long_line_and_recognize(
                result.clone(),
                &line.crop.data,
                line.crop.width,
                line.crop.height,
                options.split_long_lines,
                options.split_long_line_char_threshold,
            )?;
            *result = self.maybe_rerank_line_quality(
                after_split,
                &line.crop.data,
                line.crop.width,
                line.crop.height,
                options.quality_boost,
                options.quality_boost_min_delta,
                options.split_long_lines,
                options.split_long_line_char_threshold,
                options.cascade_threshold_30_to_50,
                options.cascade_threshold_50_to_100,
            )?;
            if options.split_long_lines
                && isolated
                && let Some(recovered) =
                    crate::infer::dense_line_recovery::recover_dense_horizontal_line(
                        result,
                        &line.crop.data,
                        line.crop.width,
                        line.crop.height,
                        self.pool100.input_dimensions(),
                        |rgb, w, h| self.pool100.recognize_horizontal_rgb_u8(rgb, w, h),
                    )
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && normalize_pred_char_bucket(line.pred_char_count) == 2.0
                && let Some(pool50) = self.pool50.as_ref()
                && let Some(rechecked) =
                    crate::infer::dense_line_recovery::recheck_compressed_horizontal(
                        result,
                        line.crop.width,
                        line.crop.height,
                        pool50.input_dimensions(),
                        || {
                            self.pool100.recognize_horizontal_rgb_u8(
                                &line.crop.data,
                                line.crop.width,
                                line.crop.height,
                            )
                        },
                    )
            {
                *result = rechecked;
            }
            if options.enable_cascade && isolated && !line.is_vertical {
                let crop = &line.crop;
                if let Some(pool50) = &self.pool50
                    && let Some(confirmed) =
                        crate::infer::dense_line_recovery::confirm_compact_marks(
                            result,
                            &crop.data,
                            crop.width,
                            crop.height,
                            |data, height, medium| {
                                let pool = if medium { pool50 } else { &self.pool100 };
                                pool.recognize_horizontal_rgb_u8(data, crop.width, height)
                            },
                        )
                {
                    *result = confirmed;
                }
                let bucket = normalize_pred_char_bucket(line.pred_char_count);
                if (bucket == 3.0 || bucket == 2.0)
                    && crop.height >= 12
                    && crop.width / crop.height >= 16
                    && let Some(pool50) = &self.pool50
                {
                    let long = bucket == 2.0;
                    let first = if long { &self.pool100 } else { pool50 };
                    if let Some(confirmed) = crate::infer::dense_line_recovery::confirm_kana_marks(
                        result,
                        long,
                        || first.recognize_horizontal_rgb_u8(&crop.data, crop.width, crop.height),
                        || {
                            if !long {
                                return self.pool100.recognize_horizontal_rgb_u8(
                                    &crop.data,
                                    crop.width,
                                    crop.height,
                                );
                            }
                            let pad = crop.height / 12;
                            let margin = crop.width * pad * 3;
                            let mut data = vec![255; crop.data.len() + 2 * margin];
                            data[margin..margin + crop.data.len()].copy_from_slice(&crop.data);
                            self.pool100.recognize_horizontal_rgb_u8(
                                &data,
                                crop.width,
                                crop.height + 2 * pad,
                            )
                        },
                    ) {
                        *result = confirmed;
                    }
                }
                if normalize_pred_char_bucket(line.pred_char_count) == 2.0
                    && let Some(pool) = &self.pool50
                    && let Some(rechecked) =
                        crate::infer::dense_line_recovery::recheck_repeated_ascii(
                            result,
                            &line.crop,
                            |rgb, w, h| pool.recognize_horizontal_rgb_u8(rgb, w, h),
                        )
                {
                    *result = rechecked;
                }
                if let Some(recovered) = crate::infer::dense_line_recovery::recover_ascii_separator(
                    result,
                    &line.crop,
                    |rgb, w, h| self.pool100.recognize_horizontal_rgb_u8(rgb, w, h),
                )
                .or_else(|| {
                    crate::infer::dense_line_recovery::recover_path_spaces(
                        result,
                        &line.crop,
                        |rgb, w, h| self.pool100.recognize_horizontal_rgb_u8(rgb, w, h),
                    )
                })
                .or_else(|| {
                    crate::infer::dense_line_recovery::recover_filename_marks(
                        result,
                        &line.crop,
                        |rgb, w, h| self.pool100.recognize_horizontal_rgb_u8(rgb, w, h),
                    )
                }) {
                    *result = recovered;
                }
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(pool) = &self.pool30
                && let Some(recovered) =
                    crate::infer::roman_numeral::recover(result, &line.crop, |crop| {
                        pool.recognize_horizontal_rgb_u8(&crop.data, crop.width, crop.height)
                    })
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(recovered) =
                    crate::pipeline::printed_celsius::recover(result, &line.crop, |crop| {
                        self.pool100.recognize_horizontal_rgb_u8(
                            &crop.data,
                            crop.width,
                            crop.height,
                        )
                    })
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(pool) = &self.pool30
                && let Some(recovered) =
                    crate::infer::printed_separator::recover(result, &line.crop, |crop| {
                        pool.recognize_horizontal_rgb_u8(&crop.data, crop.width, crop.height)
                    })
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(pool) = &self.pool30
                && let Some(recovered) =
                    crate::infer::mixed_script_gap::recover(result, &line.crop, |crop| {
                        Ok((
                            pool.recognize_horizontal_rgb_u8(&crop.data, crop.width, crop.height)?,
                            self.pool100.recognize_horizontal_rgb_u8(
                                &crop.data,
                                crop.width,
                                crop.height,
                            )?,
                        ))
                    })
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(text) =
                    crate::infer::parenthesis_width::restore(&result.text, &line.crop)
            {
                result.text = text;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(text) = crate::infer::printed_minus::restore(&result.text, &line.crop)
            {
                result.text = text;
            }
            if options.enable_cascade
                && isolated
                && line.is_vertical
                && let Some(pool) = &self.pool50
                && let Some(recovered) =
                    crate::infer::faint_vertical_prefix::recover(result, &line.crop, |trimmed| {
                        let crop = &line.crop;
                        Ok((
                            pool.recognize_rgb_u8(&crop.data, crop.width, crop.height)?,
                            self.pool100.recognize_rgb_u8(
                                trimmed,
                                crop.width,
                                trimmed.len() / (crop.width * 3),
                            )?,
                        ))
                    })
            {
                *result = recovered;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && let Some(pool50) = &self.pool50
            {
                let read = |pool: &ParseqPool, c: &crate::pipeline::crop::CroppedImage| {
                    pool.recognize_horizontal_rgb_u8(&c.data, c.width, c.height)
                };
                let recovered =
                    crate::infer::tall_leading_glyph::recover(result, &line.crop, || {
                        Ok((read(pool50, &line.crop)?, read(&self.pool100, &line.crop)?))
                    })
                    .or_else(|| {
                        let pool30 = self.pool30.as_ref()?;
                        crate::infer::wide_first_glyph::recover(result, &line.crop, |c| {
                            Ok([read(pool30, c)?, read(pool50, c)?, read(&self.pool100, c)?])
                        })
                    });
                if let Some(recovered) = recovered {
                    *result = recovered;
                }
            }
            if options.restore_digit_width
                && !line.is_vertical
                && let Some(text) = crate::infer::digit_width::restore(
                    &result.text,
                    &line.crop,
                    options.binarize_threshold,
                )
            {
                result.text = text;
            }
            if options.enable_cascade
                && isolated
                && !line.is_vertical
                && (0.98..=1.0).contains(&result.mean_confidence)
                && let Some(text) = crate::infer::printed_spaces::restore(&result.text, &line.crop)
            {
                result.text = text;
            }
            if options.enable_tcy
                && isolated
                && line.is_vertical
                && let Some(recovered) = crate::infer::tate_chu_yoko::recover(
                    result,
                    &line.crop.data,
                    line.crop.width,
                    line.crop.height,
                    options.binarize_threshold,
                    |crop, pass| {
                        let pool = match pass {
                            TcyRead::Horizontal => self.pool30.as_ref().unwrap_or(&self.pool100),
                            TcyRead::Vertical => &self.pool100,
                            TcyRead::ConfirmHorizontal | TcyRead::ConfirmVertical => self
                                .pool50
                                .as_ref()
                                .ok_or_else(|| anyhow::anyhow!("missing TCY confirmation model"))?,
                        };
                        match pass {
                            TcyRead::Horizontal | TcyRead::ConfirmHorizontal => pool
                                .recognize_horizontal_rgb_u8(&crop.data, crop.width, crop.height),
                            TcyRead::Vertical | TcyRead::ConfirmVertical => {
                                pool.recognize_rgb_u8(&crop.data, crop.width, crop.height)
                            }
                        }
                    },
                )
            {
                *result = recovered;
            }
        }
        if options.enable_cascade {
            crate::infer::printed_spaces::restore_repeated(crops, &mut recognized, &isolated);
            crate::infer::repeated_kana::restore(&mut recognized, &bounds, |i| {
                isolated[i] && !crops[i].is_vertical
            });
        }
        Ok(recognized)
    }

    fn recognize_initial_batch(
        &self,
        crops: &[PreparedLineCrop],
        options: &PageOptions,
    ) -> Result<Vec<parseq::RecognizeResult>> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }
        if !options.enable_cascade {
            let items: Vec<(usize, &PreparedLineCrop)> = crops.iter().enumerate().collect();
            return self
                .recognize_batch_on_pool_or_100(None, &items)
                .map(sorted_batch_results);
        }

        let mut b30 = Vec::new();
        let mut b50 = Vec::new();
        let mut b100 = Vec::new();
        for (i, line) in crops.iter().enumerate() {
            let bucket = normalize_pred_char_bucket(line.pred_char_count);
            if bucket == 3.0 {
                b30.push((i, line));
            } else if bucket == 2.0 {
                b50.push((i, line));
            } else {
                b100.push((i, line));
            }
        }

        let mut all: Vec<Option<parseq::RecognizeResult>> = vec![None; crops.len()];
        for (idx, result) in self.recognize_batch_on_pool_or_100(self.pool30.as_ref(), &b30)? {
            all[idx] = Some(result);
        }
        for (idx, result) in self.recognize_batch_on_pool_or_100(self.pool50.as_ref(), &b50)? {
            all[idx] = Some(result);
        }
        for (idx, result) in self.recognize_batch_on_pool_or_100(None, &b100)? {
            all[idx] = Some(result);
        }

        let mut redo50 = Vec::new();
        let mut redo100 = Vec::new();
        for (i, line) in crops.iter().enumerate() {
            let bucket = normalize_pred_char_bucket(line.pred_char_count);
            let len = all[i].as_ref().map(|r| r.text.chars().count()).unwrap_or(0);
            if bucket == 3.0 && len >= options.cascade_threshold_30_to_50 {
                redo50.push((i, line));
            } else if bucket == 2.0 && len >= options.cascade_threshold_50_to_100 {
                redo100.push((i, line));
            }
        }

        let mut redo50_to_100 = Vec::new();
        for (idx, result) in self.recognize_batch_on_pool_or_100(self.pool50.as_ref(), &redo50)? {
            if result.text.chars().count() >= options.cascade_threshold_50_to_100 {
                redo50_to_100.push((idx, &crops[idx]));
            } else {
                all[idx] = Some(result);
            }
        }
        redo100.extend(redo50_to_100);
        for (idx, result) in self.recognize_batch_on_pool_or_100(None, &redo100)? {
            all[idx] = Some(result);
        }

        all.into_iter()
            .enumerate()
            .map(|(i, r)| {
                r.ok_or_else(|| anyhow::anyhow!("missing recognition result for line {i}"))
            })
            .collect()
    }

    fn recognize_batch_on_pool_or_100(
        &self,
        pool: Option<&ParseqPool>,
        items: &[(usize, &PreparedLineCrop)],
    ) -> Result<Vec<(usize, parseq::RecognizeResult)>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let payload: Vec<(&[u8], usize, usize)> = items
            .iter()
            .map(|(_, line)| (&line.crop.data[..], line.crop.width, line.crop.height))
            .collect();
        let recs = pool
            .unwrap_or(&self.pool100)
            .recognize_batch_rgb_u8(&payload)?;
        Ok(items.iter().map(|(i, _)| *i).zip(recs).collect())
    }

    fn maybe_split_long_line_and_recognize(
        &self,
        recognized: parseq::RecognizeResult,
        rgb: &[u8],
        width: usize,
        height: usize,
        split_long_lines: bool,
        split_long_line_char_threshold: usize,
    ) -> Result<parseq::RecognizeResult> {
        if !split_long_lines {
            return Ok(recognized);
        }
        let char_count = recognized.text.chars().count();
        if char_count < split_long_line_char_threshold || width < height.saturating_mul(4) {
            return Ok(recognized);
        }
        let Some(chunks) =
            crate::pipeline::line_chunks::split_long_line_near_center(rgb, width, height, 220)
                .map_err(anyhow::Error::msg)?
        else {
            return Ok(recognized);
        };
        let mid = chunks[0].x1;
        let left = crop_rgb_u8(rgb, width, height, BBox::new(0, 0, mid, height))?;
        let right = crop_rgb_u8(rgb, width, height, BBox::new(mid, 0, width, height))?;
        let left_rec = self
            .pool100
            .recognize_rgb_u8(&left.data, left.width, left.height)?;
        let right_rec = self
            .pool100
            .recognize_rgb_u8(&right.data, right.width, right.height)?;

        let left_len = left_rec.text.chars().count();
        let right_len = right_rec.text.chars().count();
        if left_len == 0 && right_len == 0 {
            return Ok(recognized);
        }
        let separator = if left_len > 0
            && right_len > 0
            && chunks[1].insert_space_before(&left_rec.text, &right_rec.text, height)
        {
            " "
        } else {
            ""
        };
        let text = format!("{}{}{}", left_rec.text, separator, right_rec.text);
        let total_len = (left_len + right_len) as f32;
        let mean_confidence = if total_len > 0.0 {
            (left_rec.mean_confidence * left_len as f32
                + right_rec.mean_confidence * right_len as f32)
                / total_len
        } else {
            recognized.mean_confidence
        };
        Ok(parseq::RecognizeResult {
            text,
            mean_confidence,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn maybe_rerank_line_quality(
        &self,
        base: parseq::RecognizeResult,
        rgb: &[u8],
        width: usize,
        height: usize,
        quality_boost: bool,
        quality_boost_min_delta: f32,
        split_long_lines: bool,
        split_long_line_char_threshold: usize,
        cascade_th_30_to_50: usize,
        cascade_th_50_to_100: usize,
    ) -> Result<parseq::RecognizeResult> {
        if !quality_boost {
            return Ok(base);
        }

        let mut best = base.clone();
        let mut best_score = quality_score(&base.text, base.mean_confidence);

        let direct100 = self.pool100.recognize_rgb_u8(rgb, width, height)?;
        let direct100_score = quality_score(&direct100.text, direct100.mean_confidence);
        if direct100_score > best_score + quality_boost_min_delta {
            best = direct100.clone();
            best_score = direct100_score;
        }

        let bucket =
            estimate_pred_char_bucket(width, height, cascade_th_30_to_50, cascade_th_50_to_100);

        if bucket == 3.0
            && let Some(pool30) = self.pool30.as_ref()
        {
            let direct30 = pool30.recognize_rgb_u8(rgb, width, height)?;
            let direct30_score = quality_score(&direct30.text, direct30.mean_confidence);
            if direct30_score > best_score + quality_boost_min_delta {
                best = direct30;
                best_score = direct30_score;
            }
        }

        if bucket == 2.0
            && let Some(pool50) = self.pool50.as_ref()
        {
            let direct50 = pool50.recognize_rgb_u8(rgb, width, height)?;
            let direct50_score = quality_score(&direct50.text, direct50.mean_confidence);
            if direct50_score > best_score + quality_boost_min_delta {
                best = direct50;
                best_score = direct50_score;
            }
        }

        let split100 = self.maybe_split_long_line_and_recognize(
            direct100,
            rgb,
            width,
            height,
            split_long_lines,
            split_long_line_char_threshold,
        )?;
        let split100_score = quality_score(&split100.text, split100.mean_confidence);
        if split100_score > best_score + quality_boost_min_delta {
            best = split100;
        }

        Ok(best)
    }
}

/// ページ全体の行検出 `full` に、`--detect-tiles` の格子の各タイルの検出を統合する（docs/tiled_detection.md）。
/// タイルの検出に失敗したら、そのタイルは使わない。
fn tiled_line_detections(
    options: &PageOptions,
    rgb: &[u8],
    width: usize,
    height: usize,
    full: Vec<deim::Detection>,
) -> Vec<deim::Detection> {
    use crate::infer::tiled_detect::{merge_tiled_detections, tile_rects};
    let mut tiles = Vec::new();
    for t in tile_rects(width, height, options.detect_tiles) {
        let (w, h) = (t[2] - t[0], t[3] - t[1]);
        let mut crop = Vec::with_capacity(w * h * 3);
        for y in t[1]..t[3] {
            let row = (y * width + t[0]) * 3;
            crop.extend_from_slice(&rgb[row..row + w * 3]);
        }
        let Ok(dets) =
            deim::detect_rgb_u8(&options.det_model, &crop, w, h, options.det_conf_threshold)
        else {
            continue;
        };
        for mut d in dets
            .into_iter()
            .filter(|d| d.class_name.starts_with("line_"))
        {
            let b = d.box_xyxy;
            d.box_xyxy = [
                b[0] + t[0] as i32,
                b[1] + t[1] as i32,
                b[2] + t[0] as i32,
                b[3] + t[1] as i32,
            ];
            tiles.push((d, t));
        }
    }
    merge_tiled_detections(full, tiles, width, height)
}

/// Recognize one page held as 8-bit RGB pixels (row-major, `width * height * 3` bytes).
///
/// This is the body of `recognize-page`: the CLI only loads the image and the
/// optional dictionaries, calls this function and writes [`PageResult`].
/// Models are loaded from the paths in `options` on every call, like the CLI.
pub fn recognize_page_rgb_u8(
    rgb: &[u8],
    width: usize,
    height: usize,
    options: &PageOptions,
) -> Result<PageResult> {
    if width.checked_mul(height).and_then(|n| n.checked_mul(3)) != Some(rgb.len()) {
        bail!(
            "rgb buffer length {} does not match {width}x{height}x3",
            rgb.len()
        );
    }
    let mut data = std::borrow::Cow::Borrowed(rgb);
    let mut trace = crate::app_trace::PageTrace::new(options.trace, width, height, || {
        serde_json::json!({
            "det_conf_threshold": options.det_conf_threshold,
            "min_line_confidence": options.min_line_confidence,
            "use_deim_detection": options.use_deim_detection,
            "binarize_threshold": options.binarize_threshold,
            "quality_boost": options.quality_boost,
            "enable_tcy": options.enable_tcy,
            "restore_digit_width": options.restore_digit_width,
            "structure_rules": options.structure_rules,
            "character_inclusion": options.character_inclusion,
        })
    });
    let mut detection_status = "disabled".to_string();
    let deim_lines = if options.use_deim_detection {
        detection_status = "ok".to_string();
        match deim::detect_rgb_u8(
            &options.det_model,
            &data,
            width,
            height,
            options.det_conf_threshold,
        ) {
            Ok(dets) => {
                let full = dets
                    .into_iter()
                    .filter(|d| d.class_name.starts_with("line_"))
                    .collect::<Vec<_>>();
                if options.detect_tiles > 1 {
                    tiled_line_detections(options, rgb, width, height, full)
                } else {
                    full
                }
            }
            Err(err) => {
                detection_status = format!("error: {err}");
                eprintln!("warn: deim detection failed, fallback to threshold bands: {err}");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let (mut chosen_lines, selection_reason) = prepare_page_line_detections(
        &data,
        width,
        height,
        deim_lines.clone(),
        options.binarize_threshold,
        options.cascade_threshold_30_to_50,
        options.cascade_threshold_50_to_100,
    );
    let using_fallback = selection_reason != "deim";
    trace.record("detection", || {
        serde_json::json!({
            "status": detection_status, "using_fallback": using_fallback, "selection_reason": selection_reason,
            "lines": deim_lines.iter().map(crate::app_trace::detection).collect::<Vec<_>>(),
        })
    });
    if using_fallback {
        // 検出と認識で同じ画素を使い、色背景だけを本文と取り違えない。
        if let std::borrow::Cow::Owned(prepared) =
            crate::pipeline::background::normalize_chromatic_panels(&data, width, height)
                .map_err(anyhow::Error::msg)?
        {
            data = std::borrow::Cow::Owned(prepared);
            chosen_lines = fallback_line_detections_from_bands(
                &data,
                width,
                height,
                options.binarize_threshold,
                options.cascade_threshold_30_to_50,
                options.cascade_threshold_50_to_100,
            );
        }
    }
    let columns = if using_fallback {
        crate::pipeline::horizontal_columns::detect(
            &data,
            width,
            height,
            options.binarize_threshold,
        )
    } else {
        Vec::new()
    };
    #[cfg(feature = "inference")]
    let cached_parseq = CachedPageRecognizer::load(options)?;
    #[cfg(feature = "inference")]
    let accepted_vertical = vertical_fallback::try_prepared_if_empty(
        !using_fallback,
        &data,
        (width, height),
        vertical_fallback::Options {
            minimum_confidence: options.min_line_confidence,
            padding: options.line_crop_padding as usize,
        },
        (
            options.cascade_threshold_30_to_50,
            options.cascade_threshold_50_to_100,
        ),
        |line| {
            let mut results =
                cached_parseq.recognize_initial_batch(std::slice::from_ref(line), options)?;
            if results.len() != 1 {
                bail!(
                    "vertical CLI fallback expected one result, got {}",
                    results.len()
                );
            }
            Ok(results.remove(0))
        },
    );
    #[cfg(feature = "inference")]
    trace.record("vertical_fallback_accepted", || {
        serde_json::json!(accepted_vertical.is_some())
    });
    let prepare_legacy = || -> Result<Vec<PreparedLineCrop>> {
        let mut fallback_audit = Vec::new();
        let line_detections = if using_fallback {
            chosen_lines
                .into_iter()
                .filter(|line| {
                    // Keep feature-disabled errors reachable in builds without inference.
                    let accepted = !cfg!(feature = "inference")
                        || crate::pipeline::band_text_support::has_text_like_ink(
                            &data,
                            width,
                            height,
                            line.box_xyxy,
                            options.binarize_threshold,
                        );
                    if options.trace {
                        fallback_audit.push((line.clone(), accepted));
                    }
                    accepted
                })
                .collect()
        } else {
            chosen_lines
        };
        trace.record("fallback_bands", || {
            serde_json::json!(
                fallback_audit
                    .iter()
                    .map(|(d, keep)| {
                        let mut value = crate::app_trace::detection(d);
                        value["decision"] = serde_json::json!(if *keep {
                            "accepted"
                        } else {
                            "no_text_like_ink"
                        });
                        value
                    })
                    .collect::<Vec<_>>()
            )
        });
        trace.regions(
            &line_detections,
            &data,
            width,
            height,
            options.line_crop_padding as usize,
        );
        prepare_line_crops(
            &data,
            width,
            height,
            line_detections,
            options.line_crop_padding as usize,
        )
    };
    #[cfg(feature = "inference")]
    let (prepared, recognized_results) = vertical_fallback::reuse_or_legacy(
        accepted_vertical,
        |crops, results| cached_parseq.finish_for_page_batch(crops, results, options),
        || {
            let prepared = prepare_legacy()?;
            let recognized = cached_parseq.recognize_for_page_batch(&prepared, options)?;
            Ok((prepared, recognized))
        },
    )?;
    #[cfg(not(feature = "inference"))]
    let prepared = prepare_legacy()?;
    #[cfg(not(feature = "inference"))]
    let recognized_results: Vec<parseq::RecognizeResult> = {
        let mut out = Vec::with_capacity(prepared.len());
        for line in &prepared {
            let recognized = recognize_line_with_optional_cascade(
                &options.model,
                &options.model30,
                &options.model50,
                options.enable_cascade,
                options.cascade_threshold_30_to_50,
                options.cascade_threshold_50_to_100,
                Some(line.pred_char_count),
                &line.crop.data,
                line.crop.width,
                line.crop.height,
                &options.charset,
            )?;
            let recognized = maybe_split_long_line_and_recognize(
                recognized,
                &options.model,
                &line.crop.data,
                line.crop.width,
                line.crop.height,
                &options.charset,
                options.split_long_lines,
                options.split_long_line_char_threshold,
            )?;
            out.push(maybe_rerank_line_quality(
                recognized,
                &options.model,
                &options.model30,
                &options.model50,
                &line.crop.data,
                line.crop.width,
                line.crop.height,
                &options.charset,
                options.quality_boost,
                options.quality_boost_min_delta,
                options.split_long_lines,
                options.split_long_line_char_threshold,
                options.cascade_threshold_30_to_50,
                options.cascade_threshold_50_to_100,
            )?);
        }
        out
    };
    trace.record("prepared", || {
        serde_json::json!(
            prepared
                .iter()
                .map(|line| serde_json::json!({
                    "bbox": line.bbox_xyxy, "confidence": line.confidence,
                    "pred_char_count": line.pred_char_count, "is_vertical": line.is_vertical,
                }))
                .collect::<Vec<_>>()
        )
    });
    trace.record("recognized", || serde_json::json!(prepared.iter().zip(&recognized_results).map(|(line, result)| serde_json::json!({
        "bbox": line.bbox_xyxy, "text": result.text, "confidence": result.mean_confidence,
        "decision": if result.mean_confidence < options.min_line_confidence { "low_confidence" }
            else if result.text.trim().is_empty() { "empty" } else { "accepted" },
    })).collect::<Vec<_>>()));
    let mut recognized_lines = Vec::new();
    for (line, recognized) in prepared.iter().zip(recognized_results) {
        if recognized.mean_confidence >= options.min_line_confidence
            && !recognized.text.trim().is_empty()
        {
            recognized_lines.push(RecognizedLine {
                bbox_xyxy: line.bbox_xyxy,
                text: recognized.text,
                confidence: recognized.mean_confidence,
                is_vertical: line.is_vertical,
            });
        }
    }
    trace.lines("confidence_filter", &recognized_lines);
    #[cfg(feature = "inference")]
    {
        let scored: Vec<_> = recognized_lines
            .iter()
            .map(|line| crate::pipeline::line_context::ScoredRegion {
                bounds: line.bbox_xyxy,
                text: &line.text,
                mean_confidence: line.confidence,
            })
            .collect();
        let keep = crate::pipeline::line_context::select_contexts(
            &scored,
            cached_parseq.context_input_dimensions(),
        );
        let mut keep = keep.into_iter().peekable();
        recognized_lines = recognized_lines
            .into_iter()
            .enumerate()
            .filter_map(|(i, line)| {
                if keep.peek() == Some(&i) {
                    keep.next();
                    Some(line)
                } else {
                    None
                }
            })
            .collect();
    }
    trace.lines("context_selection", &recognized_lines);
    #[cfg(feature = "inference")]
    {
        let scored: Vec<_> = recognized_lines
            .iter()
            .map(|line| crate::pipeline::line_context::ScoredRegion {
                bounds: line.bbox_xyxy,
                text: &line.text,
                mean_confidence: line.confidence,
            })
            .collect();
        if let Some(context) = crate::infer::missing_line_context::recover_missing_line_context(
            &scored,
            &data,
            width,
            height,
            cached_parseq.pool100.input_dimensions(),
            |data, w, h| {
                cached_parseq
                    .pool100
                    .recognize_horizontal_rgb_u8(data, w, h)
            },
        ) {
            recognized_lines = vec![RecognizedLine {
                bbox_xyxy: context.bounds,
                text: context.recognized.text,
                confidence: context.recognized.mean_confidence,
                is_vertical: false,
            }];
        }
    }
    trace.lines("missing_context", &recognized_lines);
    #[cfg(feature = "inference")]
    if !using_fallback
        && options.enable_cascade
        && let Some(pool30) = &cached_parseq.pool30
    {
        for i in 0..recognized_lines.len() {
            if let Some(recovered) = crate::pipeline::detached_stop::recover(
                &recognized_lines[i],
                &data,
                width,
                height,
                |crop| {
                    Ok((
                        pool30.recognize_rgb_u8(&crop.data, crop.width, crop.height)?,
                        cached_parseq.pool100.recognize_rgb_u8(
                            &crop.data,
                            crop.width,
                            crop.height,
                        )?,
                    ))
                },
            ) && recovered.confidence >= options.min_line_confidence
            {
                let [x, y, r, b] = recovered.bbox_xyxy;
                if !recognized_lines.iter().enumerate().any(|(j, other)| {
                    let [left, top, right, bottom] = other.bbox_xyxy;
                    i != j && x < right && r > left && y < bottom && b > top
                }) {
                    recognized_lines[i] = recovered;
                }
            }
        }
    }
    #[cfg(feature = "inference")]
    if options.enable_cascade
        && let Some(pool50) = &cached_parseq.pool50
    {
        let mut read = |rgb: &[u8], w, h| {
            Ok((
                pool50.recognize_horizontal_rgb_u8(rgb, w, h)?,
                cached_parseq
                    .pool100
                    .recognize_horizontal_rgb_u8(rgb, w, h)?,
            ))
        };
        crate::infer::dense_line_recovery::recover_clipped_katakana(
            &mut recognized_lines,
            &data,
            width,
            height,
            &mut read,
        );
        crate::infer::dense_line_recovery::recover_clipped_reference(
            &mut recognized_lines,
            &data,
            width,
            height,
            read,
        );
    }
    #[cfg(feature = "inference")]
    if options.enable_tcy {
        crate::infer::tate_chu_yoko::join_fragments(&mut recognized_lines);
        trace.lines("tcy_fragments", &recognized_lines);
    }
    if let Some(dict) = options.post_dict.as_ref() {
        for line in &mut recognized_lines {
            line.text = dict.apply(&line.text);
        }
    }
    trace.record("horizontal_columns", || {
        serde_json::json!(columns.iter().map(|c| [c.x0, c.x1]).collect::<Vec<_>>())
    });
    crate::pipeline::horizontal_columns::sort(&mut recognized_lines, &columns);
    #[cfg(feature = "inference")]
    if options.enable_cascade && options.post_dict.is_none() {
        crate::infer::parenthesis_width::restore_wrapped(&mut recognized_lines, &prepared);
        crate::infer::quoted_dash::restore(&mut recognized_lines, &prepared);
    }
    trace.lines("reading_order", &recognized_lines);
    let mut lines = if options.structure_rules {
        apply_page_structure(&recognized_lines)
    } else {
        recognized_lines.into_iter().map(|l| l.text).collect()
    };
    if let Some(pack) = options.rule_pack.as_ref() {
        lines = pack.apply(&lines);
    }
    if options.character_inclusion {
        for line in &mut lines {
            *line = crate::output::character_inclusion::apply_character_inclusion(line);
        }
    }
    let body = lines.join("\n");
    let trace = trace.finish(&body);
    Ok(PageResult { lines, body, trace })
}

/// Recognize one page held as 8-bit grayscale pixels (`width * height` bytes).
///
/// Each gray value is copied to R, G and B, which is what the CLI does when it
/// opens a grayscale PNG, so the result equals `recognize-page` on that PNG.
pub fn recognize_page_gray_u8(
    gray: &[u8],
    width: usize,
    height: usize,
    options: &PageOptions,
) -> Result<PageResult> {
    if width.checked_mul(height) != Some(gray.len()) {
        bail!(
            "gray buffer length {} does not match {width}x{height}",
            gray.len()
        );
    }
    let rgb: Vec<u8> = gray.iter().flat_map(|&v| [v, v, v]).collect();
    recognize_page_rgb_u8(&rgb, width, height, options)
}

pub fn run_cli(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Detect(args) => {
            deim::smoke_detect(&args.model, &args.image)?;
            println!("DEIM model load succeeded.");
        }
        Command::Recognize(args) => {
            let text = parseq::recognize_image(&args.model, &args.image, &args.charset)?;
            let text = if args.character_inclusion {
                crate::output::character_inclusion::apply_character_inclusion(&text)
            } else {
                text
            };
            println!("{text}");
        }
        Command::RecognizePage(args) => {
            let post_dict = if let Some(path) = args.post_dict.as_ref() {
                Some(PostprocessDict::load_yaml(path)?)
            } else {
                None
            };
            let rule_pack = if let Some(path) = args.rule_pack.as_ref() {
                Some(RulePack::load_yaml(path)?)
            } else {
                None
            };
            let img = crate::io::load_rgb_u8(&args.image)?;
            let options = args.page_options(post_dict, rule_pack);
            let page = recognize_page_rgb_u8(&img.data, img.width, img.height, &options)?;
            if let Some(path) = args.output_txt.as_ref() {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, &page.body)?;
            }
            if let Some(path) = args.output_docx.as_ref() {
                save_text_as_docx(&page.lines, path)?;
            }
            if let (Some(path), Some(trace)) = (args.trace_json.as_ref(), page.trace.as_ref()) {
                crate::app_trace::write_json(path, trace)?;
            }
            println!("{}", page.body);
        }
        Command::MockPage(args) => {
            let img = crate::io::load_rgb_u8(&args.image)?;
            let config = MockConfig::from_args(&args, img.height).validate()?;
            let detections = build_mock_line_detections(
                img.width,
                img.height,
                config.line_count,
                config.line_confidence,
            );
            let mut out = run_page(
                PageInput {
                    rgb: &img.data,
                    width: img.width,
                    height: img.height,
                    detections: &detections,
                },
                |_| "mock30".to_string(),
                |_| "mock50".to_string(),
                |_| config.line_text.clone(),
            )?;
            if let Some(orientation) = config.line_orientation {
                let is_vertical = matches!(orientation, LineOrientation::Vertical);
                for l in &mut out.lines {
                    l.is_vertical = is_vertical;
                }
            }
            std::fs::create_dir_all(&args.output_dir)?;
            let stem = config.output_stem.as_deref().unwrap_or_else(|| {
                args.image
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("output")
            });
            let json_path = args.output_dir.join(format!("{stem}.json"));
            let xml_path = args.output_dir.join(format!("{stem}.xml"));
            let txt_path = args.output_dir.join(format!("{stem}.txt"));
            save_page_artifacts(
                &out.lines,
                &out.texts,
                img.width,
                img.height,
                &args.image.to_string_lossy(),
                args.image
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("input.jpg"),
                Path::new(&json_path),
                Path::new(&xml_path),
                Path::new(&txt_path),
            )?;
        }
    }
    Ok(())
}

#[cfg(not(feature = "inference"))]
fn recognize_line_with_optional_cascade(
    model100: &Path,
    model30: &Path,
    model50: &Path,
    enable_cascade: bool,
    th_30_to_50: usize,
    th_50_to_100: usize,
    pred_char_count_hint: Option<f32>,
    rgb: &[u8],
    width: usize,
    height: usize,
    charset: &Path,
) -> Result<parseq::RecognizeResult> {
    if !enable_cascade {
        return parseq::recognize_rgb_u8_with_score(model100, rgb, width, height, charset);
    }

    // Fallback to the 100-model when cascade models are unavailable.
    let model30 = if crate::infer::backend::backend().is_file(&model30) {
        model30
    } else {
        model100
    };
    let model50 = if crate::infer::backend::backend().is_file(&model50) {
        model50
    } else {
        model100
    };
    let pred_char_bucket = pred_char_count_hint
        .map(normalize_pred_char_bucket)
        .unwrap_or_else(|| estimate_pred_char_bucket(width, height, th_30_to_50, th_50_to_100));

    let mut out = if pred_char_bucket == 3.0 {
        parseq::recognize_rgb_u8_with_score(model30, rgb, width, height, charset)?
    } else if pred_char_bucket == 2.0 {
        parseq::recognize_rgb_u8_with_score(model50, rgb, width, height, charset)?
    } else {
        parseq::recognize_rgb_u8_with_score(model100, rgb, width, height, charset)?
    };

    if pred_char_bucket == 3.0 && out.text.chars().count() >= th_30_to_50 {
        out = parseq::recognize_rgb_u8_with_score(model50, rgb, width, height, charset)?;
    }
    if out.text.chars().count() >= th_50_to_100 {
        out = parseq::recognize_rgb_u8_with_score(model100, rgb, width, height, charset)?;
    }
    Ok(out)
}

fn normalize_pred_char_bucket(v: f32) -> f32 {
    if (v - 3.0).abs() < 0.2 {
        3.0
    } else if (v - 2.0).abs() < 0.2 {
        2.0
    } else {
        100.0
    }
}

// 旧 `estimate_line_char_count` / `estimate_pred_char_bucket` は
// `crate::cascade` に切り出して公開した (downstream consumer から再利用するため)。
// app.rs は薄い alias 経由で使い続ける。
use crate::cascade::estimate_pred_char_bucket;

#[cfg(not(feature = "inference"))]
fn maybe_split_long_line_and_recognize(
    recognized: parseq::RecognizeResult,
    model100: &Path,
    rgb: &[u8],
    width: usize,
    height: usize,
    charset: &Path,
    split_long_lines: bool,
    split_long_line_char_threshold: usize,
) -> Result<parseq::RecognizeResult> {
    if !split_long_lines {
        return Ok(recognized);
    }
    let char_count = recognized.text.chars().count();
    if char_count < split_long_line_char_threshold || width < height.saturating_mul(4) {
        return Ok(recognized);
    }
    let Some(chunks) =
        crate::pipeline::line_chunks::split_long_line_near_center(rgb, width, height, 220)
            .map_err(anyhow::Error::msg)?
    else {
        return Ok(recognized);
    };
    let mid = chunks[0].x1;
    let left = crop_rgb_u8(rgb, width, height, BBox::new(0, 0, mid, height))?;
    let right = crop_rgb_u8(rgb, width, height, BBox::new(mid, 0, width, height))?;
    let left_rec = parseq::recognize_rgb_u8_with_score(
        model100,
        &left.data,
        left.width,
        left.height,
        charset,
    )?;
    let right_rec = parseq::recognize_rgb_u8_with_score(
        model100,
        &right.data,
        right.width,
        right.height,
        charset,
    )?;

    let left_len = left_rec.text.chars().count();
    let right_len = right_rec.text.chars().count();
    if left_len == 0 && right_len == 0 {
        return Ok(recognized);
    }
    let separator = if left_len > 0
        && right_len > 0
        && chunks[1].insert_space_before(&left_rec.text, &right_rec.text, height)
    {
        " "
    } else {
        ""
    };
    let text = format!("{}{}{}", left_rec.text, separator, right_rec.text);
    let total_len = (left_len + right_len) as f32;
    let mean_confidence = if total_len > 0.0 {
        (left_rec.mean_confidence * left_len as f32 + right_rec.mean_confidence * right_len as f32)
            / total_len
    } else {
        recognized.mean_confidence
    };
    Ok(parseq::RecognizeResult {
        text,
        mean_confidence,
    })
}

#[cfg(not(feature = "inference"))]
fn maybe_rerank_line_quality(
    base: parseq::RecognizeResult,
    model100: &Path,
    model30: &Path,
    model50: &Path,
    rgb: &[u8],
    width: usize,
    height: usize,
    charset: &Path,
    quality_boost: bool,
    quality_boost_min_delta: f32,
    split_long_lines: bool,
    split_long_line_char_threshold: usize,
    cascade_th_30_to_50: usize,
    cascade_th_50_to_100: usize,
) -> Result<parseq::RecognizeResult> {
    if !quality_boost {
        return Ok(base);
    }

    let mut best = base.clone();
    let mut best_score = quality_score(&base.text, base.mean_confidence);

    let direct100 = parseq::recognize_rgb_u8_with_score(model100, rgb, width, height, charset)?;
    let direct100_score = quality_score(&direct100.text, direct100.mean_confidence);
    if direct100_score > best_score + quality_boost_min_delta {
        best = direct100.clone();
        best_score = direct100_score;
    }

    let bucket =
        estimate_pred_char_bucket(width, height, cascade_th_30_to_50, cascade_th_50_to_100);

    // 短い行（256 系モデル向け）: カスケードが 50/100 に振り替わったあとも 30 単体がマシな場合がある。
    if bucket == 3.0 && crate::infer::backend::backend().is_file(&model30) {
        let direct30 = parseq::recognize_rgb_u8_with_score(model30, rgb, width, height, charset)?;
        let direct30_score = quality_score(&direct30.text, direct30.mean_confidence);
        if direct30_score > best_score + quality_boost_min_delta {
            best = direct30;
            best_score = direct30_score;
        }
    }

    // 中幅行（384 系モデル向け）: カスケードが 100 に振り替わったあとも 50 単体がマシな場合がある。
    if bucket == 2.0 && crate::infer::backend::backend().is_file(&model50) {
        let direct50 = parseq::recognize_rgb_u8_with_score(model50, rgb, width, height, charset)?;
        let direct50_score = quality_score(&direct50.text, direct50.mean_confidence);
        if direct50_score > best_score + quality_boost_min_delta {
            best = direct50;
            best_score = direct50_score;
        }
    }

    let split100 = maybe_split_long_line_and_recognize(
        direct100,
        model100,
        rgb,
        width,
        height,
        charset,
        split_long_lines,
        split_long_line_char_threshold,
    )?;
    let split100_score = quality_score(&split100.text, split100.mean_confidence);
    if split100_score > best_score + quality_boost_min_delta {
        best = split100;
    }

    Ok(best)
}

fn quality_score(text: &str, mean_confidence: f32) -> f32 {
    let mut total = 0usize;
    let mut jp_like = 0usize;
    let mut digits = 0usize;
    let mut symbols = 0usize;
    let mut max_repeat = 1usize;
    let mut run = 0usize;
    let mut prev = '\0';
    let mut stack = Vec::new();
    let mut unmatched_closing = 0usize;

    for ch in text.chars() {
        total += 1;
        if is_japanese_like(ch) {
            jp_like += 1;
        }
        if ch.is_ascii_digit() {
            digits += 1;
        } else if !ch.is_alphanumeric() && !is_japanese_like(ch) && !ch.is_whitespace() {
            symbols += 1;
        }

        if ch == prev {
            run += 1;
        } else {
            run = 1;
            prev = ch;
        }
        if run > max_repeat {
            max_repeat = run;
        }

        match ch {
            '(' | '（' | '「' | '『' | '【' => stack.push(ch),
            ')' if pop_match(&mut stack, '(').is_none() => unmatched_closing += 1,
            '）' if pop_match(&mut stack, '（').is_none() => unmatched_closing += 1,
            '」' if pop_match(&mut stack, '「').is_none() => unmatched_closing += 1,
            '』' if pop_match(&mut stack, '『').is_none() => unmatched_closing += 1,
            '】' if pop_match(&mut stack, '【').is_none() => unmatched_closing += 1,
            _ => {}
        }
    }

    if total == 0 {
        return -1.0;
    }
    let lenf = total as f32;
    let jp_ratio = jp_like as f32 / lenf;
    let digit_ratio = digits as f32 / lenf;
    let symbol_ratio = symbols as f32 / lenf;
    let repeat_penalty = max_repeat.saturating_sub(3) as f32;
    let unmatched_penalty = (unmatched_closing + stack.len()) as f32;

    mean_confidence + 0.30 * jp_ratio
        - 0.18 * digit_ratio
        - 0.18 * symbol_ratio
        - 0.04 * repeat_penalty
        - 0.06 * unmatched_penalty
}

fn pop_match(stack: &mut Vec<char>, open: char) -> Option<char> {
    if stack.last().copied() == Some(open) {
        return stack.pop();
    }
    None
}

fn is_japanese_like(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30ff}' // hiragana + katakana
            | '\u{3400}'..='\u{4dbf}' // CJK ext A
            | '\u{4e00}'..='\u{9fff}' // CJK unified
            | '々'
            | '。'
            | '、'
            | '「'
            | '」'
            | '（'
            | '）'
    )
}

#[cfg(test)]
mod tests {
    use super::{estimate_pred_char_bucket, quality_score};

    #[test]
    fn estimate_pred_char_bucket_returns_30_class_for_short_lines() {
        let b = estimate_pred_char_bucket(240, 64, 25, 45);
        assert!((b - 3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn estimate_pred_char_bucket_returns_50_class_for_medium_lines() {
        let b = estimate_pred_char_bucket(800, 64, 25, 45);
        assert!((b - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn estimate_pred_char_bucket_returns_100_class_for_long_lines() {
        let b = estimate_pred_char_bucket(1600, 64, 25, 45);
        assert!((b - 100.0).abs() < f32::EPSILON);
    }

    #[test]
    fn quality_score_prefers_japanese_sentence_over_digit_noise() {
        let jp = quality_score("秘密保持契約書", 0.70);
        let noisy = quality_score("(199.866 (1999.88) (198) 196", 0.70);
        assert!(jp > noisy);
    }
}

#[cfg(any(feature = "inference", test))]
mod vertical_fallback;

#[cfg(all(test, feature = "inference"))]
#[path = "../tests/support/vertical_cli_finish_known.rs"]
mod vertical_cli_finish_known;
