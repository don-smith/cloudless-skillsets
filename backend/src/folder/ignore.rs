//! Which paths of a skill set folder are ignored: the default rules plus the manifest's `ignore`
//! patterns, in a subset of gitignore syntax.
//!
//! The subset: one pattern per entry; `*` matches anything but `/`; `**` matches anything,
//! including `/`; a trailing `/` matches folders only; a leading `!` re-includes what an earlier
//! pattern ignored. A pattern with a `/` other than a trailing one is anchored at the folder root
//! (a leading `/` is dropped); one without matches a name at any depth. `\` makes the next
//! character literal. The last matching pattern wins, and a path inside an ignored folder stays
//! ignored, as in git.
//!
//! One rule cannot be undone: a file or folder named `.git`, in any case, is always ignored. A
//! manifest pattern such as `!.git/` is accepted but has no effect on it, so no revision carries
//! a git folder and nothing is ever written into one.

/// The rules every skill set has (ADR 0059).
pub const DEFAULT_IGNORES: [&str; 6] = [
    ".git/",
    "node_modules/",
    ".DS_Store",
    "*.log",
    ".env",
    ".env.*",
];

/// The name that is always ignored, in any case, and cannot be re-included.
const GIT: &str = ".git";

/// The most `ignore` patterns a manifest may hold.
pub const MAX_PATTERNS: usize = 100;
/// The longest one `ignore` pattern may be, in bytes.
pub const MAX_PATTERN_BYTES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Literal(u8),
    /// `*`: any run of bytes without `/`.
    Star,
    /// `**` not followed by `/`: any run of bytes.
    Any,
    /// `**/`: nothing, or any run of whole folders each ending in `/`.
    AnyFolders,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pattern {
    negate: bool,
    folder_only: bool,
    anchored: bool,
    tokens: Vec<Token>,
}

/// Why a manifest `ignore` pattern was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternError {
    Empty,
    TooLong,
    ControlCharacter,
}

/// The compiled rules for one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignore {
    patterns: Vec<Pattern>,
}

impl Ignore {
    /// The default rules followed by `extra`, which may re-include what a default ignores,
    /// except a `.git` file or folder: that stays ignored whatever `extra` says.
    ///
    /// # Errors
    ///
    /// Returns the first pattern of `extra` that cannot be used.
    pub fn new<S: AsRef<str>>(extra: &[S]) -> Result<Self, PatternError> {
        let mut patterns: Vec<Pattern> = DEFAULT_IGNORES
            .iter()
            .filter_map(|pattern| parse(pattern).ok().flatten())
            .collect();
        for pattern in extra {
            if let Some(pattern) = parse(pattern.as_ref())? {
                patterns.push(pattern);
            }
        }
        Ok(Self { patterns })
    }

    /// Only the default rules.
    #[must_use]
    pub fn defaults() -> Self {
        Self::new::<&str>(&[]).unwrap_or(Self {
            patterns: Vec::new(),
        })
    }

    /// Whether `rel` (relative to the root, `/`-separated) is ignored, including because a
    /// folder above it is.
    #[must_use]
    pub fn is_ignored(&self, rel: &str, is_folder: bool) -> bool {
        let mut end = 0;
        while let Some(slash) = rel[end..].find('/') {
            end += slash;
            if self.matches(&rel[..end], true) {
                return true;
            }
            end += 1;
        }
        self.matches(rel, is_folder)
    }

    /// Whether `rel` itself is ignored, assuming no folder above it is. A scan that never
    /// enters an ignored folder needs only this.
    #[must_use]
    pub fn matches(&self, rel: &str, is_folder: bool) -> bool {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if name.eq_ignore_ascii_case(GIT) {
            return true;
        }
        let mut ignored = false;
        for pattern in &self.patterns {
            if pattern.folder_only && !is_folder {
                continue;
            }
            let subject = if pattern.anchored { rel } else { name };
            if glob(&pattern.tokens, subject.as_bytes()) {
                ignored = !pattern.negate;
            }
        }
        ignored
    }
}

