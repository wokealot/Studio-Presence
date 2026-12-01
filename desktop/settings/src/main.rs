//! The Studio Presence settings window.
//!
//! A separate program from the tray app: it is started on demand, shows what
//! the tray app reports over its loopback API, and exits when closed.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod client;
mod pages;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{json, Value};
use slint::{CloseRequestResponse, Color, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use studio_presence::config::{unix_now, Config, Density, Extension, Theme as ThemeChoice};
use studio_presence::{formatter, presence};

use client::Client;
use pages::{Act, Item};

slint::include_modules!();

/// The open page and its sections of rows.
type Shown = (String, Vec<(String, Vec<Item>)>);

struct App {
    window: AppWindow,
    client: RefCell<Option<Client>>,
    state: RefCell<Value>,
    config: RefCell<Config>,
    acts: RefCell<HashMap<String, Act>>,
    /// The rows currently shown, to update only what changed.
    shown: RefCell<Shown>,
    row_models: RefCell<Vec<Rc<VecModel<Row>>>>,
    toast_seq: Cell<Option<u64>>,
    focus_seq: Cell<Option<u64>>,
    toast_timer: Timer,
    dark_applied: Cell<Option<bool>>,
    started_tray: Cell<bool>,
}

fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
}

fn text(value: &Value) -> SharedString {
    value.as_str().unwrap_or_default().into()
}

fn tone(value: &Value) -> i32 {
    value.as_i64().unwrap_or(0) as i32
}

fn to_row(id: &str, item: &Item) -> Row {
    let options: Vec<SharedString> = item.options.iter().map(SharedString::from).collect();
    Row {
        id: id.into(),
        kind: item.kind,
        label: item.label.as_str().into(),
        desc: item.desc.as_str().into(),
        icon: SharedString::new(),
        on: item.on,
        index: item.index as i32,
        options: ModelRc::new(VecModel::from(options)),
        text: item.text.as_str().into(),
        tone: item.tone,
        primary: item.primary,
        big: item.big,
    }
}

