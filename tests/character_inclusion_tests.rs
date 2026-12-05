use clap::Parser;
use ndlocr_lite_rs::cli::{Cli, Command};
use ndlocr_lite_rs::output::character_inclusion::apply_character_inclusion;

#[test]
fn official_mapping_prefers_pairs_and_preserves_unmapped_characters() {
    assert_eq!(
        apply_character_inclusion("舊國の髙い體育館、Γγ α 😀"),
        "旧国の高い体育館、Ng α 😀"
    );
    assert_eq!(apply_character_inclusion("ΓγΓγ\n﨑"), "NgNg\n崎");
    assert_eq!(apply_character_inclusion(""), "");
}

#[test]
fn inclusion_is_an_explicit_output_option() {
    let Command::RecognizePage(default) =
        Cli::parse_from(["ocr", "recognize-page", "--image", "page.png"]).command
    else {
        panic!("expected page")
    };
    let Command::RecognizePage(enabled) = Cli::parse_from([
        "ocr",
        "recognize-page",
        "--image",
        "page.png",
        "--character-inclusion",
    ])
    .command
    else {
        panic!("expected page")
    };
    assert!(!default.page_options(None, None).character_inclusion);
    assert!(enabled.page_options(None, None).character_inclusion);

    let Command::Recognize(line) = Cli::parse_from([
        "ocr",
        "recognize",
        "--image",
        "line.png",
        "--character-inclusion",
    ])
    .command
    else {
        panic!("expected line")
    };
    assert!(line.character_inclusion);
}