/// Checks one manifest pattern without compiling a matcher.
///
/// # Errors
///
/// Returns why the pattern cannot be used.
pub fn check_pattern(pattern: &str) -> Result<(), PatternError> {
    parse(pattern).map(|_| ())
}

/// `Ok(None)` for a comment (`#…`), which matches nothing.
fn parse(raw: &str) -> Result<Option<Pattern>, PatternError> {
    if raw.len() > MAX_PATTERN_BYTES {
        return Err(PatternError::TooLong);
    }
    if raw.chars().any(char::is_control) {
        return Err(PatternError::ControlCharacter);
    }
    let text = raw.trim_end_matches(' ');
    if text.starts_with('#') {
        return Ok(None);
    }
    let (negate, text) = match text.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (folder_only, text) = match text.strip_suffix('/') {
        Some(rest) if !rest.ends_with('\\') => (true, rest),
        _ => (false, text),
    };
    let anchored = text.contains('/');
    let text = text.strip_prefix('/').unwrap_or(text);
    if text.is_empty() {
        return Err(PatternError::Empty);
    }
    let bytes = text.as_bytes();
    let mut tokens = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if index + 1 < bytes.len() => {
                tokens.push(Token::Literal(bytes[index + 1]));
                index += 2;
            }
            b'*' if bytes.get(index + 1) == Some(&b'*') => {
                if bytes.get(index + 2) == Some(&b'/') {
                    tokens.push(Token::AnyFolders);
                    index += 3;
                } else {
                    tokens.push(Token::Any);
                    index += 2;
                }
                // `***` and longer behave as `**`.
                while bytes.get(index) == Some(&b'*') {
                    index += 1;
                }
            }
            b'*' => {
                tokens.push(Token::Star);
                index += 1;
            }
            byte => {
                tokens.push(Token::Literal(byte));
                index += 1;
            }
        }
    }
    Ok(Some(Pattern {
        negate,
        folder_only,
        anchored,
        tokens,
    }))
}