impl App {
    fn toast(self: &Rc<Self>, message: &str) {
        self.window.set_toast(message.into());
        let app = Rc::downgrade(self);
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_secs(4), move || {
            if let Some(app) = app.upgrade() {
                app.window.set_toast(SharedString::new());
            }
        });
    }

    /// Asks the tray app for its state, finding it again if it restarted.
    fn poll(self: &Rc<Self>) {
        let fresh = self.client.borrow().as_ref().and_then(Client::state);
        let fresh = fresh.or_else(|| {
            *self.client.borrow_mut() = Client::locate();
            self.client.borrow().as_ref().and_then(Client::state)
        });
        match fresh {
            Some(state) => self.apply(state),
            None => {
                self.window.set_connected(false);
                if !self.started_tray.replace(true) {
                    start_tray_app();
                }
            }
        }
    }

    fn send(self: &Rc<Self>, path: &str, body: &Value) {
        let reply = self.client.borrow().as_ref().and_then(|client| client.post(path, &body.to_string()));
        match reply {
            Some(state) => self.apply(state),
            None => self.toast("That didn't go through. Is Studio Presence still running?"),
        }
    }

    fn action(self: &Rc<Self>, action: &Value) {
        self.send("/ui/v1/action", action);
    }

    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Config)) {
        let mut config = self.config.borrow().clone();
        change(&mut config);
        let body = serde_json::to_value(&config).unwrap_or(Value::Null);
        self.send("/ui/v1/config", &body);
    }

    fn open_page(self: &Rc<Self>, page: &str) {
        self.window.set_page(page.into());
        self.render();
    }

    fn apply(self: &Rc<Self>, state: Value) {
        if let Ok(config) = serde_json::from_value::<Config>(state["config"].clone()) {
            *self.config.borrow_mut() = config;
        }
        *self.state.borrow_mut() = state;
        self.window.set_connected(true);
        self.render();
    }

    /// Pushes the latest state into the window.
    fn render(self: &Rc<Self>) {
        let state = self.state.borrow();
        let config = self.config.borrow();
        let window = &self.window;

        let dark = match config.appearance.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => !state["system_light"].as_bool().unwrap_or(false),
        };
        let theme = window.global::<Theme>();
        let accent = config.appearance.accent.rgb();
        theme.set_dark(dark);
        theme.set_accent(Color::from_rgb_u8((accent >> 16) as u8, (accent >> 8) as u8, accent as u8));
        theme.set_compact(config.appearance.density == Density::Compact);
        if self.dark_applied.replace(Some(dark)) != Some(dark) {
            native::set_dark_title_bar(window.window(), dark);
        }

        let sessions = state["sessions"].as_array().map_or(0, Vec::len);
        let mut nav = vec![
            ("home", "Home", "home"),
            ("presence", "Presence", "code"),
            ("privacy", "Privacy", "shield"),
            ("sessions", "Sessions", "layers"),
            ("appearance", "Appearance", "brush"),
            ("general", "General", "settings"),
            ("advanced", "Advanced", "sliders"),
            ("about", "About", "info"),
        ];
        if !config.setup_complete {
            nav.insert(0, ("setup", "Setup", "check"));
        }
        let nav: Vec<NavEntry> = nav
            .into_iter()
            .map(|(id, label, icon)| NavEntry {
                id: id.into(),
                label: label.into(),
                icon: icon.into(),
                badge: if id == "sessions" && sessions > 0 { sessions.to_string().into() } else { SharedString::new() },
            })
            .collect();
        let same_nav = window.get_nav().iter().eq(nav.iter().cloned());
        if !same_nav {
            window.set_nav(ModelRc::new(VecModel::from(nav)));
        }

        window.set_version(text(&state["version"]));
        window.set_status_text(text(&state["status"]["text"]));
        window.set_status_tone(tone(&state["status"]["tone"]));

        let now = unix_now();
        let preview = &state["preview"];
        let buttons: Vec<&str> =
            preview["buttons"].as_array().map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        window.set_preview(PreviewData {
            live: preview["live"].as_bool().unwrap_or(false),
            details: text(&preview["details"]),
            state: text(&preview["state"]),
            elapsed: preview["start"]
                .as_u64()
                .map(|start| format!("{} elapsed", clock(now.saturating_sub(start))).into())
                .unwrap_or_default(),
            buttons: buttons.join("  \u{b7}  ").into(),
            small_image: preview["small_image"].as_bool().unwrap_or(false),
            note: text(&preview["note"]),
        });
        let fields = presence::sample_fields();
        let template = &config.templates.editing;
        let max = config.presence.max_length as usize;
        window.set_sample_preview(PreviewData {
            live: true,
            details: formatter::truncate(&formatter::render(&template.details, &fields), max).into(),
            state: formatter::truncate(&formatter::render(&template.state, &fields), max).into(),
            elapsed: if config.visibility.elapsed { "01:24:36 elapsed".into() } else { SharedString::new() },
            buttons: SharedString::new(),
            small_image: config.visibility.small_image,
            note: SharedString::new(),
        });

        let view = &state["view"];
        let extension = match config.presence.extension {
            Extension::Luau => ".luau",
            Extension::Lua => ".lua",
            Extension::None => "",
        };
        let script = view["script"].as_str();
        let code = state["pairing"]["code"].as_str().filter(|code| code.len() == 6);
        window.set_dashboard(Dashboard {
            hero_title: text(&state["hero"]["title"]),
            hero_detail: text(&state["hero"]["detail"]),
            hero_active: state["hero"]["active"].as_bool().unwrap_or(false),
            enabled: config.enabled,
            discord_status: text(&state["discord"]["text"]),
            discord_tone: tone(&state["discord"]["tone"]),
            studio_status: text(&state["studio"]["text"]),
            studio_tone: tone(&state["studio"]["tone"]),
            sessions_text: match sessions {
                0 => "No Studio instances".into(),
                1 => "1 Studio instance".into(),
                count => format!("{count} Studio instances").into(),
            },
            pill_text: text(&state["pill"]["text"]),
            pill_tone: tone(&state["pill"]["tone"]),
            project: text(&view["project"]),
            script: script.map(|name| format!("{name}{extension}").into()).unwrap_or_default(),
            language: if script.is_some() { "Luau".into() } else { SharedString::new() },
            session_time: view["started"].as_u64().map(|started| clock(now.saturating_sub(started)).into()).unwrap_or_default(),
            startup: state["startup"].as_bool().unwrap_or(false),
            privacy: config.privacy.privacy_mode,
            paired: state["paired"].as_bool().unwrap_or(false),
            pairing_code: code.map(|code| format!("{} {}", &code[..3], &code[3..]).into()).unwrap_or_default(),
            notice: text(&state["notice"]),
        });

        let seq = state["toast"]["seq"].as_u64().unwrap_or(0);
        if self.toast_seq.replace(Some(seq)).is_some_and(|previous| previous != seq) {
            self.toast(state["toast"]["text"].as_str().unwrap_or_default());
        }
        let focus = state["focus"].as_u64().unwrap_or(0);
        if self.focus_seq.replace(Some(focus)).is_some_and(|previous| previous != focus) {
            if let Some(page) = state["focus_page"].as_str() {
                window.set_page(page.into());
            }
            native::bring_to_front(window.window());
        }

        let page = window.get_page().to_string();
        if page == "home" {
            return;
        }
        let built = pages::build(&page, &config, &state);
        window.set_page_title(built.title.as_str().into());
        window.set_page_subtitle(built.subtitle.as_str().into());
        let mut acts = HashMap::new();
        let mut items = Vec::new();
        for (s, (title, rows)) in built.sections.into_iter().enumerate() {
            let mut section = Vec::new();
            for (r, (item, act)) in rows.into_iter().enumerate() {
                if let Some(act) = act {
                    acts.insert(format!("{s}:{r}"), act);
                }
                section.push(item);
            }
            items.push((title, section));
        }
        *self.acts.borrow_mut() = acts;

        let mut shown = self.shown.borrow_mut();
        let same_shape =
            shown.0 == page
                && shown.1.len() == items.len()
                && shown.1.iter().zip(&items).all(|(old, new)| {
                    old.0 == new.0 && old.1.len() == new.1.len() && old.1.iter().zip(&new.1).all(|(a, b)| a.kind == b.kind)
                });
        if same_shape {
            // Only touch rows whose content changed, so focus, open menus and scroll position survive.
            let models = self.row_models.borrow();
            for (s, (_, rows)) in items.iter().enumerate() {
                for (r, item) in rows.iter().enumerate() {
                    if shown.1[s].1[r] != *item {
                        models[s].set_row_data(r, to_row(&format!("{s}:{r}"), item));
                    }
                }
            }
        } else {
            let mut models = Vec::new();
            let sections: Vec<Section> = items
                .iter()
                .enumerate()
                .map(|(s, (title, rows))| {
                    let rows: Vec<Row> = rows.iter().enumerate().map(|(r, item)| to_row(&format!("{s}:{r}"), item)).collect();
                    let model = Rc::new(VecModel::from(rows));
                    models.push(Rc::clone(&model));
                    Section { title: title.as_str().into(), rows: ModelRc::from(model) }
                })
                .collect();
            *self.row_models.borrow_mut() = models;
            window.set_sections(ModelRc::new(VecModel::from(sections)));
        }
        *shown = (page, items);
    }

    /// Runs what the row with this id is bound to.
    fn run(self: &Rc<Self>, id: &str, input: Input) {
        let Some(act) = self.acts.borrow_mut().remove(id) else {
            return;
        };
        match (act, input) {
            (Act::Toggle(set), Input::Bool(value)) => self.change(|config| set(config, value)),
            (Act::Choice(set), Input::Index(index)) => self.change(|config| set(config, index)),
            (Act::Text(set), Input::Text(value)) => self.change(|config| set(config, value)),
            (Act::Send(action), _) => self.action(&action),
            (Act::SendChoice(make), Input::Index(index)) => self.action(&make(index)),
            (Act::SendToggle(make), Input::Bool(value)) => self.action(&make(value)),
            (Act::SendThenOpen(action, page), _) => {
                self.action(&action);
                self.open_page(page);
            }
            (Act::Confirm(action, message), Input::Click) => {
                self.window.set_confirm_text(message.into());
                self.window.set_confirm_id(id.into());
                self.acts.borrow_mut().insert(id.to_owned(), Act::Confirm(action, message));
            }
            (Act::Confirm(action, _), Input::Confirmed) => self.action(&action),
            _ => {}
        }
        // `change` and `action` rebuilt the rows, which also restored this binding.
    }
}

