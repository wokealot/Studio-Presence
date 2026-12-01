//! The content of every page, declared as rows bound to settings. `window`
//! turns the rows into controls, so a setting cannot exist without working.

use std::time::{Duration, Instant};

use studio_presence::app::{DiscordStatus, Pause, Published, ServerStatus, State};
use studio_presence::brand;
use studio_presence::canvas::Icon;
use studio_presence::config::*;
use studio_presence::formatter::PLACEHOLDERS;
use studio_presence::platform;
use studio_presence::privacy::{format_project_rules, parse_project_rules};
use studio_presence::protocol::{PROTOCOL_MAX, PROTOCOL_MIN};
use studio_presence::updates::UpdateStatus;

use super::Ui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PageId {
    Setup,
    Home,
    Presence,
    Privacy,
    Sessions,
    Appearance,
    General,
    Advanced,
    About,
}

impl PageId {
    /// Pages in navigation order with their label and icon.
    pub const NAV: &'static [(PageId, &'static str, Icon)] = &[
        (PageId::Setup, "Setup", Icon::Check),
        (PageId::Home, "Home", Icon::Home),
        (PageId::Presence, "Presence", Icon::Code),
        (PageId::Privacy, "Privacy", Icon::Shield),
        (PageId::Sessions, "Sessions", Icon::Layers),
        (PageId::Appearance, "Appearance", Icon::Brush),
        (PageId::General, "General", Icon::Gear),
        (PageId::Advanced, "Advanced", Icon::Sliders),
        (PageId::About, "About", Icon::Info),
    ];

    /// Pages whose values change on their own and need a periodic repaint while visible.
    pub fn live(self) -> bool {
        matches!(self, PageId::Setup | PageId::Home | PageId::Sessions | PageId::Advanced)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warn,
    Bad,
    Muted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextStyle {
    Inline,
    Wide,
    Multiline,
}

type Get<T> = Box<dyn Fn(&State) -> T>;
type Set<T> = Box<dyn Fn(&Ui, T)>;
pub type Show = Box<dyn Fn(&Ui) -> (String, Tone)>;

pub type Pill = Show;

pub enum Kind {
    Title,
    /// Heading that starts a new card, with an optional status pill on the right.
    Section {
        pill: Option<Pill>,
    },
    Note,
    /// The Rich Presence status banner with the master switch.
    Hero,
    /// The Discord and Roblox Studio connection cards, side by side.
    Connections,
    /// A presence preview: the compact activity summary, or the Discord-style card.
    Preview {
        sample: bool,
        discord: bool,
    },
    Toggle {
        get: Get<bool>,
        set: Set<bool>,
    },
    Choice {
        options: Vec<String>,
        get: Get<usize>,
        set: Set<usize>,
    },
    Text {
        get: Get<String>,
        set: Set<String>,
        style: TextStyle,
    },
    Button {
        caption: String,
        primary: bool,
        action: Box<dyn Fn(&Ui)>,
    },
    Value {
        get: Show,
        large: bool,
    },
}

/// Which column of a two-column band a row belongs to. Narrow windows stack everything.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Span {
    Full,
    Left,
    Right,
}

pub struct Row {
    pub label: String,
    pub desc: String,
    pub icon: Option<Icon>,
    pub span: Span,
    pub kind: Kind,
}

impl Row {
    fn icon(mut self, icon: Icon) -> Row {
        self.icon = Some(icon);
        self
    }

    fn left(mut self) -> Row {
        self.span = Span::Left;
        self
    }

    fn right(mut self) -> Row {
        self.span = Span::Right;
        self
    }
}

fn row(label: &str, desc: &str, kind: Kind) -> Row {
    Row { label: label.to_owned(), desc: desc.to_owned(), icon: None, span: Span::Full, kind }
}

/// Destructive actions need a second press within a few seconds.
fn confirmed(ui: &Ui, key: usize) -> bool {
    let now = Instant::now();
    match ui.confirm.get() {
        Some((pending, until)) if pending == key && now < until => {
            ui.confirm.set(None);
            true
        }
        _ => {
            ui.confirm.set(Some((key, now + Duration::from_secs(5))));
            ui.set_status("Press the button again to confirm.");
            false
        }
    }
}

fn title(label: &str, desc: &str) -> Row {
    row(label, desc, Kind::Title)
}

fn section(label: &str) -> Row {
    row(label, "", Kind::Section { pill: None })
}

fn note(text: &str) -> Row {
    row(text, "", Kind::Note)
}