/// Matches `tokens` against all of `subject`, in time proportional to their product.
fn glob(tokens: &[Token], subject: &[u8]) -> bool {
    // reachable[s] = the first `t` tokens can match subject[..s].
    let mut reachable = vec![false; subject.len() + 1];
    reachable[0] = true;
    for token in tokens {
        let mut next = vec![false; subject.len() + 1];
        match token {
            Token::Literal(byte) => {
                for start in 0..subject.len() {
                    if reachable[start] && subject[start] == *byte {
                        next[start + 1] = true;
                    }
                }
            }
            Token::Star => {
                for start in 0..=subject.len() {
                    if !reachable[start] {
                        continue;
                    }
                    next[start] = true;
                    for end in start..subject.len() {
                        if subject[end] == b'/' {
                            break;
                        }
                        next[end + 1] = true;
                    }
                }
            }
            Token::Any => {
                if let Some(first) = reachable.iter().position(|&hit| hit) {
                    for slot in &mut next[first..] {
                        *slot = true;
                    }
                }
            }
            Token::AnyFolders => {
                if let Some(first) = reachable.iter().position(|&hit| hit) {
                    next[first] = true;
                    for end in first..subject.len() {
                        if subject[end] == b'/' {
                            next[end + 1] = true;
                        }
                    }
                }
            }
        }
        reachable = next;
    }
    reachable[subject.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignore(extra: &[&str]) -> Ignore {
        Ignore::new(extra).unwrap()
    }

    #[test]
    fn the_defaults_ignore_git_node_modules_logs_and_env_files() {
        let rules = Ignore::defaults();
        for (path, folder) in [
            (".git", true),
            ("node_modules", true),
            ("tools/node_modules", true),
            (".DS_Store", false),
            ("skills/a/.DS_Store", false),
            ("debug.log", false),
            ("logs/build.log", false),
            (".env", false),
            (".env.local", false),
            ("config/.env.production", false),
            (".git/config", false),
            ("node_modules/pkg/index.js", false),
            // A `.git` file (a linked worktree's) is ignored too, and `.git` in any case.
            (".git", false),
            (".GIT/config", false),
            ("a/.Git/x", false),
        ] {
            assert!(rules.is_ignored(path, folder), "{path}");
        }
        for (path, folder) in [
            (".gitignore", false),
            (".github", true),
            (".github/workflows/ci.yml", false),
            ("environment.md", false),
            ("my.env", false),
            ("log.txt", false),
            ("README.md", false),
        ] {
            assert!(!rules.is_ignored(path, folder), "{path}");
        }
    }

    #[test]
    fn manifest_patterns_follow_the_gitignore_subset() {
        let rules = ignore(&[
            "dist/",
            "/build",
            "*.tmp",
            "docs/**/draft.md",
            "cache/**",
            "a*/b",
        ]);
        assert!(rules.is_ignored("dist", true));
        assert!(rules.is_ignored("nested/dist/file.js", false));
        assert!(
            !rules.is_ignored("dist", false),
            "a trailing slash matches folders only"
        );
        assert!(rules.is_ignored("build", true));
        assert!(rules.is_ignored("build", false));
        assert!(
            !rules.is_ignored("nested/build", false),
            "a leading slash anchors"
        );
        assert!(rules.is_ignored("x.tmp", false));
        assert!(rules.is_ignored("deep/er/x.tmp", false));
        assert!(
            rules.is_ignored("docs/draft.md", false),
            "`**/` matches no folder too"
        );
        assert!(rules.is_ignored("docs/a/b/draft.md", false));
        assert!(!rules.is_ignored("other/draft.md", false));
        assert!(rules.is_ignored("cache/x", false));
        assert!(rules.is_ignored("cache/x/y/z", false));
        assert!(rules.is_ignored("abc/b", false));
        assert!(
            !rules.is_ignored("abc/x/b", false),
            "`*` never crosses a slash"
        );
    }

    #[test]
    fn negation_re_includes_unless_a_parent_folder_is_ignored() {
        let rules = ignore(&[
            "!keep.log",
            "secrets/",
            "!secrets/public.txt",
            "*.bin",
            "!important.bin",
        ]);
        assert!(!rules.is_ignored("keep.log", false));
        assert!(rules.is_ignored("other.log", false));
        assert!(
            rules.is_ignored("secrets/public.txt", false),
            "git cannot re-include inside an ignored folder"
        );
        assert!(!rules.is_ignored("important.bin", false));
        assert!(rules.is_ignored("other.bin", false));
        // The last match wins.
        let rules = ignore(&["!x.txt", "x.txt"]);
        assert!(rules.is_ignored("x.txt", false));
        // A manifest may re-include a default.
        assert!(!ignore(&["!.env.example"]).is_ignored(".env.example", false));
    }

    #[test]
    fn escapes_comments_and_star_runs() {
        let rules = ignore(&["# comment", "\\#literal", "\\!bang", "a/***b"]);
        assert!(!rules.is_ignored("# comment", false));
        assert!(rules.is_ignored("#literal", false));
        assert!(rules.is_ignored("!bang", false));
        assert!(rules.is_ignored("a/x/b", false));
        assert!(ignore(&["**"]).is_ignored("anything/at/all", false));
    }

    #[test]
    fn bad_patterns_are_refused() {
        assert_eq!(check_pattern(""), Err(PatternError::Empty));
        assert_eq!(check_pattern("!"), Err(PatternError::Empty));
        assert_eq!(check_pattern("/"), Err(PatternError::Empty));
        assert_eq!(check_pattern("a\nb"), Err(PatternError::ControlCharacter));
        assert_eq!(
            check_pattern(&"x".repeat(MAX_PATTERN_BYTES + 1)),
            Err(PatternError::TooLong)
        );
        assert!(check_pattern("ok/**").is_ok());
        assert!(Ignore::new(&["fine", ""]).is_err());
    }
}