enum Input {
    Bool(bool),
    Index(usize),
    Text(String),
    Click,
    Confirmed,
}

/// Starts the tray app when this window was opened without it.
fn start_tray_app() {
    let Some(program) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("StudioPresence.exe"))) else {
        return;
    };
    if program.exists() {
        let _ = std::process::Command::new(program).arg("--minimized").spawn();
    }
}

#[cfg(windows)]
mod native {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};

    fn handle(window: &slint::Window) -> Option<HWND> {
        match window.window_handle().window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub fn bring_to_front(window: &slint::Window) {
        if let Some(handle) = handle(window) {
            // SAFETY: `handle` is this process's own live top-level window.
            unsafe {
                if IsIconic(handle) != 0 {
                    ShowWindow(handle, SW_RESTORE);
                }
                SetForegroundWindow(handle);
            }
        }
    }

    pub fn set_dark_title_bar(window: &slint::Window, dark: bool) {
        const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
        if let Some(handle) = handle(window) {
            let value = i32::from(dark);
            // SAFETY: passes a pointer to a live i32 with its exact size.
            unsafe { DwmSetWindowAttribute(handle, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const value).cast(), 4) };
        }
    }
}

#[cfg(not(windows))]
mod native {
    pub fn bring_to_front(_window: &slint::Window) {}
    pub fn set_dark_title_bar(_window: &slint::Window, _dark: bool) {}
}

