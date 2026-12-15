use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub(crate) struct Template {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) description: String,
    #[serde(rename = "code")]
    pub(crate) source: String,
}

pub(crate) fn templates() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../src/features/infographic/infographicTemplates.json"
        ))
        .expect("valid built-in infographic templates")
    })
}
