//! Possible secrets: a small pattern list that highlights, and never blocks (ADR 0059).
//!
//! A finding names the line and a short label. It never carries the matched value.

/// The largest file read for possible secrets, in bytes.
pub const MAX_SCANNED_BYTES: u64 = 1024 * 1024;
/// The most findings kept for one file.
pub const MAX_FINDINGS: usize = 20;
/// The shortest value after `KEY=`, `TOKEN=`, `SECRET=` or `PASSWORD=` that counts as long.
pub const MIN_ASSIGNED_CHARS: usize = 16;

/// One possible secret.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Finding {
    /// The 1-based line number.
    pub line: u32,
    /// What kind of secret it may be, such as "GitHub token". Never the value.
    pub label: String,
}

/// Whether bytes look like text worth reading: no NUL in the first 8 KiB.
#[must_use]
pub fn looks_like_text(bytes: &[u8]) -> bool {
    !bytes[..bytes.len().min(8192)].contains(&0)
}

/// The possible secrets in `bytes`, at most [`MAX_FINDINGS`], one per line. Binary content has
/// none.
#[must_use]
pub fn scan(bytes: &[u8]) -> Vec<Finding> {
    if !looks_like_text(bytes) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(bytes);
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if findings.len() >= MAX_FINDINGS {
            break;
        }
        if let Some(label) = check_line(line) {
            findings.push(Finding {
                line: u32::try_from(index + 1).unwrap_or(u32::MAX),
                label,
            });
        }
    }
    findings
}

/// The label of the first possible secret on one line.
#[must_use]
pub fn check_line(line: &str) -> Option<String> {
    if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----") {
        return Some("Private key".to_owned());
    }
    for token in line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
        if let Some(label) = token_label(token) {
            return Some(label.to_owned());
        }
    }
    assignment(line).map(|name| format!("Long value for {name}"))
}

/// The kind of a token with a well-known prefix.
fn token_label(token: &str) -> Option<&'static str> {
    let rest_after = |prefix: &str| token.strip_prefix(prefix);
    let alnum = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric());
    let word = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let mixed = |text: &str| {
        text.bytes().any(|b| b.is_ascii_digit()) && text.bytes().any(|b| b.is_ascii_alphabetic())
    };
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if let Some(rest) = rest_after(prefix)
            && rest.len() >= 30
            && alnum(rest)
        {
            return Some("GitHub token");
        }
    }
    if let Some(rest) = rest_after("github_pat_")
        && rest.len() >= 20
        && word(rest)
    {
        return Some("GitHub token");
    }
    if let Some(rest) = rest_after("glpat-")
        && rest.len() >= 20
    {
        return Some("GitLab token");
    }
    if let Some(rest) = rest_after("sk-")
        && rest.len() >= 20
        && mixed(rest)
    {
        return Some("Secret key (sk-)");
    }
    for prefix in ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"] {
        if let Some(rest) = rest_after(prefix)
            && rest.len() >= 10
            && mixed(rest)
        {
            return Some("Slack token");
        }
    }
    for prefix in ["AKIA", "ASIA"] {
        if let Some(rest) = rest_after(prefix)
            && rest.len() == 16
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Some("AWS access key ID");
        }
    }
    if let Some(rest) = rest_after("AIza")
        && rest.len() == 35
    {
        return Some("Google API key");
    }
    None
}

/// The variable name of a `…KEY=`, `…TOKEN=`, `…SECRET=` or `…PASSWORD=` assignment with a long
/// literal value on this line. The name match is a case-insensitive suffix; spaces around `=`
/// and quotes around the value are allowed. Comparisons (`==`, `!=`, `<=`, `>=`) and values that
/// refer to something else (`$VAR`, `${…}`, `<placeholder>`, `{{ … }}`) do not count. Nor does
/// an unquoted value that reads as code, such as `idempotencyKeyFor(stage)` (see
/// [`is_code_expression`]); a quoted value is always a literal.
fn assignment(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    for (at, _) in line.match_indices('=') {
        if bytes.get(at + 1) == Some(&b'=')
            || at
                .checked_sub(1)
                .and_then(|before| bytes.get(before))
                .is_some_and(|b| b"=!<>".contains(b))
        {
            continue;
        }
        let name_end = line[..at].trim_end().len();
        let name_start = line[..name_end]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(0, |found| found + 1);
        let name = &line[name_start..name_end];
        let upper = name.to_ascii_uppercase();
        if name.is_empty()
            || !["KEY", "TOKEN", "SECRET", "PASSWORD"]
                .iter()
                .any(|suffix| upper.ends_with(suffix))
        {
            continue;
        }
        let value = line[at + 1..].trim_start();
        let quoted = value.starts_with(['"', '\'', '`']);
        let value = value.trim_start_matches(['"', '\'', '`']);
        let value: &str = value
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ';' | ','))
            .next()
            .unwrap_or("");
        if value.chars().count() < MIN_ASSIGNED_CHARS
            || (!quoted && is_code_expression(value))
            || value.starts_with(['$', '<', '%'])
            || value.contains("{{")
            || value.contains("process.env")
            || value.contains("os.environ")
            || value
                .chars()
                .all(|c| c == value.chars().next().unwrap_or(' '))
        {
            continue;
        }
        return Some(name.chars().take(40).collect());
    }
    None
}

