//! What every page except Home contains. Each row is bound to a setting or an
//! action, so a control cannot exist without doing something.

use serde_json::{json, Value};
use studio_presence::brand;
use studio_presence::config::*;
use studio_presence::formatter::PLACEHOLDERS;
use studio_presence::privacy::{format_project_rules, parse_project_rules};
use studio_presence::protocol::{PROTOCOL_MAX, PROTOCOL_MIN};

pub const TOGGLE: i32 = 0;
pub const CHOICE: i32 = 1;
pub const TEXT: i32 = 2;
pub const BUTTON: i32 = 3;
pub const VALUE: i32 = 4;
pub const NOTE: i32 = 5;
pub const MULTILINE: i32 = 6;
pub const WIDE_TEXT: i32 = 7;
pub const PREVIEW: i32 = 8;
pub const CREDIT: i32 = 9;

pub const GOOD: i32 = 1;
pub const WARN: i32 = 2;
pub const BAD: i32 = 3;
pub const MUTED: i32 = 4;

type Set<T> = Box<dyn Fn(&mut Config, T)>;
pub type Rows = Vec<(Item, Option<Act>)>;

/// What a row does when it is used.
pub enum Act {
    Toggle(Set<bool>),
    Choice(Set<usize>),
    Text(Set<String>),
    /// Sends an action to the background app.
    Send(Value),
    /// Sends an action after the user confirms.
    Confirm(Value, &'static str),
    SendChoice(Box<dyn Fn(usize) -> Value>),
    SendToggle(Box<dyn Fn(bool) -> Value>),
    /// Sends an action, then opens another page.
    SendThenOpen(Value, &'static str),
}

#[derive(Clone, Default, PartialEq)]
pub struct Item {
    pub kind: i32,
    pub label: String,
    pub desc: String,
    pub on: bool,
    pub index: usize,
    pub options: Vec<String>,
    pub text: String,
    pub tone: i32,
    pub primary: bool,
    pub big: bool,
}

pub struct Page {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<(String, Rows)>,
}

impl Page {
    fn new(title: &str, subtitle: &str) -> Page {
        Page { title: title.into(), subtitle: subtitle.into(), sections: vec![(String::new(), Vec::new())] }
    }

    fn section(&mut self, title: &str) {
        if self.sections.last().is_some_and(|(_, rows)| rows.is_empty()) {
            self.sections.pop();
        }
        self.sections.push((title.into(), Vec::new()));
    }

    fn push(&mut self, item: Item, act: Option<Act>) {
        self.sections.last_mut().expect("a page always has a section").1.push((item, act));
    }

    fn note(&mut self, text: &str) {
        self.push(Item { kind: NOTE, label: text.into(), ..Item::default() }, None);
    }

    fn toggle(&mut self, label: &str, desc: &str, on: bool, act: Act) {
        self.push(Item { kind: TOGGLE, label: label.into(), desc: desc.into(), on, ..Item::default() }, Some(act));
    }

    fn choice(&mut self, label: &str, desc: &str, options: &[&str], index: usize, act: Act) {
        let options = options.iter().map(|o| (*o).to_owned()).collect();
        self.push(Item { kind: CHOICE, label: label.into(), desc: desc.into(), options, index, ..Item::default() }, Some(act));
    }

    fn text(&mut self, kind: i32, label: &str, desc: &str, text: String, set: impl Fn(&mut Config, String) + 'static) {
        self.push(Item { kind, label: label.into(), desc: desc.into(), text, ..Item::default() }, Some(Act::Text(Box::new(set))));
    }

    fn button(&mut self, label: &str, desc: &str, caption: &str, act: Act) {
        self.push(Item { kind: BUTTON, label: label.into(), desc: desc.into(), text: caption.into(), ..Item::default() }, Some(act));
    }

    fn value(&mut self, label: &str, text: impl Into<String>, tone: i32) {
        self.push(Item { kind: VALUE, label: label.into(), text: text.into(), tone, ..Item::default() }, None);
    }
}

fn send(action: &str) -> Act {
    Act::Send(json!({ "action": action }))
}

fn open(what: &str) -> Act {
    Act::Send(json!({ "action": "open", "what": what }))
}

macro_rules! tog {
    ($page:expr, $config:expr, $label:expr, $desc:expr, $($field:ident).+) => {
        $page.toggle($label, $desc, $config.$($field).+, Act::Toggle(Box::new(|c, v| c.$($field).+ = v)))
    };
}

macro_rules! pick {
    ($page:expr, $config:expr, $label:expr, $desc:expr, $ty:ident, $($field:ident).+) => {
        $page.choice($label, $desc, $ty::LABELS, $config.$($field).+.index(), Act::Choice(Box::new(|c, i| c.$($field).+ = $ty::from_index(i))))
    };
}

fn nearest(options: &[u32], current: u32) -> usize {
    options.iter().position(|o| *o == current).unwrap_or(options.len())
}

fn ago(unix: Option<u64>) -> String {
    match unix {
        None => "Never".into(),
        Some(then) => match unix_now().saturating_sub(then) {
            0..=4 => "Just now".into(),
            s @ 5..=59 => format!("{s} seconds ago"),
            s @ 60..=3599 => format!("{} min ago", s / 60),
            s => format!("{} h ago", s / 3600),
        },
    }
}

fn text_of(state: &Value, path: &[&str]) -> String {
    path.iter().fold(state, |value, key| &value[*key]).as_str().unwrap_or_default().to_owned()
}

fn tone_of(state: &Value, key: &str) -> i32 {
    state[key]["tone"].as_i64().unwrap_or(0) as i32
}

fn pairing_rows(page: &mut Page, state: &Value) {
    page.button(
        "Pair the Studio plugin",
        "Shows a six-digit code for five minutes. Type it into the Studio Presence panel in Studio.",
        "Show code",
        send("pair"),
    );
    let (text, tone, big) = match (state["pairing"]["code"].as_str(), state["paired"].as_bool().unwrap_or(false)) {
        (Some(code), _) if code.len() == 6 => {
            let left = state["pairing"]["seconds"].as_u64().unwrap_or(0);
            (format!("{} {}   ({}:{:02} left)", &code[..3], &code[3..], left / 60, left % 60), 0, true)
        }
        (_, true) => ("Paired".to_owned(), GOOD, false),
        _ => ("Not paired".to_owned(), MUTED, false),
    };
    page.push(Item { kind: VALUE, label: "Pairing code".into(), text, tone, big, ..Item::default() }, None);
}

fn startup_row(page: &mut Page, state: &Value) {
    page.toggle(
        "Start with Windows",
        "Automatically launch Studio Presence on startup.",
        state["startup"].as_bool().unwrap_or(false),
        Act::SendToggle(Box::new(|on| json!({ "action": "startup", "on": on }))),
    );
}

fn preset_row(page: &mut Page, config: &Config, desc: &str) {
    page.choice(
        "Preset",
        desc,
        Preset::LABELS,
        config.presence.preset.index(),
        Act::SendChoice(Box::new(|index| json!({ "action": "preset", "index": index }))),
    );
}

const SHARED_SUMMARY: &str = "Discord receives only two short lines of text, up to two image names, a start time and optional link buttons, and only for the things you leave switched on below. Your code, selected text, clipboard, command bar input, file paths on this PC, Roblox account and cookies are never read by the app or sent anywhere. There is no telemetry.";

fn setup(c: &Config, state: &Value) -> Page {
    let mut p = Page::new("Welcome", "A few steps and your Studio activity can show on Discord.");
    p.section("1 \u{b7} What gets shared");
    p.note(SHARED_SUMMARY);
    p.section("2 \u{b7} Discord");
    if state["discord"]["running"].as_bool().unwrap_or(false) {
        p.value("Discord desktop app", "Found and running", GOOD);
    } else {
        p.value("Discord desktop app", "Not running. Start Discord to continue.", WARN);
    }
    p.section("3 \u{b7} Install the Studio plugin");
    p.button(
        "Studio Presence plugin",
        "Copies the plugin into Roblox Studio's plugins folder. Restart Studio afterwards; a Studio Presence button appears in the Plugins tab.",
        "Install plugin",
        send("install_plugin"),
    );
    if state["plugin_installed"].as_bool().unwrap_or(false) {
        p.value("Plugin", "Installed", GOOD);
    } else {
        p.value("Plugin", "Not installed yet", WARN);
    }
    p.section("4 \u{b7} Pair it with this app");
    pairing_rows(&mut p, state);
    p.section("5 \u{b7} Pick a style");
    preset_row(&mut p, c, "You can edit every line later on the Presence page.");
    p.push(Item { kind: PREVIEW, ..Item::default() }, None);
    p.section("6 \u{b7} Privacy");
    tog!(p, c, "Show project name", "", visibility.project);
    tog!(p, c, "Show script names", "", visibility.script_name);
    tog!(
        p,
        c,
        "Treat unpublished places as private",
        "Shows \u{201c}Working on a private project\u{201d} for places that are not published.",
        privacy.hide_unpublished
    );
    p.section("7 \u{b7} Turn it on");
    p.note("Nothing has been shared so far. Sharing starts only when you press the button below, and you can pause or stop it at any time from the tray icon.");
    p.push(
        Item {
            kind: BUTTON,
            label: "Share my Studio activity on Discord".into(),
            text: "Enable Rich Presence".into(),
            primary: true,
            ..Item::default()
        },
        Some(Act::SendThenOpen(json!({ "action": "complete_setup" }), "home")),
    );
    startup_row(&mut p, state);
    p
}

fn presence(c: &Config) -> Page {
    let mut p = Page::new("Presence", "Choose what your Discord status says.");
    p.section("Style");
    preset_row(&mut p, c, "Picking a preset replaces the templates below.");
    tog!(
        p,
        c,
        "Use a different template for each activity",
        "When off, the \u{201c}Anything else\u{201d} template is used for everything.",
        presence.auto_switch_templates
    );
    p.push(Item { kind: PREVIEW, ..Item::default() }, None);
    p.section("Templates");
    macro_rules! template_rows {
        ($($name:literal => $field:ident),+) => {$(
            p.text(WIDE_TEXT, concat!($name, " \u{b7} first line"), "", c.templates.$field.details.clone(), |c, v| {
                c.templates.$field.details = v;
                c.presence.preset = Preset::Custom;
            });
            p.text(WIDE_TEXT, concat!($name, " \u{b7} second line"), "", c.templates.$field.state.clone(), |c, v| {
                c.templates.$field.state = v;
                c.presence.preset = Preset::Custom;
            });
        )+};
    }
    template_rows!("Editing a script" => editing, "Viewing a script" => viewing, "Building" => building, "Playtesting" => playtesting,
        "Command bar" => command_bar, "Idle" => idle, "Private project" => private, "Anything else" => studio);
    let reference: Vec<String> = PLACEHOLDERS.iter().map(|(name, what)| format!("{{{name}}}  {what}")).collect();
    p.note(&format!(
        "Placeholders you can use. A placeholder with nothing to show removes its part of the line, and hidden details stay hidden even if you type their placeholder.\n\n{}",
        reference.join("\n")
    ));
    p.button(
        "Templates",
        "Puts back the built-in VS Code Style templates.",
        "Restore defaults",
        Act::Send(json!({ "action": "preset", "index": Preset::VsCode.index() })),
    );
    p.section("What to show");
    tog!(p, c, "Project name", "", visibility.project);
    tog!(p, c, "Place name", "", visibility.place);
    tog!(p, c, "Script name", "", visibility.script_name);
    tog!(p, c, "Script class", "Script, LocalScript or ModuleScript.", visibility.script_class);
    tog!(p, c, "Script location", "The full path such as ServerScriptService.Systems.Combat.", visibility.script_path);
    tog!(p, c, "Current line", "", visibility.line);
    tog!(p, c, "Current column", "", visibility.column);
    tog!(p, c, "Total lines", "", visibility.total_lines);
    tog!(p, c, "Line percentage", "", visibility.line_percentage);
    tog!(p, c, "Language", "", visibility.language);
    tog!(p, c, "Current activity", "Editing, building, playtesting and so on.", visibility.activity);
    tog!(p, c, "Published or unpublished", "", visibility.published_status);
    tog!(p, c, "Playtesting status", "", visibility.playtest_status);
    tog!(p, c, "Command bar status", "Only the fact that you are using it. What you type is never read.", visibility.command_bar_status);
    p.section("Text");
    pick!(p, c, "File extension", "Added after script names.", Extension, presence.extension);
    tog!(p, c, "Shorten long script names", "Cuts names longer than 24 characters.", presence.short_script_names);
    p.choice(
        "Maximum line length",
        "Discord allows at most 128 characters.",
        &["32", "48", "64", "96", "128"],
        nearest(&[32, 48, 64, 96, 128], c.presence.max_length).min(4),
        Act::Choice(Box::new(|c, i| c.presence.max_length = [32, 48, 64, 96, 128][i.min(4)])),
    );
    p.choice(
        "Update frequency",
        "Fastest sends as soon as Discord allows. Other options add a minimum interval.",
        &["Fastest", "5 seconds", "10 seconds", "15 seconds", "30 seconds", "60 seconds"],
        nearest(&[4, 5, 10, 15, 30, 60], c.presence.update_interval_secs).min(5),
        Act::Choice(Box::new(|c, i| c.presence.update_interval_secs = [4, 5, 10, 15, 30, 60][i.min(5)])),
    );
    p.choice(
        "Activity when not scripting",
        "Studio cannot reliably report animating, terrain or UI work, so you can say it yourself.",
        MANUAL_ACTIVITIES,
        MANUAL_ACTIVITIES.iter().position(|a| *a == c.presence.manual_activity).unwrap_or(0),
        Act::Choice(Box::new(|c, i| {
            c.presence.manual_activity =
                if i == 0 { String::new() } else { MANUAL_ACTIVITIES[i.min(MANUAL_ACTIVITIES.len() - 1)].to_owned() }
        })),
    );
    p.section("Timer");
    tog!(p, c, "Show elapsed time", "", visibility.elapsed);
    pick!(p, c, "Count from", "", TimerMode, timer.mode);
    tog!(p, c, "Restart when switching scripts", "Applies to \u{201c}Since Studio connected\u{201d}.", timer.reset_on_script_switch);
    tog!(p, c, "Restart when the activity changes", "Applies to \u{201c}Since Studio connected\u{201d}.", timer.reset_on_activity_switch);
    tog!(p, c, "Restart after being idle", "When off, time keeps counting through idle periods.", timer.reset_after_idle);
    p.button("Elapsed timer", "", "Reset now", send("reset_timer"));
    p.section("Images");
    tog!(p, c, "Large image", "", visibility.large_image);
    pick!(p, c, "Large image shows", "", LargeImage, presence.large_image);
    tog!(p, c, "Small image", "", visibility.small_image);
    pick!(p, c, "Small image shows", "", SmallImage, presence.small_image);
    tog!(p, c, "Image tooltips", "", visibility.tooltips);
    pick!(
        p,
        c,
        "Member list status shows",
        "The short status under your name in server member lists.",
        StatusDisplay,
        presence.status_display
    );
    p.section("Buttons");
    p.note("Discord shows at most two buttons, and they are visible to other people, not to you. All are off by default.");
    tog!(p, c, "Show buttons", "", visibility.buttons);
    tog!(
        p,
        c,
        "View Experience",
        "Only for published places that are shown by name. Never for private or unpublished projects.",
        buttons.experience
    );
    tog!(p, c, "View Developer Profile", "", buttons.profile);
    p.text(WIDE_TEXT, "Profile link", "", c.buttons.profile_url.clone(), |c, v| c.buttons.profile_url = v);
    tog!(p, c, "Get Studio Presence", "Links to this project.", buttons.get_app);
    tog!(p, c, "Custom link", "", buttons.custom);
    p.text(TEXT, "Custom button label", "", c.buttons.custom_label.clone(), |c, v| c.buttons.custom_label = v);
    p.text(WIDE_TEXT, "Custom button link", "Must start with https://", c.buttons.custom_url.clone(), |c, v| c.buttons.custom_url = v);
    p.section("Reset");
    p.button(
        "Presence settings",
        "Templates, visibility, timer, images and buttons.",
        "Reset section",
        Act::Send(json!({ "action": "reset_section", "name": "presence" })),
    );
    p
}

fn privacy(c: &Config, state: &Value) -> Page {
    let mut p = Page::new("Privacy", "Decide what leaves this PC.");
    p.note(SHARED_SUMMARY);
    p.section("Quick");
    tog!(p, c, "Privacy mode", "Overrides every other setting, template, image, tooltip and button.", privacy.privacy_mode);
    p.choice(
        "Pause sharing",
        "Clears your presence now and brings it back afterwards.",
        &["Not paused", "For 15 minutes", "For 1 hour", "Until I resume"],
        state["pause"].as_u64().unwrap_or(0) as usize,
        Act::SendChoice(Box::new(|index| match index {
            1 => json!({ "action": "pause", "seconds": 15 * 60 }),
            2 => json!({ "action": "pause", "seconds": 60 * 60 }),
            3 => json!({ "action": "pause", "seconds": 0 }),
            _ => json!({ "action": "resume" }),
        })),
    );
    tog!(p, c, "Hide all development details", "Shows only the application name and timer.", privacy.hide_all_metadata);
    tog!(p, c, "Treat unpublished places as private", "", privacy.hide_unpublished);
    p.section("Details");
    tog!(p, c, "Project name", "", visibility.project);
    tog!(p, c, "Place name", "", visibility.place);
    tog!(p, c, "Script name", "", visibility.script_name);
    tog!(p, c, "Script location", "", visibility.script_path);
    tog!(p, c, "Script class", "", visibility.script_class);
    tog!(p, c, "Cursor line", "", visibility.line);
    tog!(p, c, "Cursor column", "", visibility.column);
    tog!(p, c, "Total lines", "", visibility.total_lines);
    p.section("Projects");
    pick!(p, c, "Project list works as", "", ListMode, privacy.list_mode);
    p.text(
        MULTILINE,
        "Project rules",
        "One per line. \u{201c}Anime RPG = Project A\u{201d} shows a project under another name. \u{201c}private: Commission*\u{201d} shows only that a private project is open. \u{201c}hide: Client*\u{201d} shows nothing at all. \u{201c}show: My Game\u{201d} allows a project when sharing only listed ones. * and ? are wildcards; \u{201c}id:12345\u{201d} matches a place ID.",
        format_project_rules(&c.privacy.project_rules).replace("\r\n", "\n"),
        |c, v| c.privacy.project_rules = parse_project_rules(&v),
    );
    p.section("Scripts");
    p.text(
        MULTILINE,
        "Scripts to keep unnamed",
        "One pattern per line, matched against the script name or its location, for example *AntiCheat* or ServerStorage.Secrets.*",
        c.privacy.script_exclusions.join("\n"),
        |c, v| c.privacy.script_exclusions = v.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect(),
    );
    p.section("Reset");
    p.button("Privacy settings", "", "Reset section", Act::Send(json!({ "action": "reset_section", "name": "privacy" })));
    p
}

fn sessions(c: &Config, state: &Value) -> Page {
    let mut p = Page::new("Sessions", "Every open Studio window that is connected.");
    pick!(p, c, "Show the session that is", "Studio does not tell plugins which window they run in, so \u{201c}Foreground\u{201d} matches the window title against place names and falls back to the most recently active one.", SessionMode, sessions.mode);
    let list = state["sessions"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        p.note("No Studio window is connected. Open a place in Studio with the plugin installed and paired.");
    }
    for session in list {
        let id = session["id"].as_str().unwrap_or_default().to_owned();
        p.section(session["name"].as_str().unwrap_or("Studio"));
        let what = session["what"].as_str().unwrap_or_default();
        if session["selected"].as_bool().unwrap_or(false) {
            p.value("Now", format!("{what}  \u{b7}  shown on Discord"), GOOD);
        } else {
            p.value("Now", what, 0);
        }
        p.button(
            "Use this session",
            "Switches to manual selection.",
            "Show this one",
            Act::Send(json!({ "action": "select_session", "id": id })),
        );
        p.toggle(
            "Ignore this session",
            "It stays connected but is never shown.",
            session["ignored"].as_bool().unwrap_or(false),
            Act::SendToggle(Box::new(move |on| json!({ "action": "ignore_session", "id": id, "on": on }))),
        );
    }
    p
}

fn appearance(c: &Config) -> Page {
    let mut p = Page::new("Appearance", "How this window and the tray menu look.");
    pick!(p, c, "Theme", "", Theme, appearance.theme);
    pick!(p, c, "Accent color", "", Accent, appearance.accent);
    pick!(p, c, "Density", "", Density, appearance.density);
    tog!(p, c, "Notifications", "A Windows notification when your presence connects.", general.notifications);
    p.note("Activity and language icons are chosen on the Presence page.");
    p.button("Appearance settings", "", "Reset section", Act::Send(json!({ "action": "reset_section", "name": "appearance" })));
    p
}

fn general(c: &Config, state: &Value) -> Page {
    let mut p = Page::new("General", "Startup, idle detection and connection.");
    p.section("Startup and window");
    startup_row(&mut p, state);
    tog!(p, c, "Start in the tray", "Don't open this window when the app starts.", general.start_minimized);
    tog!(
        p,
        c,
        "Keep running when this window closes",
        "When off, closing this window also exits the tray app and clears your presence.",
        general.close_to_tray
    );
    tog!(p, c, "Connect to Discord automatically", "When off, use Reconnect on the Advanced page.", general.auto_connect_discord);
    p.section("Idle");
    tog!(p, c, "Detect when I am idle", "", idle.enabled);
    p.choice(
        "Idle after",
        "",
        &["1 minute", "3 minutes", "5 minutes", "10 minutes", "15 minutes", "Custom"],
        nearest(IDLE_TIMEOUT_CHOICES, c.idle.timeout_secs),
        Act::Choice(Box::new(|c, i| {
            if let Some(seconds) = IDLE_TIMEOUT_CHOICES.get(i) {
                c.idle.timeout_secs = *seconds;
            }
        })),
    );
    p.text(TEXT, "Custom idle time in minutes", "", format!("{}", c.idle.timeout_secs as f32 / 60.0), |c, v| {
        if let Ok(minutes) = v.trim().parse::<f32>() {
            if minutes.is_finite() && minutes > 0.0 {
                c.idle.timeout_secs = (minutes * 60.0) as u32;
            }
        }
    });
    pick!(p, c, "While idle", "", IdleBehavior, idle.behavior);
    tog!(p, c, "Count Windows input in Studio as activity", "", idle.use_system_input);
    tog!(
        p,
        c,
        "Hide presence when Studio is in the background",
        "When off, presence stays visible while you use other apps.",
        idle.hide_when_unfocused
    );
    p.note("Three different things: Studio inactivity means the plugin saw no edits, selections or script activity. Windows inactivity means no keyboard or mouse input at all, read from a single counter Windows keeps. Studio losing focus means another window is in front. No keys or mouse movements are recorded, and only the focused window is ever looked at, to see whether it is Studio.");
    p.section("Connection");
    p.text(TEXT, "Local port", "1024\u{2013}65535. Set the same port in the Studio plugin panel.", c.general.port.to_string(), |c, v| {
        if let Ok(port) = v.trim().parse::<u16>() {
            c.general.port = port;
        }
    });
    p.button("Apply port", "Restarts the local connection on the port above.", "Restart", send("restart_server"));
    p.section("Updates");
    tog!(
        p,
        c,
        "Check for updates when the app starts",
        "Contacts GitHub once per start.",
        general.check_updates_on_start
    );
    p.button("Updates", "", "Check now", send("check_updates"));
    p.value("Status", text_of(state, &["update"]), if state["update_available"].as_bool().unwrap_or(false) { GOOD } else { 0 });
    if state["update_install_supported"].as_bool().unwrap_or(false) {
        tog!(
            p,
            c,
            "Install updates automatically",
            "Downloads updates at startup and restarts Studio Presence to apply them.",
            general.auto_install_updates
        );
        if state["update_available"].as_bool().unwrap_or(false) {
            p.button("Install update", "Downloads and verifies the update.", "Update and restart", send("install_update"));
        }
    }
    p.button("Release page", "Opens in your browser.", "Open", open("releases"));
    p.section("Settings");
    p.button("Export settings", "Saves everything except the pairing secret.", "Export", send("export"));
    p.button("Import settings", "Importing never turns sharing on by itself.", "Import", send("import"));
    p.button("General settings", "", "Reset section", Act::Send(json!({ "action": "reset_section", "name": "general" })));
    p.button(
        "All settings",
        "Returns every page to its defaults and turns sharing off until you enable it again.",
        "Reset everything",
        Act::Confirm(
            json!({ "action": "reset_all" }),
            "Every page goes back to its defaults and sharing is turned off until you enable it again.",
        ),
    );
    p
}

fn advanced(state: &Value) -> Page {
    let mut p = Page::new("Advanced", "Diagnostics and repair.");
    p.section("Status");
    p.value("App version", brand::APP_VERSION, 0);
    p.value("Plugin version", state["plugin_version"].as_str().unwrap_or("Unknown until Studio connects"), 0);
    p.value(
        "Protocol version",
        if PROTOCOL_MIN == PROTOCOL_MAX { PROTOCOL_MAX.to_string() } else { format!("{PROTOCOL_MIN}\u{2013}{PROTOCOL_MAX}") },
        0,
    );
    p.value("Local server", text_of(state, &["server"]), if state["server_ok"].as_bool().unwrap_or(false) { GOOD } else { BAD });
    p.value("Discord", text_of(state, &["discord", "text"]), tone_of(state, "discord"));
    p.value("Last update sent", ago(state["last_update"].as_u64()), 0);
    match state["last_error"].as_str() {
        Some(error) => p.value("Last error", error, WARN),
        None => p.value("Last error", "None", MUTED),
    }
    match (state["memory"]["private_mb"].as_f64(), state["memory"]["working_set_mb"].as_f64()) {
        (Some(private), Some(working)) => {
            p.value("Tray app memory", format!("{private:.1} MB private \u{b7} {working:.1} MB working set"), 0)
        }
        _ => p.value("Tray app memory", "Not available", MUTED),
    }
    p.note("That is the part that keeps running in the tray. This window is a separate program and uses more while it is open; closing it frees all of it.");
    p.section("Repair");
    p.button("Discord connection", "", "Reconnect", send("reconnect"));
    p.button("Local connection", "Restarts the server the Studio plugin talks to.", "Restart", send("restart_server"));
    p.button(
        "Clear presence",
        "Removes your presence now by pausing sharing until you resume.",
        "Clear",
        Act::Send(json!({ "action": "pause", "seconds": 0 })),
    );
    p.button(
        "Pairing",
        "Forgets the paired plugin. You will need to pair again.",
        "Reset pairing",
        Act::Confirm(json!({ "action": "reset_pairing" }), "The Studio plugin is forgotten and has to be paired again with a new code."),
    );
    p.section("Pairing");
    pairing_rows(&mut p, state);
    p.section("Support");
    p.button("Logs", "Logs hold connection events and error codes, never project or script names.", "Open folder", open("logs"));
    p.button("Diagnostic report", "Versions and connection states only. Safe to paste into a bug report.", "Copy", send("copy_report"));
    p
}

fn about(state: &Value) -> Page {
    let mut p = Page::new("About", brand::APP_DESCRIPTION);
    p.value("Version", brand::APP_VERSION, 0);
    p.value("License", brand::LICENSE_NAME, 0);
    p.button("Source code", "", "GitHub", open("repo"));
    p.button("Studio plugin", "Installs or updates the plugin bundled with this version.", "Install plugin", send("install_plugin"));
    p.button("Report a bug or request a feature", "", "Open issues", open("issues"));
    p.button("Updates", &text_of(state, &["update"]), "Check now", send("check_updates"));
    p.section("Credits");
    p.note("Inspired by VSCord and the Discord presence extensions for Visual Studio Code. Built with Rust. This window is made with Slint; icons are Lucide (ISC License) and the typeface is Inter (SIL Open Font License).");
    p.push(Item { kind: CREDIT, ..Item::default() }, None);
    p.note(brand::DISCLAIMER);
    p
}

pub fn build(page: &str, config: &Config, state: &Value) -> Page {
    match page {
        "setup" => setup(config, state),
        "presence" => presence(config),
        "privacy" => privacy(config, state),
        "sessions" => sessions(config, state),
        "appearance" => appearance(config),
        "general" => general(config, state),
        "advanced" => advanced(state),
        _ => about(state),
    }
}
