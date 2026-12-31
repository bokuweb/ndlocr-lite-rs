use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

pub const DEFAULT_DETECT_MODEL_PATH: &str = "models/deim-s-1024x1024.onnx";
pub const DEFAULT_RECOGNIZE_MODEL_PATH: &str =
    "models/parseq-ndl-24x768-100-tiny-153epoch-tegaki3-r8data-202604.onnx";
pub const DEFAULT_RECOGNIZE_MODEL30_PATH: &str =
    "models/parseq-ndl-24x256-30-tiny-189epoch-tegaki3-r8data-202604.onnx";
pub const DEFAULT_RECOGNIZE_MODEL50_PATH: &str =
    "models/parseq-ndl-24x384-50-tiny-300epoch-tegaki3-r8data-202604.onnx";
pub const DEFAULT_CHARSET_PATH: &str = "ndlocr/src/config/NDLmoji.yaml";

pub(crate) const V2_DETECT_MODEL_PATH: &str = "models/deim-s-1024x1024-261124.onnx";
pub(crate) const V2_RECOGNIZE_MODEL_PATH: &str =
    "models/parseq-ndl-24x768-100-tiny-153epoch-261124.onnx";
pub(crate) const V2_RECOGNIZE_MODEL30_PATH: &str =
    "models/parseq-ndl-24x256-30-tiny-499epoch-261124.onnx";
pub(crate) const V2_RECOGNIZE_MODEL50_PATH: &str =
    "models/parseq-ndl-24x384-50-tiny-278epoch-261124.onnx";
pub(crate) const V2_CHARSET_PATH: &str = "models/NDLmoji.yaml";

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ModelSet {
    V1,
    V2,
}

#[derive(Debug, Parser)]
#[command(name = "ndlocr-lite-rs")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Detect(DetectArgs),
    Recognize(RecognizeArgs),
    RecognizePage(RecognizePageArgs),
    MockPage(MockPageArgs),
}

#[derive(Debug, Args)]
pub struct DetectArgs {
    /// Select the upstream defaults for model and charset paths.
    #[arg(long, value_enum, default_value = "v1")]
    pub model_set: ModelSet,
    #[arg(
        long,
        default_value = DEFAULT_DETECT_MODEL_PATH,
        default_value_if("model_set", "v2", V2_DETECT_MODEL_PATH)
    )]
    pub model: PathBuf,
    #[arg(long)]
    pub image: PathBuf,
}

#[derive(Debug, Args)]
pub struct RecognizeArgs {
    /// Select the upstream defaults for model and charset paths.
    #[arg(long, value_enum, default_value = "v1")]
    pub model_set: ModelSet,
    #[arg(
        long,
        default_value = DEFAULT_RECOGNIZE_MODEL_PATH,
        default_value_if("model_set", "v2", V2_RECOGNIZE_MODEL_PATH)
    )]
    pub model: PathBuf,
    #[arg(long)]
    pub image: PathBuf,
    #[arg(
        long,
        default_value = DEFAULT_CHARSET_PATH,
        default_value_if("model_set", "v2", V2_CHARSET_PATH)
    )]
    pub charset: PathBuf,
    /// Apply the upstream character inclusion mapping to the output.
    #[arg(long)]
    pub character_inclusion: bool,
}

#[derive(Debug, Args)]
pub struct RecognizePageArgs {
    /// Select the upstream defaults for model and charset paths.
    #[arg(long, value_enum, default_value = "v1")]
    pub model_set: ModelSet,
    #[arg(
        long,
        default_value = DEFAULT_DETECT_MODEL_PATH,
        default_value_if("model_set", "v2", V2_DETECT_MODEL_PATH)
    )]
    pub det_model: PathBuf,
    #[arg(long, default_value_t = 0.25)]
    pub det_conf_threshold: f32,
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pub use_deim_detection: bool,
    /// 行検出をページ全体に加えて N×N のタイルでも行い統合する（1 は従来どおり。docs/tiled_detection.md）。
    #[arg(long, default_value_t = 1)]
    pub detect_tiles: usize,
    #[arg(
        long,
        default_value = DEFAULT_RECOGNIZE_MODEL_PATH,
        default_value_if("model_set", "v2", V2_RECOGNIZE_MODEL_PATH)
    )]
    pub model: PathBuf,
    #[arg(long)]
    pub image: PathBuf,
    #[arg(
        long,
        default_value = DEFAULT_CHARSET_PATH,
        default_value_if("model_set", "v2", V2_CHARSET_PATH)
    )]
    pub charset: PathBuf,
    #[arg(
        long,
        default_value_t = 0,
        help = "各行 crop の前に bbox を四方向に広げるピクセル数（検出が文字ぎりぎりのときの欠け軽減用）"
    )]
    pub line_crop_padding: u32,
    #[arg(long, default_value_t = 220)]
    pub binarize_threshold: u8,
    #[arg(long, default_value_t = 0.30)]
    pub min_line_confidence: f32,
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pub enable_cascade: bool,
    /// Recognize horizontal alphanumeric groups embedded in vertical lines.
    #[arg(long)]
    pub enable_tcy: bool,
    /// Restore fullwidth digits in evenly spaced horizontal Japanese text.
    #[arg(long)]
    pub restore_digit_width: bool,
    #[arg(
        long,
        default_value = DEFAULT_RECOGNIZE_MODEL30_PATH,
        default_value_if("model_set", "v2", V2_RECOGNIZE_MODEL30_PATH)
    )]
    pub model30: PathBuf,
    #[arg(
        long,
        default_value = DEFAULT_RECOGNIZE_MODEL50_PATH,
        default_value_if("model_set", "v2", V2_RECOGNIZE_MODEL50_PATH)
    )]
    pub model50: PathBuf,
    #[arg(long, default_value_t = 25)]
    pub cascade_threshold_30_to_50: usize,
    #[arg(long, default_value_t = 45)]
    pub cascade_threshold_50_to_100: usize,
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pub split_long_lines: bool,
    #[arg(long, default_value_t = 80)]
    pub split_long_line_char_threshold: usize,
    #[arg(long, default_value = "false", value_parser = clap::value_parser!(bool))]
    pub quality_boost: bool,
    #[arg(long, default_value_t = 0.03)]
    pub quality_boost_min_delta: f32,
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pub structure_rules: bool,
    /// Apply the upstream character inclusion mapping to the output.
    #[arg(long)]
    pub character_inclusion: bool,
    #[arg(long)]
    pub rule_pack: Option<PathBuf>,
    #[arg(long)]
    pub output_txt: Option<PathBuf>,
    /// Save optional page-stage diagnostics without changing TXT output.
    #[arg(long)]
    pub trace_json: Option<PathBuf>,
    #[arg(long)]
    pub output_docx: Option<PathBuf>,
    #[arg(long)]
    pub post_dict: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct MockPageArgs {
    #[arg(long)]
    pub image: PathBuf,
    #[arg(long)]
    pub output_dir: PathBuf,
    #[arg(long)]
    pub output_stem: Option<String>,
    #[arg(long)]
    pub line_text: Option<String>,
    #[arg(long)]
    pub line_count: Option<usize>,
    #[arg(long)]
    pub line_confidence: Option<f32>,
    #[arg(long, value_enum)]
    pub line_orientation: Option<LineOrientation>,
}

#[derive(Clone, Debug, ValueEnum)]
pub enum LineOrientation {
    Vertical,
    Horizontal,
}