/// Whether an unquoted value reads as code rather than a literal:
/// - a call or an index on a name or dotted path, such as `idempotencyKeyFor(stage)` or
///   `entries[index]`. The `(` or `[` must follow a name, so a password such as
///   `Tr0ub4dor(&)3xyzzy` still counts;
/// - a name or dotted path that looks like an identifier: it has a `.`, an `_` between letters, or
///   a lower-case letter followed by an upper-case one, such as `config.apiKey`, `buildKey`,
///   `DEFAULT_KEY_NAME` or `derive_lookup_key`. A name here has letters and `_` only.
///
/// A run of letters with none of those, such as `supersecretadminpassword`, still counts, and so
/// does anything with a digit, such as `abcdefghijklmnop1234` or a JWT.
fn is_code_expression(value: &str) -> bool {
    let name = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && part.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
    };
    let path = |text: &str| text.split('.').all(name);
    if let Some(at) = value.find(['(', '[']) {
        return path(&value[..at]);
    }
    if value.contains(')') || !path(value) {
        return false;
    }
    let bytes = value.as_bytes();
    value.contains('.')
        || bytes
            .windows(3)
            .any(|w| w[0].is_ascii_alphabetic() && w[1] == b'_' && w[2].is_ascii_alphabetic())
        || bytes
            .windows(2)
            .any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(line: &str) -> Option<String> {
        check_line(line)
    }

    #[test]
    fn well_known_token_prefixes_are_found() {
        let cases = [
            (format!("token: ghp_{}", "a1".repeat(18)), "GitHub token"),
            (
                format!("GH=github_pat_{}", "A_9".repeat(10)),
                "GitHub token",
            ),
            (format!("gho_{}", "Z".repeat(36)), "GitHub token"),
            (format!("glpat-{}", "x".repeat(20)), "GitLab token"),
            (
                format!("key = \"sk-{}\"", "proj-Ab3".repeat(4)),
                "Secret key (sk-)",
            ),
            (
                format!("sk-ant-api03-{}", "aB9".repeat(10)),
                "Secret key (sk-)",
            ),
            ("xoxb-1234567890-abcdefghij".to_owned(), "Slack token"),
            ("xoxp-12345-67890-abcdef".to_owned(), "Slack token"),
            (
                "aws_access_key_id = AKIAIOSFODNN7EXAMPLE".to_owned(),
                "AWS access key ID",
            ),
            (format!("AIza{}", "S".repeat(35)), "Google API key"),
        ];
        for (line, expected) in cases {
            assert_eq!(label(&line).as_deref(), Some(expected), "{line}");
        }
    }

    #[test]
    fn private_key_headers_are_found() {
        for line in [
            "-----BEGIN PRIVATE KEY-----",
            "-----BEGIN RSA PRIVATE KEY-----",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "  -----BEGIN EC PRIVATE KEY-----  ",
        ] {
            assert_eq!(label(line).as_deref(), Some("Private key"), "{line}");
        }
        assert_eq!(label("-----BEGIN PUBLIC KEY-----"), None);
        assert_eq!(label("-----BEGIN CERTIFICATE-----"), None);
    }

    #[test]
    fn assignments_of_long_values_to_secret_names_are_found() {
        for (line, name) in [
            ("API_KEY=abcdefghijklmnop1234", "API_KEY"),
            (
                "export GITHUB_TOKEN=\"0123456789abcdef0123\"",
                "GITHUB_TOKEN",
            ),
            ("client_secret = 'Zm9vYmFyYmF6cXV4cXV1eA'", "client_secret"),
            ("DB_PASSWORD=correct-horse-battery-staple", "DB_PASSWORD"),
            ("apiKey=0123456789abcdefXYZ", "apiKey"),
        ] {
            assert_eq!(
                label(line),
                Some(format!("Long value for {name}")),
                "{line}"
            );
        }
    }

    #[test]
    fn ordinary_text_and_placeholders_are_not_secrets() {
        for line in [
            "API_KEY=short",
            "API_KEY=",
            "API_KEY=$API_KEY_FROM_ENVIRONMENT",
            "TOKEN=${GITHUB_TOKEN_VALUE_HERE}",
            "PASSWORD=<your-password-goes-here>",
            "SECRET={{ secrets.deploy_secret_value }}",
            "API_KEY=process.env.API_KEY_VALUE",
            "API_KEY=xxxxxxxxxxxxxxxxxxxxxxxx",
            "if TOKEN == expected_token_value_long:",
            "if (token != previousTokenValueLonger) {",
            "USERNAME=someone-with-a-long-username",
            "Use the sk-learn library with sklearn-compatible estimators",
            "task-management-system-for-teams-and-agents",
            "ghp_short",
            "AKIA is the AWS prefix",
            "The Agent reads skills through Ports.",
            "",
        ] {
            assert_eq!(label(line), None, "{line}");
        }
    }

    #[test]
    fn unquoted_code_expressions_are_not_secrets() {
        for line in [
            "const key = idempotencyKeyFor(stage);",
            "  idempotencyKey = buildKey(parts)",
            "let idempotencyKey = buildKey(parts, options);",
            "const cacheKey = this.cacheKeyFor(request)",
            "const sortKey = entries[index].sortKeyValue;",
            "const key = config.secrets.primaryApiKey",
            "const apiKey = settings.integrationApiKey;",
            "const token = someVeryLongIdentifierName;",
            "const primaryKey = DEFAULT_PRIMARY_KEY_NAME",
            "self.session_token = make_session_token(user)",
            "lookup_key = derive_lookup_key_from_request",
        ] {
            assert_eq!(label(line), None, "{line}");
        }
    }

    #[test]
    fn quoted_literals_and_unquoted_env_values_are_still_found() {
        for (line, name) in [
            ("const apiKey = \"abcdefghijklmnopqrstuvwx\";", "apiKey"),
            ("const apiKey = 'Zm9vYmFyYmF6cXV4cXV1eA';", "apiKey"),
            ("const token = `abcdefghijklmnopqrstuvwx`;", "token"),
            ("TOKEN=\"abcdefghijklmnopqrstuv1234\"", "TOKEN"),
            ("API_KEY=abcdefghijklmnop1234", "API_KEY"),
            (
                "SESSION_TOKEN=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJl",
                "SESSION_TOKEN",
            ),
            ("DB_PASSWORD=Tr0ub4dor(&)3xyzzy", "DB_PASSWORD"),
            ("ADMIN_PASSWORD=supersecretadminpassword", "ADMIN_PASSWORD"),
        ] {
            assert_eq!(
                label(line),
                Some(format!("Long value for {name}")),
                "{line}"
            );
        }
        // Well-known prefixes are unaffected by the code rule.
        assert_eq!(
            label(&format!("const apiKey = \"sk-{}\";", "proj-Ab3".repeat(4))).as_deref(),
            Some("Secret key (sk-)")
        );
        assert_eq!(
            label("const id = AKIAIOSFODNN7EXAMPLE;").as_deref(),
            Some("AWS access key ID")
        );
    }

    #[test]
    fn findings_name_the_line_and_never_the_value() {
        let secret = format!("ghp_{}", "q7".repeat(20));
        let text =
            format!("# Notes\n\nGH_TOKEN={secret}\nnothing here\n-----BEGIN PRIVATE KEY-----\n");
        let findings = scan(text.as_bytes());
        assert_eq!(
            findings,
            [
                Finding {
                    line: 3,
                    label: "GitHub token".to_owned()
                },
                Finding {
                    line: 5,
                    label: "Private key".to_owned()
                },
            ]
        );
        let json = serde_json::to_string(&findings).unwrap();
        assert!(!json.contains(&secret));
        assert!(!json.contains("q7q7"));
    }

    #[test]
    fn binary_files_have_no_findings_and_findings_are_bounded() {
        let mut binary = b"-----BEGIN PRIVATE KEY-----\n".to_vec();
        binary.push(0);
        assert!(scan(&binary).is_empty());

        let many = "-----BEGIN PRIVATE KEY-----\n".repeat(MAX_FINDINGS + 5);
        assert_eq!(scan(many.as_bytes()).len(), MAX_FINDINGS);
    }
}
