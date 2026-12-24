//! The kinds of file the page tells apart, by the end of a file's name. What is inside a file is
//! never looked at: that would mean opening it.

use std::ffi::OsStr;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Pictures,
    Music,
    Videos,
    Documents,
    Archives,
    Email,
    Programs,
    Other,
}

impl Kind {
    pub const COUNT: usize = 8;

    /// In the page's order, which is also the chart's.
    pub const ALL: [Kind; Kind::COUNT] = [
        Kind::Pictures,
        Kind::Music,
        Kind::Videos,
        Kind::Documents,
        Kind::Archives,
        Kind::Email,
        Kind::Programs,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pictures => "Pictures",
            Kind::Music => "Music",
            Kind::Videos => "Videos",
            Kind::Documents => "Documents",
            Kind::Archives => "Compressed files",
            Kind::Email => "Email",
            Kind::Programs => "Programs",
            Kind::Other => "Other files",
        }
    }

    /// The name endings that make a file one of this kind, in lower case.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            Kind::Pictures => &[
                "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff", "webp",
                "heic", "heif", "avif", "jxl", "ico", "svg", "psd", "psb", "xcf", "raw", "dng",
                "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef",
                "tga", "wmf", "emf",
            ],
            Kind::Music => &[
                "mp3", "m4a", "m4b", "aac", "flac", "wav", "wma", "ogg", "oga", "opus", "ape",
                "aif", "aiff", "alac", "mid", "midi", "mka", "wv", "dsf", "dff", "ac3", "dts",
                "amr",
            ],
            // Not `ts`: more often a program's source text than a recording.
            Kind::Videos => &[
                "mp4", "m4v", "mkv", "avi", "mov", "wmv", "webm", "mpg", "mpeg", "mpe", "m2v",
                "m2ts", "mts", "vob", "flv", "f4v", "3gp", "3g2", "ogv", "asf", "divx", "rm",
                "rmvb", "wtv",
            ],
            Kind::Documents => &[
                "doc", "docx", "docm", "dot", "dotx", "xls", "xlsx", "xlsm", "xlsb", "xlt", "xltx",
                "ppt", "pptx", "pptm", "pps", "ppsx", "odt", "ods", "odp", "odg", "rtf", "txt",
                "pdf", "xps", "oxps", "epub", "mobi", "azw", "azw3", "djvu", "csv", "md", "tex",
                "one", "vsd", "vsdx", "pub", "wps", "pages", "numbers", "key",
            ],
            Kind::Archives => &[
                "zip", "zipx", "rar", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst",
                "lz", "lz4", "lzma", "lzh", "cab", "arj", "ace", "z", "sitx",
            ],
            Kind::Email => &[
                "pst", "ost", "eml", "emlx", "msg", "mbox", "mbx", "dbx", "nst", "wab",
            ],
            Kind::Programs => &[
                "exe",
                "dll",
                "sys",
                "msi",
                "msp",
                "msu",
                "msix",
                "msixbundle",
                "appx",
                "appxbundle",
                "ocx",
                "cpl",
                "scr",
                "com",
                "drv",
                "efi",
                "mui",
                "bat",
                "cmd",
                "ps1",
                "vbs",
                "jar",
                "apk",
            ],
            Kind::Other => &[],
        }
    }

    /// The kind of the file named `name`.
    pub fn of(name: &OsStr) -> Kind {
        let Some(end) = Path::new(name).extension().and_then(OsStr::to_str) else {
            return Kind::Other;
        };
        Kind::ALL
            .into_iter()
            .find(|k| k.endings().iter().any(|e| end.eq_ignore_ascii_case(e)))
            .unwrap_or(Kind::Other)
    }
}

/// Some of the kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kinds(u8);

impl Kinds {
    pub const NONE: Kinds = Kinds(0);
    pub const EVERY: Kinds = Kinds(u8::MAX);

    pub fn has(self, kind: Kind) -> bool {
        self.0 & (1 << kind as u8) != 0
    }

    pub fn set(&mut self, kind: Kind, on: bool) {
        let bit = 1 << kind as u8;
        self.0 = if on { self.0 | bit } else { self.0 & !bit };
    }

    pub fn is_empty(self) -> bool {
        self == Kinds::NONE
    }
}

impl FromIterator<Kind> for Kinds {
    fn from_iter<I: IntoIterator<Item = Kind>>(all: I) -> Kinds {
        let mut kinds = Kinds::NONE;
        for k in all {
            kinds.set(k, true);
        }
        kinds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_name_decides_in_any_case() {
        for (name, kind) in [
            ("a.jpg", Kind::Pictures),
            ("A.JPG", Kind::Pictures),
            ("song.Flac", Kind::Music),
            ("film.2026.mkv", Kind::Videos),
            ("letter.docx", Kind::Documents),
            ("all.tar.gz", Kind::Archives),
            ("mail.pst", Kind::Email),
            ("app.exe", Kind::Programs),
            ("main.ts", Kind::Other),
            ("noend", Kind::Other),
            (".jpg", Kind::Other),
            ("jpg", Kind::Other),
            ("a.", Kind::Other),
            ("a.jpg ", Kind::Other),
            ("", Kind::Other),
        ] {
            assert_eq!(Kind::of(OsStr::new(name)), kind, "{name:?}");
        }
    }

    #[test]
    fn an_ending_belongs_to_one_kind_and_is_in_lower_case() {
        let mut seen = std::collections::HashSet::new();
        for k in Kind::ALL {
            for e in k.endings() {
                assert!(seen.insert(*e), "{e} twice");
                assert_eq!(*e, e.to_lowercase());
            }
        }
    }

    #[test]
    fn kinds_are_a_set() {
        let mut k = Kinds::NONE;
        assert!(k.is_empty());
        k.set(Kind::Other, true);
        k.set(Kind::Music, true);
        assert!(k.has(Kind::Other) && k.has(Kind::Music) && !k.has(Kind::Email));
        k.set(Kind::Music, false);
        assert_eq!(k, [Kind::Other].into_iter().collect());
        assert_eq!(Kind::ALL.into_iter().collect::<Kinds>(), Kinds::EVERY);
    }
}
