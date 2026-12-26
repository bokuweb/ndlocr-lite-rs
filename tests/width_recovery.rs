use ndlocr_lite_rs::postprocess::rule_pack::RulePack;
use std::path::Path;

#[test]
fn kanpo_width_pack_preserves_digits_and_lines() {
    let pack = RulePack::load_yaml(Path::new("docs/rule_pack.kanpo-width.yaml")).unwrap();
    let result = pack.apply(&["第12号(別紙)".into(), "3-45（東）".into()]);
    assert_eq!(result, ["第12号（別紙）", "3－45（東）"]);
    assert_eq!(pack.apply(&result), result);
}

#[test]
fn digit_width_is_opt_in() {
    use clap::Parser;
    use ndlocr_lite_rs::{
        PageOptions,
        cli::{Cli, Command},
    };
    assert!(!PageOptions::default().restore_digit_width);
    let Command::RecognizePage(args) = Cli::try_parse_from([
        "ocr",
        "recognize-page",
        "--image",
        "page.png",
        "--restore-digit-width",
    ])
    .unwrap()
    .command
    else {
        panic!("expected recognize-page")
    };
    assert!(args.restore_digit_width);
}
