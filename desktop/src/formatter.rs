//! Presence text templates.
//!
//! A template is plain text with `{placeholder}` tokens. Rendering never
//! shows a raw token: a placeholder without a value removes the smallest
//! enclosing piece of text (a bracket group, a comma-separated piece, or a
//! separator-delimited segment), and leftover separators are tidied up.

/// Placeholder names with the description shown in the reference panel.
pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("project", "Project name, or its alias"),
    ("place", "Place name from the Studio title bar"),
    ("script", "Script name with the chosen extension"),
    ("script_name", "Script name without an extension"),
    ("script_location", "Script name followed by the visible cursor position"),
    ("script_type", "Script, LocalScript or ModuleScript"),
    ("script_path", "Location of the script in the hierarchy"),
    ("extension", "The chosen file extension"),
    ("language", "Luau"),
    ("line", "Cursor line"),
    ("column", "Cursor column"),
    ("total_lines", "Number of lines in the script"),
    ("line_percentage", "How far through the script the cursor is"),
    ("activity", "What you are doing, in words"),
    ("mode", "Editing, Viewing, Building, Playtesting or Idle"),
    ("container", "Service you are building in"),
    ("published_status", "Published or Unpublished"),
];

const SEPARATORS: &[&str] = &[" | ", " \u{2022} ", " \u{b7} ", " \u{2014} ", " \u{2013} ", " - "];

/// Values available to a template. A name that was never set, or was set to
/// an empty string, counts as unavailable.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Fields {
    values: Vec<(&'static str, String)>,
}

impl Fields {
    pub fn set(&mut self, name: &'static str, value: Option<String>) {
        self.values.retain(|(existing, _)| *existing != name);
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            self.values.push((name, value));
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|(existing, _)| *existing == name).map(|(_, value)| value.as_str())
    }
}

pub fn render(template: &str, fields: &Fields) -> String {
    let mut output = String::with_capacity(template.len() + 16);
    let mut pending_separator: Option<&str> = None;
    for (separator, segment) in split_segments(template) {
        let Some(text) = render_segment(segment, fields) else {
            continue;
        };
        if !output.is_empty() {
            output.push_str(separator.or(pending_separator).unwrap_or(" "));
        }
        output.push_str(&text);
        pending_separator = separator;
    }
    tidy(&output)
}

/// Splits on the known separators, pairing each segment with the separator before it.
fn split_segments(template: &str) -> Vec<(Option<&'static str>, &str)> {
    let mut segments = Vec::new();
    let mut rest = template;
    let mut before: Option<&'static str> = None;
    loop {
        let next = SEPARATORS.iter().filter_map(|sep| rest.find(sep).map(|at| (at, *sep))).min_by_key(|(at, _)| *at);
        match next {
            Some((at, sep)) => {
                segments.push((before, &rest[..at]));
                rest = &rest[at + sep.len()..];
                before = Some(sep);
            }
            None => {
                segments.push((before, rest));
                return segments;
            }
        }
    }
}

fn render_segment(segment: &str, fields: &Fields) -> Option<String> {
    let without_groups = resolve_groups(segment, fields);
    let mut pieces: Vec<String> = Vec::new();
    for piece in without_groups.split(", ") {
        if let Some(text) = substitute(piece, fields) {
            if !text.trim().is_empty() {
                pieces.push(text);
            }
        }
    }
    if pieces.is_empty() {
        None
    } else {
        Some(pieces.join(", "))
    }
}

/// Renders `(...)` and `[...]` groups, deleting a group whose placeholders are unavailable.
fn resolve_groups(segment: &str, fields: &Fields) -> String {
    let mut output = String::with_capacity(segment.len());
    let mut rest = segment;
    while let Some(open) = rest.find(['(', '[']) {
        let close_char = if rest.as_bytes()[open] == b'(' { ')' } else { ']' };
        let Some(length) = rest[open..].find(close_char) else {
            break;
        };
        let inner = &rest[open + 1..open + length];
        output.push_str(&rest[..open]);
        match substitute(inner, fields) {
            Some(text) if !text.trim().is_empty() => {
                output.push_str(&rest[open..open + 1]);
                output.push_str(&escape_braces(&text));
                output.push(close_char);
            }
            _ => {
                let trimmed = output.trim_end().len();
                output.truncate(trimmed);
            }
        }
        rest = &rest[open + length + 1..];
    }
    output.push_str(rest);
    output
}

