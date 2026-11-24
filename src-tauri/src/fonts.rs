//! Enumerate installed system font families for the Settings font picker.

use std::sync::OnceLock;

static FONTS: OnceLock<Vec<String>> = OnceLock::new();

#[cfg(target_os = "macos")]
fn query_system_fonts() -> Vec<String> {
    let Ok(out) = std::process::Command::new("osascript")
        .args([
            "-l",
            "JavaScript",
            "-e",
            "ObjC.import(\"AppKit\"); JSON.stringify(ObjC.deepUnwrap($.NSFontManager.sharedFontManager.availableFontFamilies))",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut fonts: Vec<String> = serde_json::from_slice(&out.stdout).unwrap_or_default();
    fonts.retain(|f| !f.starts_with('.'));
    fonts.sort();
    fonts.dedup();
    fonts
}

#[cfg(not(target_os = "macos"))]
fn query_system_fonts() -> Vec<String> {
    Vec::new()
}

/// Installed font family names on this machine, cached after the first call.
#[tauri::command]
pub fn system_fonts() -> Vec<String> {
    FONTS.get_or_init(query_system_fonts).clone()
}

/// The fonts a script sees: the installed ones, but in tests a list that is the same on every machine.
pub fn fonts_for_scripts() -> Vec<String> {
    if cfg!(test) {
        ["Agave", "Georgia", "Zapfino"].map(String::from).to_vec()
    } else {
        system_fonts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_system_fonts_without_hidden_dot_families() {
        let fonts = system_fonts();
        assert!(fonts.iter().all(|f| !f.starts_with('.')));
        if cfg!(target_os = "macos") {
            assert!(!fonts.is_empty());
        }
    }
}
