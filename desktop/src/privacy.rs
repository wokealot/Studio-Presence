//! Decides what may leave the machine. Everything here is pure so the rules
//! can be tested exhaustively; `presence` calls into it before any text is
//! rendered, which is why templates can never reach a hidden value.

use crate::config::{ListMode, Privacy, ProjectRule, RuleAction};
use crate::protocol::PlaceInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectDecision {
    /// Share details, optionally under a different name.
    Show { alias: Option<String> },
    /// Share only that a private project is being worked on.
    Private,
    /// Share nothing at all while this project is selected.
    Hide,
}

/// Case-insensitive wildcard match: `*` is any run of characters, `?` is one.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.trim().chars().flat_map(char::to_lowercase).collect();
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn rule_matches(rule: &ProjectRule, place: &PlaceInfo) -> bool {
    let pattern = rule.pattern.trim();
    if let Some(id) = pattern.strip_prefix("id:") {
        return match id.trim().parse::<u64>() {
            Ok(id) if id != 0 => id == place.place_id || id == place.game_id,
            _ => false,
        };
    }
    [place.project_name.as_deref(), place.place_name.as_deref()].into_iter().flatten().any(|name| glob_match(pattern, name))
}

pub fn project_decision(privacy: &Privacy, place: &PlaceInfo) -> ProjectDecision {
    let matched = privacy.project_rules.iter().find(|rule| rule_matches(rule, place));
    let mut decision = match matched {
        Some(rule) => match rule.action {
            RuleAction::Show => ProjectDecision::Show { alias: rule.alias.clone() },
            RuleAction::Private => ProjectDecision::Private,
            RuleAction::Hide => ProjectDecision::Hide,
        },
        None => match privacy.list_mode {
            ListMode::Blocklist => ProjectDecision::Show { alias: None },
            ListMode::Allowlist => ProjectDecision::Private,
        },
    };
    if privacy.hide_unpublished && !place.published() && matches!(decision, ProjectDecision::Show { .. }) {
        decision = ProjectDecision::Private;
    }
    decision
}

pub fn script_excluded(privacy: &Privacy, name: Option<&str>, path: Option<&str>) -> bool {
    privacy
        .script_exclusions
        .iter()
        .any(|pattern| name.is_some_and(|n| glob_match(pattern, n)) || path.is_some_and(|p| glob_match(pattern, p)))
}

/// Parses the rule editor text: one rule per line.
///
/// `Name = Alias` shows a project under another name, `private: Name` and
/// `hide: Name` restrict it, `show: Name` (or a bare name) allows it.
pub fn parse_project_rules(text: &str) -> Vec<ProjectRule> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let lower = line.to_lowercase();
            let (action, rest) = if lower.starts_with("private:") {
                (RuleAction::Private, &line[8..])
            } else if lower.starts_with("hide:") {
                (RuleAction::Hide, &line[5..])
            } else if lower.starts_with("show:") {
                (RuleAction::Show, &line[5..])
            } else {
                (RuleAction::Show, line)
            };
            let (pattern, alias) = match rest.split_once('=') {
                Some((pattern, alias)) if action == RuleAction::Show => (pattern, Some(alias.trim().to_owned())),
                _ => (rest, None),
            };
            let pattern = pattern.trim();
            if pattern.is_empty() {
                return None;
            }
            Some(ProjectRule { pattern: pattern.to_owned(), action, alias: alias.filter(|a| !a.is_empty()) })
        })
        .collect()
}

pub fn format_project_rules(rules: &[ProjectRule]) -> String {
    let mut text = String::new();
    for rule in rules {
        match (&rule.action, &rule.alias) {
            (RuleAction::Show, Some(alias)) => text.push_str(&format!("{} = {}", rule.pattern, alias)),
            (RuleAction::Show, None) => text.push_str(&format!("show: {}", rule.pattern)),
            (RuleAction::Private, _) => text.push_str(&format!("private: {}", rule.pattern)),
            (RuleAction::Hide, _) => text.push_str(&format!("hide: {}", rule.pattern)),
        }
        text.push_str("\r\n");
    }
    text
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn place(name: &str, id: u64) -> PlaceInfo {
        PlaceInfo { place_name: Some(name.to_owned()), project_name: None, place_id: id, game_id: 0 }
    }

    #[test]
    fn glob_matching() {
        assert!(glob_match("commission*", "Commission - Client A"));
        assert!(glob_match("*secret*", "My SECRET game"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "abbc"));
        assert!(glob_match("*", ""));
        assert!(glob_match("Ünï*", "ünïcode"));
        assert!(!glob_match("abc", "abcd"));
    }

    #[test]
    fn blocklist_and_allowlist() {
        let mut privacy = Privacy::default();
        privacy.project_rules = parse_project_rules("private: Commission*\nhide: Client*\nAnime RPG = Project A\nid:42");
        assert_eq!(project_decision(&privacy, &place("Commission 3", 1)), ProjectDecision::Private);
        assert_eq!(project_decision(&privacy, &place("Client X", 1)), ProjectDecision::Hide);
        assert_eq!(project_decision(&privacy, &place("Anime RPG", 1)), ProjectDecision::Show { alias: Some("Project A".into()) });
        assert_eq!(project_decision(&privacy, &place("Other", 1)), ProjectDecision::Show { alias: None });
        privacy.list_mode = ListMode::Allowlist;
        assert_eq!(project_decision(&privacy, &place("Other", 1)), ProjectDecision::Private);
        assert_eq!(project_decision(&privacy, &place("Whatever", 42)), ProjectDecision::Show { alias: None });
    }

    #[test]
    fn unpublished_projects_can_be_forced_private() {
        let mut privacy = Privacy::default();
        privacy.hide_unpublished = true;
        assert_eq!(project_decision(&privacy, &place("New", 0)), ProjectDecision::Private);
        assert_eq!(project_decision(&privacy, &place("Live", 7)), ProjectDecision::Show { alias: None });
    }

    #[test]
    fn rule_text_round_trips() {
        let rules = parse_project_rules("private: A*\nhide: B\nC = D\nshow: E\n\n# note");
        assert_eq!(rules.len(), 4);
        assert_eq!(parse_project_rules(&format_project_rules(&rules)), rules);
    }

    #[test]
    fn script_exclusions_match_name_or_path() {
        let mut privacy = Privacy::default();
        privacy.script_exclusions = vec!["*AntiCheat*".into(), "ServerStorage.Secrets.*".into()];
        assert!(script_excluded(&privacy, Some("AntiCheatCore"), None));
        assert!(script_excluded(&privacy, Some("Keys"), Some("ServerStorage.Secrets.Keys")));
        assert!(!script_excluded(&privacy, Some("Combat"), Some("ServerScriptService.Combat")));
    }
}