fn toggle(label: &str, desc: &str, get: fn(&Config) -> bool, set: fn(&mut Config, bool)) -> Row {
    row(
        label,
        desc,
        Kind::Toggle {
            get: Box::new(move |state| get(&state.config)),
            set: Box::new(move |ui, value| ui.core.update_config(|config| set(config, value))),
        },
    )
}

fn choice(label: &str, desc: &str, options: &[&str], get: fn(&Config) -> usize, set: fn(&mut Config, usize)) -> Row {
    row(
        label,
        desc,
        Kind::Choice {
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            get: Box::new(move |state| get(&state.config)),
            set: Box::new(move |ui, index| ui.core.update_config(|config| set(config, index))),
        },
    )
}

fn text(label: &str, desc: &str, style: TextStyle, get: fn(&Config) -> String, set: fn(&mut Config, String)) -> Row {
    row(
        label,
        desc,
        Kind::Text {
            get: Box::new(move |state| get(&state.config)),
            set: Box::new(move |ui, value| ui.core.update_config(|config| set(config, value))),
            style,
        },
    )
}

fn button(label: &str, desc: &str, caption: &str, action: impl Fn(&Ui) + 'static) -> Row {
    row(label, desc, Kind::Button { caption: caption.to_owned(), primary: false, action: Box::new(action) })
}

fn value(label: &str, get: impl Fn(&Ui) -> (String, Tone) + 'static) -> Row {
    row(label, "", Kind::Value { get: Box::new(get), large: false })
}

macro_rules! tog {
    ($label:expr, $desc:expr, $($field:ident).+) => {
        toggle($label, $desc, |c| c.$($field).+, |c, v| c.$($field).+ = v)
    };
}

macro_rules! pick {
    ($label:expr, $desc:expr, $ty:ident, $($field:ident).+) => {
        choice($label, $desc, $ty::LABELS, |c| c.$($field).+.index(), |c, i| c.$($field).+ = $ty::from_index(i))
    };
}

