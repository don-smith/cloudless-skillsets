//! Which files are scripts (ADR 0059): executable files, and files whose extension is on the
//! list, whatever their mode.

use std::path::Path;

/// The extensions that make a file a script, compared without regard to case.
pub const SCRIPT_EXTENSIONS: [&str; 17] = [
    "sh", "bash", "zsh", "fish", "py", "rb", "pl", "js", "mjs", "cjs", "ts", "mts", "cts", "ps1",
    "bat", "cmd", "exe",
];

/// Whether the file at `path` (relative, `/`-separated) is a script.
#[must_use]
pub fn is_script(path: &str, executable: bool) -> bool {
    executable
        || Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                SCRIPT_EXTENSIONS
                    .iter()
                    .any(|listed| extension.eq_ignore_ascii_case(listed))
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_extension_is_a_script() {
        for extension in SCRIPT_EXTENSIONS {
            assert!(
                is_script(&format!("tools/run.{extension}"), false),
                "{extension}"
            );
        }
        assert!(is_script("Setup.PS1", false));
        assert!(is_script("INSTALL.BAT", false));
    }

    #[test]
    fn an_executable_file_is_a_script_whatever_its_name() {
        assert!(is_script("bin/tool", true));
        assert!(is_script("notes.md", true));
    }

    #[test]
    fn other_files_are_not_scripts() {
        for path in [
            "README.md",
            "skills/plan/SKILL.md",
            "data.json",
            "styles.css",
            "Makefile",
            "types.d.tsx",
            "archive.tar.gz",
            ".sh",
            "sh",
            "notes.sh.txt",
            "image.png",
        ] {
            assert!(!is_script(path, false), "{path}");
        }
    }
}
