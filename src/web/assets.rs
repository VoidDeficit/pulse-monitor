use std::sync::LazyLock;

use sha2::{Digest, Sha256};

pub const THEME_CSS: &str = include_str!("../../static/theme.css");
pub const PUBLIC_CSS: &str = include_str!("../../static/public.css");
pub const ADMIN_CSS: &str = include_str!("../../static/admin.css");
pub const PUBLIC_JS: &str = include_str!("../../static/public.js");
pub const ADMIN_JS: &str = include_str!("../../static/admin.js");
pub const FAVICON_SVG: &str = include_str!("../../static/favicon.svg");
pub const LOGO_SVG: &str = include_str!("../../static/logo.svg");

/// Cache-busting version derived from the embedded styles and scripts.
pub fn version() -> &'static str {
    static VERSION: LazyLock<String> = LazyLock::new(|| {
        let mut hasher = Sha256::new();
        for content in [
            THEME_CSS,
            PUBLIC_CSS,
            ADMIN_CSS,
            PUBLIC_JS,
            ADMIN_JS,
            FAVICON_SVG,
            LOGO_SVG,
        ] {
            hasher.update(content.as_bytes());
            hasher.update([0]);
        }
        hex::encode(&hasher.finalize()[..8])
    });
    VERSION.as_str()
}