/// Already-substituted text must not be parsed for placeholders a second time.
fn escape_braces(text: &str) -> String {
    text.replace('{', "\u{1}").replace('}', "\u{2}")
}

fn unescape_braces(text: &str) -> String {
    text.replace('\u{1}', "{").replace('\u{2}', "}")
}

/// Replaces placeholders. Returns `None` when any placeholder has no value.
fn substitute(piece: &str, fields: &Fields) -> Option<String> {
    let mut output = String::with_capacity(piece.len() + 16);
    let mut rest = piece;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = after[..close].trim();
                output.push_str(&escape_braces(fields.get(name)?));
                rest = &after[close + 1..];
            }
            None => {
                rest = after;
            }
        }
    }
    output.push_str(rest);
    Some(output)
}

fn tidy(text: &str) -> String {
    let unescaped = unescape_braces(text);
    let mut output = String::with_capacity(unescaped.len());
    let mut last_space = true;
    for c in unescaped.chars() {
        if c.is_whitespace() {
            if !last_space {
                output.push(' ');
            }
            last_space = true;
        } else {
            output.push(c);
            last_space = false;
        }
    }
    output
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '|' | ',' | '\u{2022}' | '\u{b7}' | '\u{2014}' | '\u{2013}'))
        .trim_end_matches(':')
        .trim()
        .to_owned()
}

/// Shortens text to at most `max` characters, ending in an ellipsis when cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let keep = max.saturating_sub(1);
    let mut output: String = text.chars().take(keep).collect();
    let trimmed = output.trim_end().len();
    output.truncate(trimmed);
    output.push('\u{2026}');
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(pairs: &[(&'static str, &str)]) -> Fields {
        let mut fields = Fields::default();
        for (name, value) in pairs {
            fields.set(name, Some((*value).to_owned()));
        }
        fields
    }

    #[test]
    fn renders_all_values() {
        let f = fields(&[("line", "148"), ("column", "24"), ("project", "Anime RPG")]);
        assert_eq!(render("{line}:{column} | {project}", &f), "148:24 | Anime RPG");
    }

    #[test]
    fn drops_missing_pieces_and_separators() {
        let f = fields(&[("line", "148")]);
        assert_eq!(render("{line}:{column} | {project}", &f), "", "a half-known position is dropped, not shown as 148:");
        assert_eq!(render("Ln {line}, Col {column} | {project}", &f), "Ln 148");
        let f = fields(&[("project", "Anime RPG")]);
        assert_eq!(render("{line}:{column} | {project}", &f), "Anime RPG");
        assert_eq!(render("{line}:{column} | {project}", &Fields::default()), "");
    }

    #[test]
    fn drops_bracket_groups() {
        let f = fields(&[("script", "Combat.luau")]);
        assert_eq!(render("{script} ({line}/{total_lines})", &f), "Combat.luau");
        let f = fields(&[("script", "Combat.luau"), ("line", "3"), ("total_lines", "9")]);
        assert_eq!(render("{script} ({line}/{total_lines})", &f), "Combat.luau (3/9)");
    }

    #[test]
    fn never_shows_raw_placeholders() {
        let f = fields(&[("project", "Game")]);
        for template in ["{unknown}", "Editing {script}", "{nil} | {null}", "x {project} {oops}"] {
            let out = render(template, &f);
            assert!(!out.contains('{') && !out.contains('}'), "{out}");
            assert!(!out.contains("nil") && !out.contains("null"), "{out}");
        }
    }

    #[test]
    fn values_containing_braces_are_not_reinterpreted() {
        let f = fields(&[("script", "{project}"), ("project", "Secret")]);
        assert_eq!(render("Editing {script}", &f), "Editing {project}");
        assert_eq!(render("A ({script})", &f), "A ({project})");
    }

    #[test]
    fn keeps_literal_text_and_middle_separators() {
        let f = fields(&[("script_type", "ModuleScript"), ("project", "Game")]);
        assert_eq!(render("{script_type} | Line {line} of {total_lines} | {project}", &f), "ModuleScript | Game");
        assert_eq!(render("Working in Studio", &f), "Working in Studio");
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(truncate("héllo wörld", 6), "héllo\u{2026}");
        assert_eq!(truncate("短い名前のスクリプト", 4), "短い名\u{2026}");
        assert_eq!(truncate("abc", 3), "abc");
    }
}