fn main() -> Result<(), slint::PlatformError> {
    let window = AppWindow::new()?;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--page" {
            if let Some(page) = arguments.next() {
                window.set_page(page.into());
            }
        }
    }

    let app = Rc::new(App {
        window,
        client: RefCell::new(Client::locate()),
        state: RefCell::new(Value::Null),
        config: RefCell::new(Config::default()),
        acts: RefCell::new(HashMap::new()),
        shown: RefCell::new((String::new(), Vec::new())),
        row_models: RefCell::new(Vec::new()),
        toast_seq: Cell::new(None),
        focus_seq: Cell::new(None),
        toast_timer: Timer::default(),
        dark_applied: Cell::new(None),
        started_tray: Cell::new(false),
    });
    app.poll();

    let window = &app.window;
    let handle = Rc::clone(&app);
    window.on_navigate(move |page| handle.open_page(&page));
    let handle = Rc::clone(&app);
    window.on_toggled(move |id, value| match id.as_str() {
        "enabled" if value && !handle.config.borrow().setup_complete => handle.open_page("setup"),
        "enabled" => handle.change(|config| config.enabled = value),
        "privacy.privacy_mode" => handle.change(|config| config.privacy.privacy_mode = value),
        "startup" => handle.action(&json!({ "action": "startup", "on": value })),
        id => handle.run(id, Input::Bool(value)),
    });
    let handle = Rc::clone(&app);
    window.on_chosen(move |id, index| handle.run(&id, Input::Index(index.max(0) as usize)));
    let handle = Rc::clone(&app);
    window.on_edited(move |id, value| handle.run(&id, Input::Text(value.to_string())));
    let handle = Rc::clone(&app);
    window.on_clicked(move |id| match id.as_str() {
        "pair" => handle.action(&json!({ "action": "pair" })),
        id => handle.run(id, Input::Click),
    });
    let handle = Rc::clone(&app);
    window.on_confirmed(move |id| handle.run(&id, Input::Confirmed));
    let handle = Rc::clone(&app);
    window.window().on_close_requested(move || {
        if !handle.config.borrow().general.close_to_tray && handle.window.get_connected() {
            handle.action(&json!({ "action": "exit" }));
        }
        CloseRequestResponse::HideWindow
    });

    let timer = Timer::default();
    let handle = Rc::clone(&app);
    timer.start(TimerMode::Repeated, Duration::from_millis(500), move || handle.poll());

    app.window.run()
}