macro_rules! txt {
    ($label:expr, $desc:expr, $style:expr, $($field:ident).+) => {
        text($label, $desc, $style, |c| c.$($field).+.clone(), |c, v| c.$($field).+ = v)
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

pub fn discord_value(ui: &Ui) -> (String, Tone) {
    let status = ui.state().rt.discord.clone();
    let tone = match status {
        DiscordStatus::Connected => Tone::Good,
        DiscordStatus::Standby => Tone::Muted,
        DiscordStatus::NotRunning => Tone::Warn,
        _ => Tone::Bad,
    };
    let text = match (&status, platform::discord_available()) {
        (DiscordStatus::Standby, true) => "Running, standing by".into(),
        (DiscordStatus::Standby, false) => "Not running".into(),
        _ => status.describe(),
    };
    (text, tone)
}

pub fn studio_value(ui: &Ui) -> (String, Tone) {
    let state = ui.state();
    match (state.token.is_some(), state.sessions.len()) {
        (false, _) => ("Plugin not paired yet".into(), Tone::Warn),
        (true, 0) => ("Waiting for Studio".into(), Tone::Muted),
        (true, 1) => ("Connected".into(), Tone::Good),
        (true, count) => (format!("{count} windows connected"), Tone::Good),
    }
}

fn pairing_value(ui: &Ui) -> (String, Tone) {
    let mut state = ui.state();
    let paired = state.token.is_some();
    match state.pairing.current(Instant::now()) {
        Some((code, left)) => {
            (format!("{} {}   ({}:{:02} left)", &code[..3], &code[3..], left.as_secs() / 60, left.as_secs() % 60), Tone::Plain)
        }
        None if paired => ("Paired".into(), Tone::Good),
        None => ("Not paired".into(), Tone::Muted),
    }
}

fn pairing_rows(rows: &mut Vec<Row>) {
    rows.push(button(
        "Pair the Studio plugin",
        "Shows a six-digit code for five minutes. Type it into the Studio Presence panel in Studio.",
        "Show code",
        |ui| {
            ui.core.begin_pairing();
        },
    ));
    rows.push(row("Pairing code", "", Kind::Value { get: Box::new(pairing_value), large: true }));
}

fn pause_row() -> Row {
    row(
        "Pause sharing",
        "Clears your presence now and brings it back afterwards.",
        Kind::Choice {
            options: ["Not paused", "For 15 minutes", "For 1 hour", "Until I resume"].map(String::from).to_vec(),
            get: Box::new(|state| match state.rt.pause {
                Pause::Until(end) if end > Instant::now() => {
                    if end.saturating_duration_since(Instant::now()) > Duration::from_secs(15 * 60) {
                        2
                    } else {
                        1
                    }
                }
                Pause::Indefinite => 3,
                _ => 0,
            }),
            set: Box::new(|ui, index| match index {
                1 => ui.core.pause(Some(Duration::from_secs(15 * 60))),
                2 => ui.core.pause(Some(Duration::from_secs(60 * 60))),
                3 => ui.core.pause(None),
                _ => ui.core.resume(),
            }),
        },
    )
}

fn startup_row() -> Row {
    row(
        "Start with Windows",
        "Automatically launch Studio Presence on startup.",
        Kind::Toggle {
            get: Box::new(|_| platform::startup_enabled()),
            set: Box::new(|ui, on| {
                if platform::set_startup(on).is_err() {
                    ui.set_status("Windows did not allow the startup entry to be changed.");
                }
            }),
        },
    )
}

const SHARED_SUMMARY: &str = "Discord receives only two short lines of text, up to two image names, a start time and optional link buttons, and only for the things you leave switched on below. Your code, selected text, clipboard, command bar input, file paths on this PC, Roblox account and cookies are never read by the app or sent anywhere. There is no telemetry.";

fn setup() -> Vec<Row> {
    let mut rows = vec![
        title("Welcome", "A few steps and your Studio activity can show on Discord."),
        section("1 \u{b7} What gets shared"),
        note(SHARED_SUMMARY),
        section("2 \u{b7} Discord"),
        value("Discord desktop app", |_| {
            if platform::discord_available() {
                ("Found and running".into(), Tone::Good)
            } else {
                ("Not running. Start Discord to continue.".into(), Tone::Warn)
            }
        }),
        section("3 \u{b7} Install the Studio plugin"),
        button(
            "Studio Presence plugin",
            "Copies the plugin into Roblox Studio's plugins folder. Restart Studio afterwards; a Studio Presence button appears in the Plugins tab.",
            "Install plugin",
            |ui| ui.install_plugin(),
        ),
        value("Plugin", |ui| {
            if ui.plugin_installed() {
                ("Installed".into(), Tone::Good)
            } else {
                ("Not installed yet".into(), Tone::Warn)
            }
        }),
        section("4 \u{b7} Pair it with this app"),
    ];
    pairing_rows(&mut rows);
    rows.extend([
        section("5 \u{b7} Pick a style"),
        choice("Preset", "You can edit every line later on the Presence page.", Preset::LABELS, |c| c.presence.preset.index(), |c, i| c.apply_preset(Preset::from_index(i))),
        row("", "", Kind::Preview { sample: true, discord: true }),
        section("6 \u{b7} Privacy"),
        tog!("Show project name", "", visibility.project),
        tog!("Show script names", "", visibility.script_name),
        tog!("Treat unpublished places as private", "Shows \u{201c}Working on a private project\u{201d} for places that are not published.", privacy.hide_unpublished),
        section("7 \u{b7} Turn it on"),
        note("Nothing has been shared so far. Sharing starts only when you press the button below, and you can pause or stop it at any time from the tray icon."),
        row(
            "Share my Studio activity on Discord",
            "",
            Kind::Button {
                caption: "Enable Rich Presence".into(),
                primary: true,
                action: Box::new(|ui| {
                    ui.core.update_config(|c| {
                        c.setup_complete = true;
                        c.enabled = true;
                    });
                    ui.show_page(PageId::Home);
                }),
            },
        ),
        startup_row(),
    ]);
    rows
}

fn activity_pill(ui: &Ui) -> (String, Tone) {
    let state = ui.state();
    if !state.config.enabled {
        return ("Off".into(), Tone::Muted);
    }
    if state.paused(Instant::now()) {
        return ("Paused".into(), Tone::Warn);
    }
    match state.rt.published {
        Published::Showing(_) => ("Live".into(), Tone::Good),
        _ => ("Waiting".into(), Tone::Muted),
    }
}

fn session_value(ui: &Ui, pick: impl Fn(&studio_presence::presence::LocalView) -> Option<String>) -> (String, Tone) {
    let view = ui.state().local_view(Instant::now());
    match view.as_ref().and_then(pick) {
        Some(text) => (text, Tone::Plain),
        None => ("\u{2014}".into(), Tone::Muted),
    }
}

fn home(ui: &Ui) -> Vec<Row> {
    let mut rows = vec![title("Home", "Manage your connection and Rich Presence.")];
    if let Some(notice) = ui.state().rt.notice.clone() {
        rows.push(note(&notice));
    }
    rows.extend([
        row("", "", Kind::Hero),
        row("", "", Kind::Connections),
        row("Current Activity", "", Kind::Section { pill: Some(Box::new(activity_pill)) }).left(),
        row("", "", Kind::Preview { sample: false, discord: false }).left(),
        section("Discord Preview").right(),
        row("", "", Kind::Preview { sample: false, discord: true }).right(),
        section("Quick Settings").left(),
        row(
            "Enable Rich Presence",
            "Show your Roblox Studio activity on Discord.",
            Kind::Toggle {
                get: Box::new(|state| state.config.enabled),
                set: Box::new(|ui, on| {
                    if on && !ui.state().config.setup_complete {
                        ui.show_page(PageId::Setup);
                    } else {
                        ui.core.update_config(|c| c.enabled = on);
                    }
                }),
            },
        )
        .icon(Icon::Play)
        .left(),
        startup_row().icon(Icon::Layout).left(),
        tog!("Privacy Mode", "Hide project, script, and other details from your presence.", privacy.privacy_mode).icon(Icon::Shield).left(),
        section("Session Info").right(),
        value("Project", |ui| session_value(ui, |v| Some(v.project.clone()))).icon(Icon::Folder).right(),
        value("Script", |ui| {
            let extension = match ui.state().config.presence.extension {
                Extension::Luau => ".luau",
                Extension::Lua => ".lua",
                Extension::None => "",
            };
            session_value(ui, |v| v.script.as_ref().map(|name| format!("{name}{extension}")))
        })
        .icon(Icon::File)
        .right(),
        value("Language", |ui| session_value(ui, |v| v.script.as_ref().map(|_| "Luau".to_owned()))).icon(Icon::Code).right(),
        value("Session Time", |ui| session_value(ui, |v| Some(clock(unix_now().saturating_sub(v.started))))).icon(Icon::Clock).right(),
    ]);
    let unpaired = {
        let mut state = ui.state();
        state.token.is_none() || state.pairing.current(Instant::now()).is_some()
    };
    if unpaired {
        rows.push(section("Pair the Studio plugin"));
        pairing_rows(&mut rows);
    }
    rows
}

pub fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
}

fn presence() -> Vec<Row> {
    let mut rows = vec![
        title("Presence", "Choose what your Discord status says."),
        section("Style"),
        choice(
            "Preset",
            "Picking a preset replaces the templates below.",
            Preset::LABELS,
            |c| c.presence.preset.index(),
            |c, i| c.apply_preset(Preset::from_index(i)),
        ),
        tog!(
            "Use a different template for each activity",
            "When off, the \u{201c}Anything else\u{201d} template is used for everything.",
            presence.auto_switch_templates
        ),
        row("", "", Kind::Preview { sample: true, discord: true }),
        section("Templates"),
    ];
    macro_rules! template_rows {
        ($($name:literal => $field:ident),+) => {$(
            rows.push(text(concat!($name, " \u{b7} first line"), "", TextStyle::Wide, |c| c.templates.$field.details.clone(), |c, v| {
                c.templates.$field.details = v;
                c.presence.preset = Preset::Custom;
            }));
            rows.push(text(concat!($name, " \u{b7} second line"), "", TextStyle::Wide, |c| c.templates.$field.state.clone(), |c, v| {
                c.templates.$field.state = v;
                c.presence.preset = Preset::Custom;
            }));
        )+};
    }
    template_rows!("Editing a script" => editing, "Viewing a script" => viewing, "Building" => building, "Playtesting" => playtesting,
        "Command bar" => command_bar, "Idle" => idle, "Private project" => private, "Anything else" => studio);
    let reference: Vec<String> = PLACEHOLDERS.iter().map(|(name, what)| format!("{{{name}}}  {what}")).collect();
    rows.extend([
        note(&format!(
            "Placeholders you can use. A placeholder with nothing to show removes its part of the line, and hidden details stay hidden even if you type their placeholder.\r\n\r\n{}",
            reference.join("\r\n")
        )),
        button("Templates", "Puts back the built-in VS Code Style templates.", "Restore defaults", |ui| {
            ui.core.update_config(|c| c.apply_preset(Preset::VsCode));
        }),
        section("What to show"),
        tog!("Project name", "", visibility.project),
        tog!("Place name", "", visibility.place),
        tog!("Script name", "", visibility.script_name),
        tog!("Script class", "Script, LocalScript or ModuleScript.", visibility.script_class),
        tog!("Script location", "The full path such as ServerScriptService.Systems.Combat.", visibility.script_path),
        tog!("Current line", "", visibility.line),
        tog!("Current column", "", visibility.column),
        tog!("Total lines", "", visibility.total_lines),
        tog!("Line percentage", "", visibility.line_percentage),
        tog!("Language", "", visibility.language),
        tog!("Current activity", "Editing, building, playtesting and so on.", visibility.activity),
        tog!("Published or unpublished", "", visibility.published_status),
        tog!("Playtesting status", "", visibility.playtest_status),
        tog!("Command bar status", "Only the fact that you are using it. What you type is never read.", visibility.command_bar_status),
        section("Text"),
        pick!("File extension", "Added after script names.", Extension, presence.extension),
        tog!("Shorten long script names", "Cuts names longer than 24 characters.", presence.short_script_names),
        choice(
            "Maximum line length",
            "Discord allows at most 128 characters.",
            &["32", "48", "64", "96", "128"],
            |c| nearest(&[32, 48, 64, 96, 128], c.presence.max_length).min(4),
            |c, i| c.presence.max_length = [32, 48, 64, 96, 128][i.min(4)],
        ),
        choice(
            "Update at most every",
            "Discord accepts five updates per twenty seconds; four seconds is the fastest safe setting.",
            &["4 seconds", "5 seconds", "10 seconds", "15 seconds", "30 seconds", "60 seconds"],
            |c| nearest(&[4, 5, 10, 15, 30, 60], c.presence.update_interval_secs).min(5),
            |c, i| c.presence.update_interval_secs = [4, 5, 10, 15, 30, 60][i.min(5)],
        ),
        choice(
            "Activity when not scripting",
            "Studio cannot reliably report animating, terrain or UI work, so you can say it yourself.",
            MANUAL_ACTIVITIES,
            |c| MANUAL_ACTIVITIES.iter().position(|a| *a == c.presence.manual_activity).unwrap_or(0),
            |c, i| c.presence.manual_activity = if i == 0 { String::new() } else { MANUAL_ACTIVITIES[i.min(MANUAL_ACTIVITIES.len() - 1)].to_owned() },
        ),
        section("Timer"),
        tog!("Show elapsed time", "", visibility.elapsed),
        pick!("Count from", "", TimerMode, timer.mode),
        tog!("Restart when switching scripts", "Applies to \u{201c}Since Studio connected\u{201d}.", timer.reset_on_script_switch),
        tog!("Restart when the activity changes", "Applies to \u{201c}Since Studio connected\u{201d}.", timer.reset_on_activity_switch),
        tog!("Restart after being idle", "When off, time keeps counting through idle periods.", timer.reset_after_idle),
        button("Elapsed timer", "", "Reset now", |ui| ui.core.reset_timer()),
        section("Images"),
        tog!("Large image", "", visibility.large_image),
        pick!("Large image shows", "", LargeImage, presence.large_image),
        tog!("Small image", "", visibility.small_image),
        pick!("Small image shows", "", SmallImage, presence.small_image),
        tog!("Image tooltips", "", visibility.tooltips),
        pick!("Member list status shows", "The short status under your name in server member lists.", StatusDisplay, presence.status_display),
        section("Buttons"),
        note("Discord shows at most two buttons, and they are visible to other people, not to you. All are off by default."),
        tog!("Show buttons", "", visibility.buttons),
        tog!("View Experience", "Only for published places that are shown by name. Never for private or unpublished projects.", buttons.experience),
        tog!("View Developer Profile", "", buttons.profile),
        txt!("Profile link", "", TextStyle::Wide, buttons.profile_url),
        tog!("Get Studio Presence", "Links to this project.", buttons.get_app),
        tog!("Custom link", "", buttons.custom),
        txt!("Custom button label", "", TextStyle::Inline, buttons.custom_label),
        txt!("Custom button link", "Must start with https://", TextStyle::Wide, buttons.custom_url),
        section("Reset"),
        button("Presence settings", "Templates, visibility, timer, images and buttons.", "Reset section", |ui| {
            ui.core.update_config(|c| c.reset_section(Section::Presence));
        }),
    ]);
    rows
}

fn privacy() -> Vec<Row> {
    vec![
        title("Privacy", "Decide what leaves this PC."),
        note(SHARED_SUMMARY),
        section("Quick"),
        tog!("Privacy mode", "Overrides every other setting, template, image, tooltip and button.", privacy.privacy_mode),
        pause_row(),
        tog!("Hide all development details", "Shows only the application name and timer.", privacy.hide_all_metadata),
        tog!("Treat unpublished places as private", "", privacy.hide_unpublished),
        section("Details"),
        tog!("Project name", "", visibility.project),
        tog!("Place name", "", visibility.place),
        tog!("Script name", "", visibility.script_name),
        tog!("Script location", "", visibility.script_path),
        tog!("Script class", "", visibility.script_class),
        tog!("Cursor line", "", visibility.line),
        tog!("Cursor column", "", visibility.column),
        tog!("Total lines", "", visibility.total_lines),
        section("Projects"),
        pick!("Project list works as", "", ListMode, privacy.list_mode),
        text(
            "Project rules",
            "One per line. \u{201c}Anime RPG = Project A\u{201d} shows a project under another name. \u{201c}private: Commission*\u{201d} shows only that a private project is open. \u{201c}hide: Client*\u{201d} shows nothing at all. \u{201c}show: My Game\u{201d} allows a project when sharing only listed ones. * and ? are wildcards; \u{201c}id:12345\u{201d} matches a place ID.",
            TextStyle::Multiline,
            |c| format_project_rules(&c.privacy.project_rules),
            |c, v| c.privacy.project_rules = parse_project_rules(&v),
        ),
        section("Scripts"),
        text(
            "Scripts to keep unnamed",
            "One pattern per line, matched against the script name or its location, for example *AntiCheat* or ServerStorage.Secrets.*",
            TextStyle::Multiline,
            |c| c.privacy.script_exclusions.join("\r\n"),
            |c, v| c.privacy.script_exclusions = v.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect(),
        ),
        section("Reset"),
        button("Privacy settings", "", "Reset section", |ui| ui.core.update_config(|c| c.reset_section(Section::Privacy))),
    ]
}

fn sessions(ui: &Ui) -> Vec<Row> {
    let mut rows = vec![
        title("Sessions", "Every open Studio window that is connected."),
        pick!("Show the session that is", "Studio does not tell plugins which window they run in, so \u{201c}Foreground\u{201d} matches the window title against place names and falls back to the most recently active one.", SessionMode, sessions.mode),
    ];
    let list: Vec<(String, String)> = ui.state().sessions.iter().map(|s| (s.id.clone(), s.display_name().to_owned())).collect();
    if list.is_empty() {
        rows.push(note("No Studio window is connected. Open a place in Studio with the plugin installed and paired."));
    }
    for (id, name) in list {
        rows.push(section(&name));
        let for_value = id.clone();
        rows.push(value("Now", move |ui| {
            let mut state = ui.state();
            let selected = state.local_view(Instant::now()).is_some_and(|v| v.session_id == for_value);
            let Some(session) = state.sessions.get(&for_value) else {
                return ("Disconnected".into(), Tone::Muted);
            };
            let what = match (&session.playtest, &session.report.script) {
                (Some(_), _) => "Playtesting".to_owned(),
                (None, Some(script)) => format!("Script: {}", script.name.as_deref().unwrap_or("unnamed")),
                (None, None) => "In Studio".to_owned(),
            };
            if selected {
                (format!("{what}  \u{b7}  shown on Discord"), Tone::Good)
            } else {
                (what, Tone::Plain)
            }
        }));
        let for_button = id.clone();
        rows.push(button("Use this session", "Switches to manual selection.", "Show this one", move |ui| {
            ui.state().sessions.manual = Some(for_button.clone());
            ui.core.update_config(|c| c.sessions.mode = SessionMode::Manual);
        }));
        let (for_get, for_set) = (id.clone(), id);
        rows.push(row(
            "Ignore this session",
            "It stays connected but is never shown.",
            Kind::Toggle {
                get: Box::new(move |state| state.sessions.get(&for_get).is_some_and(|s| s.ignored)),
                set: Box::new(move |ui, on| {
                    if let Some(session) = ui.state().sessions.get_mut(&for_set) {
                        session.ignored = on;
                    }
                    ui.core.changed();
                }),
            },
        ));
    }
    rows
}

fn appearance() -> Vec<Row> {
    let themed = |label: &str, desc: &str, options: &[&str], get: fn(&Config) -> usize, set: fn(&mut Config, usize)| {
        row(
            label,
            desc,
            Kind::Choice {
                options: options.iter().map(|o| (*o).to_owned()).collect(),
                get: Box::new(move |state| get(&state.config)),
                set: Box::new(move |ui, index| {
                    ui.core.update_config(|config| set(config, index));
                    ui.apply_appearance();
                }),
            },
        )
    };
    vec![
        title("Appearance", "How this window looks."),
        themed("Theme", "", Theme::LABELS, |c| c.appearance.theme.index(), |c, i| c.appearance.theme = Theme::from_index(i)),
        themed("Accent color", "", Accent::LABELS, |c| c.appearance.accent.index(), |c, i| c.appearance.accent = Accent::from_index(i)),
        themed("Density", "", Density::LABELS, |c| c.appearance.density.index(), |c, i| c.appearance.density = Density::from_index(i)),
        tog!("Notifications", "A Windows notification when your presence connects.", general.notifications),
        note("This window has no animations and draws nothing while it is closed, so there is no motion setting to reduce. Activity and language icons are chosen on the Presence page."),
        button("Appearance settings", "", "Reset section", |ui| {
            ui.core.update_config(|c| c.reset_section(Section::Appearance));
            ui.apply_appearance();
        }),
    ]
}

fn general() -> Vec<Row> {
    vec![
        title("General", "Startup, idle detection and connection."),
        section("Startup and window"),
        startup_row(),
        tog!("Start minimized to the tray", "", general.start_minimized),
        tog!("Minimize to the tray", "", general.minimize_to_tray),
        tog!("Close to the tray", "When off, closing this window exits the app and clears your presence.", general.close_to_tray),
        tog!("Connect to Discord automatically", "When off, use Reconnect on the Advanced page.", general.auto_connect_discord),
        section("Idle"),
        tog!("Detect when I am idle", "", idle.enabled),
        choice(
            "Idle after",
            "",
            &["1 minute", "3 minutes", "5 minutes", "10 minutes", "15 minutes", "Custom"],
            |c| nearest(IDLE_TIMEOUT_CHOICES, c.idle.timeout_secs),
            |c, i| {
                if let Some(seconds) = IDLE_TIMEOUT_CHOICES.get(i) {
                    c.idle.timeout_secs = *seconds;
                }
            },
        ),
        text(
            "Custom idle time in minutes",
            "",
            TextStyle::Inline,
            |c| format!("{}", c.idle.timeout_secs as f32 / 60.0),
            |c, v| {
                if let Ok(minutes) = v.trim().parse::<f32>() {
                    if minutes.is_finite() && minutes > 0.0 {
                        c.idle.timeout_secs = (minutes * 60.0) as u32;
                    }
                }
            },
        ),
        pick!("While idle", "", IdleBehavior, idle.behavior),
        tog!("Count Windows input in Studio as activity", "", idle.use_system_input),
        tog!("Hide presence when Studio is in the background", "When off, presence stays visible while you use other apps.", idle.hide_when_unfocused),
        note("Three different things: Studio inactivity means the plugin saw no edits, selections or script activity. Windows inactivity means no keyboard or mouse input at all, read from a single counter Windows keeps. Studio losing focus means another window is in front. No keys or mouse movements are recorded, and only the focused window is ever looked at, to see whether it is Studio."),
        section("Connection"),
        text(
            "Local port",
            "1024\u{2013}65535. Set the same port in the Studio plugin panel.",
            TextStyle::Inline,
            |c| c.general.port.to_string(),
            |c, v| {
                if let Ok(port) = v.trim().parse::<u16>() {
                    c.general.port = port;
                }
            },
        ),
        button("Apply port", "Restarts the local connection on the port above.", "Restart", |ui| ui.restart_server()),
        section("Updates"),
        tog!("Check for updates when the app starts", "Contacts GitHub once per start. Nothing is downloaded automatically.", general.check_updates_on_start),
        button("Updates", "", "Check now", |ui| ui.check_updates()),
        value("Status", |ui| {
            let status = ui.state().rt.update.clone();
            let tone = if matches!(status, UpdateStatus::Available(_)) { Tone::Good } else { Tone::Plain };
            (status.describe(), tone)
        }),
        button("Release page", "Opens in your browser. Downloads list SHA-256 checksums.", "Open", |_| platform::open_external(brand::RELEASES_URL)),
        section("Settings"),
        button("Export settings", "Saves everything except the pairing secret.", "Export", |ui| ui.export_settings()),
        button("Import settings", "Importing never turns sharing on by itself.", "Import", |ui| ui.import_settings()),
        button("General settings", "", "Reset section", |ui| {
            ui.core.update_config(|c| c.reset_section(Section::General));
            ui.restart_server();
        }),
        button("All settings", "Returns every page to its defaults and turns sharing off until you enable it again.", "Reset everything", |ui| {
            if !confirmed(ui, 2) {
                return;
            }
            ui.core.update_config(|c| {
                let setup = c.setup_complete;
                *c = Config::default();
                c.setup_complete = setup;
            });
            ui.restart_server();
            ui.apply_appearance();
        }),
    ]
}

fn advanced() -> Vec<Row> {
    vec![
        title("Advanced", "Diagnostics and repair."),
        section("Status"),
        value("Companion version", |_| (brand::APP_VERSION.into(), Tone::Plain)),
        value("Plugin version", |ui| {
            (ui.state().rt.plugin_version.clone().unwrap_or_else(|| "Unknown until Studio connects".into()), Tone::Plain)
        }),
        value("Protocol version", |_| {
            (
                if PROTOCOL_MIN == PROTOCOL_MAX { PROTOCOL_MAX.to_string() } else { format!("{PROTOCOL_MIN}\u{2013}{PROTOCOL_MAX}") },
                Tone::Plain,
            )
        }),
        value("Local server", |ui| {
            let status = ui.state().rt.server.clone();
            let tone = if matches!(status, ServerStatus::Listening(_)) { Tone::Good } else { Tone::Bad };
            (status.describe(), tone)
        }),
        value("Discord", discord_value),
        value("Last update sent", |ui| (ago(ui.state().rt.last_update_unix), Tone::Plain)),
        value("Last error", |ui| match ui.state().rt.last_error.clone() {
            Some(error) => (error, Tone::Warn),
            None => ("None".into(), Tone::Muted),
        }),
        value("Memory and CPU", |ui| match ui.stats.get() {
            Some((stats, _, cpu)) => (
                format!(
                    "{:.1} MB private \u{b7} {:.1} MB working set \u{b7} {:.1}% CPU",
                    stats.private_bytes as f64 / 1048576.0,
                    stats.working_set_bytes as f64 / 1048576.0,
                    cpu
                ),
                Tone::Plain,
            ),
            None => ("Measuring\u{2026}".into(), Tone::Muted),
        }),
        note("Memory and CPU are measured only while this page is open, and include this window."),
        section("Repair"),
        button("Discord connection", "", "Reconnect", |ui| ui.core.request_reconnect()),
        button("Local connection", "Restarts the server the Studio plugin talks to.", "Restart", |ui| ui.restart_server()),
        button("Clear presence", "Removes your presence now by pausing sharing until you resume.", "Clear", |ui| ui.core.pause(None)),
        button("Pairing", "Forgets the paired plugin. You will need to pair again.", "Reset pairing", |ui| {
            if confirmed(ui, 1) {
                ui.core.reset_pairing();
            }
        }),
        section("Pairing"),
        button(
            "Pair the Studio plugin",
            "Shows a six-digit code for five minutes. Type it into the Studio Presence panel in Studio.",
            "Show code",
            |ui| {
                ui.core.begin_pairing();
            },
        ),
        row("Pairing code", "", Kind::Value { get: Box::new(pairing_value), large: true }),
        section("Support"),
        button("Logs", "Logs hold connection events and error codes, never project or script names.", "Open folder", |ui| {
            let folder = ui.core.paths.log_dir();
            let _ = std::fs::create_dir_all(&folder);
            platform::open_external(&folder.display().to_string());
        }),
        button("Diagnostic report", "Versions and connection states only. Safe to paste into a bug report.", "Copy", |ui| {
            ui.copy_text(&ui.core.diagnostic_report());
            ui.set_status("Diagnostic report copied.");
        }),
    ]
}

fn about() -> Vec<Row> {
    vec![
        title("About", brand::APP_DESCRIPTION),
        value("Version", |_| (brand::APP_VERSION.into(), Tone::Plain)),
        value("License", |_| (brand::LICENSE_NAME.into(), Tone::Plain)),
        button("Source code", "", "GitHub", |_| platform::open_external(brand::REPO_URL)),
        button("Studio plugin", "Installs or updates the plugin bundled with this version.", "Install plugin", |ui| ui.install_plugin()),
        button("Report a bug", "", "Open issue", |_| platform::open_external(brand::ISSUES_URL)),
        button("Request a feature", "", "Open issue", |_| platform::open_external(brand::ISSUES_URL)),
        button("Updates", "", "Check now", |ui| {
            ui.check_updates();
            ui.show_page(PageId::General);
        }),
        note("Inspired by VSCord and the Discord presence extensions for Visual Studio Code. Built with Rust, windows-sys, serde and serde_json."),
        note(brand::DISCLAIMER),
    ]
}

pub fn build(ui: &Ui, page: PageId) -> Vec<Row> {
    match page {
        PageId::Setup => setup(),
        PageId::Home => home(ui),
        PageId::Presence => presence(),
        PageId::Privacy => privacy(),
        PageId::Sessions => sessions(ui),
        PageId::Appearance => appearance(),
        PageId::General => general(),
        PageId::Advanced => advanced(),
        PageId::About => about(),
    }
}
