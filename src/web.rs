use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn recognize_page_gray_u8(
    gray: &[u8],
    width: u32,
    height: u32,
    use_v2: Option<bool>,
    enable_tcy: Option<bool>,
    character_inclusion: Option<bool>,
) -> Result<String, JsValue> {
    static INITIALIZED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    INITIALIZED.get_or_init(|| {
        crate::infer::backend::set_backend(Box::new(crate::infer::web_backend::WebBackend))
            .expect("browser backend must initialize before inference");
    });
    let model_set = if use_v2.unwrap_or_default() {
        crate::cli::ModelSet::V2
    } else {
        crate::cli::ModelSet::V1
    };
    let options = crate::PageOptions {
        trace: true,
        enable_tcy: enable_tcy.unwrap_or_default(),
        character_inclusion: character_inclusion.unwrap_or_default(),
        ..crate::PageOptions::for_model_set(model_set)
    };
    crate::recognize_page_gray_u8(gray, width as usize, height as usize, &options)
        .and_then(|page| Ok(serde_json::to_string(&page.trace)?))
        .map_err(|error| JsValue::from_str(&format!("{error:#}")))
}
