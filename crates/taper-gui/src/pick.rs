//! File dialog filters that let through every file they should.
//!
//! The dialogs match a filter's extensions in their own ways: the Linux
//! file chooser (through the desktop portal) compares them case by case, so
//! `COVER.JPG` hid behind a `jpg` filter, and macOS's open panel greyed
//! out a `.jpeg` picture behind the album art filter that lists `jpeg`. So every filter lists each extension in lower and upper
//! case and, on macOS, the pictures' type identifiers too (`public.jpeg`
//! takes any JPEG, `.jpg`, `.jpeg`, `.jpe` or `.JPG`), which the panel
//! matches by content type rather than by name.

/// A file dialog's filter, written so it matches however the extension is
/// spelled.
pub trait FilterExt {
    /// [`rfd::FileDialog::add_filter`] with [`extensions`].
    fn filter(self, name: &str, exts: &[&str]) -> Self;
}

impl FilterExt for rfd::FileDialog {
    fn filter(self, name: &str, exts: &[&str]) -> Self {
        self.add_filter(name, &extensions(exts))
    }
}

/// `exts` in lower and upper case (and, on macOS, the type identifiers of
/// the pictures among them), each once.
pub fn extensions(exts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    for e in exts {
        add(e.to_ascii_lowercase());
        add(e.to_ascii_uppercase());
    }
    if cfg!(target_os = "macos") {
        for e in exts {
            if let Some(uti) = picture_type(e) {
                add(uti.to_string());
            }
        }
    }
    out
}

/// macOS's type identifier for a picture extension.
fn picture_type(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" => Some("public.jpeg"),
        "png" => Some("public.png"),
        "gif" => Some("com.compuserve.gif"),
        "heic" => Some("public.heic"),
        "heif" => Some("public.heif"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_gets_through() {
        let e = extensions(crate::art::IMAGE_EXTENSIONS);
        for x in ["jpg", "JPG", "jpeg", "JPEG", "png", "PNG", "gif", "GIF"] {
            assert!(e.iter().any(|y| y == x), "{x} missing from {e:?}");
        }
        assert_eq!(e.iter().filter(|y| *y == "jpg").count(), 1);
        assert_eq!(cfg!(target_os = "macos"), e.iter().any(|y| y == "public.jpeg"));
        assert_eq!(extensions(&["cue"]), ["cue", "CUE"]);
    }
}
