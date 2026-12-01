//! The tray icon and its menu, owned by a hidden window.
//!
//! The settings window is a separate program (`StudioPresenceSettings.exe`)
//! that this one starts on demand, so nothing of it stays in memory once it is
//! closed. Everything here runs on the main thread.

mod gfx;

use std::cell::{Cell, RefCell};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use studio_presence::app::{Core, DiscordStatus, ServerStatus, State, UiCommand};
use studio_presence::brand;
use studio_presence::config::{Config, SessionMode};
use studio_presence::platform::{self, wide, DiscordConnector};
use studio_presence::presence::Foreground;
use studio_presence::server::{self, ServerHandle};
use studio_presence::updates::UpdateStatus;
use studio_presence::{config, discord, security, uiapi};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_STATE: u32 = WM_APP + 2;
pub const WM_SHOW: u32 = WM_APP + 4;
const EVENT_SYSTEM_FOREGROUND: u32 = 3;
const STUDIO_TIMER: usize = 1;

const OWNER_CLASS: &str = "StudioPresenceOwner";

mod command {
    pub const OPEN: usize = 1;
    pub const ENABLE: usize = 2;
    pub const PAUSE_15: usize = 3;
    pub const PAUSE_60: usize = 4;
    pub const PAUSE_UNTIL_RESUMED: usize = 5;
    pub const RESUME: usize = 6;
    pub const PRIVACY: usize = 7;
    pub const STARTUP: usize = 8;
    pub const RECONNECT: usize = 9;
    pub const UPDATES: usize = 10;
    pub const EXIT: usize = 11;
    pub const SESSION_AUTO: usize = 99;
    pub const SESSION_FIRST: usize = 100;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Connected,
    WaitingForStudio,
    WaitingForDiscord,
    Paused,
    Error,
}

pub struct Ui {
    pub core: Arc<Core>,
    pub owner: Cell<HWND>,
    /// The settings window process, while one we started is running.
    settings: RefCell<Option<Child>>,
    tray_state: Cell<Option<TrayState>>,
    tray_icon: Cell<HICON>,
    server: RefCell<Option<ServerHandle>>,
    worker: RefCell<Option<JoinHandle<()>>>,
    studio_timer: Cell<bool>,
    hook: Cell<HWINEVENTHOOK>,
    taskbar_created: Cell<u32>,
}

static NOTIFY_TARGET: AtomicIsize = AtomicIsize::new(0);
static NOTIFY_PENDING: AtomicBool = AtomicBool::new(false);
static UI: AtomicIsize = AtomicIsize::new(0);

/// The interface state. Only valid on the main thread, after `run` has started.
pub fn ui() -> Option<&'static Ui> {
    let pointer = UI.load(Ordering::Relaxed) as *const Ui;
    // SAFETY: the pointer is either null or a `Box<Ui>` leaked in `run`, which is
    // never freed, and `Ui` is only touched from the thread that created it.
    unsafe { pointer.as_ref() }
}

impl Ui {
    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.core.lock()
    }

    pub fn config(&self) -> Config {
        self.core.lock().config.clone()
    }

    pub fn set_status(&self, message: &str) {
        self.core.toast(message);
        self.core.notify_ui();
    }

    pub fn restart_server(&self) {
        let previous = self.server.borrow_mut().take();
        if let Some(handle) = previous {
            handle.stop();
        }
        let port = self.config().general.port;
        *self.server.borrow_mut() = server::start(Arc::clone(&self.core), port).ok();
        self.core.publish_ui_endpoint(port);
        self.core.notify_ui();
    }

    pub fn check_updates(&self) {
        uiapi::check_updates_in_background(&self.core);
    }

    pub fn copy_text(&self, text: &str) {
        let data = wide(text);
        // SAFETY: the clipboard is opened and closed around the transfer; the global
        // block is sized for `data`, and ownership passes to the clipboard on success.
        unsafe {
            if OpenClipboard(self.owner.get()) == 0 {
                return;
            }
            EmptyClipboard();
            let block = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
            if !block.is_null() {
                let target = GlobalLock(block).cast::<u16>();
                if !target.is_null() {
                    std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
                    GlobalUnlock(block);
                    SetClipboardData(13, block);
                }
            }
            CloseClipboard();
        }
    }

    fn file_dialog(&self, save: bool) -> Option<String> {
        let mut path = [0u16; 520];
        if save {
            let name = wide("StudioPresence-settings.json");
            path[..name.len()].copy_from_slice(&name);
        }
        let filter: Vec<u16> = "Settings (*.json)\0*.json\0All files\0*.*\0\0".encode_utf16().collect();
        let extension = wide("json");
        // SAFETY: lets the dialog come to the front even though the tray app has no visible window.
        unsafe { SetForegroundWindow(self.owner.get()) };
        let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = self.owner.get();
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = path.len() as u32;
        dialog.lpstrDefExt = extension.as_ptr();
        dialog.Flags = if save { OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST } else { OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST };
        // SAFETY: every pointer in `dialog` refers to a buffer that outlives the call.
        let chosen = unsafe {
            if save {
                GetSaveFileNameW(&mut dialog)
            } else {
                GetOpenFileNameW(&mut dialog)
            }
        };
        (chosen != 0).then(|| platform::from_wide(&path))
    }

    pub fn export_settings(&self) {
        let Some(path) = self.file_dialog(true) else {
            return;
        };
        let text = self.config().to_json();
        match config::write_atomic(std::path::Path::new(&path), text.as_bytes()) {
            Ok(()) => self.set_status("Settings exported. The pairing secret is never included."),
            Err(_) => self.set_status("Could not write the export file."),
        }
    }

    pub fn import_settings(&self) {
        let Some(path) = self.file_dialog(false) else {
            return;
        };
        let imported = std::fs::read_to_string(&path).ok().and_then(|text| Config::from_json(&text).ok());
        match imported {
            Some(mut imported) => {
                // Importing never turns sharing on by itself.
                let current = self.config();
                imported.enabled = current.enabled && imported.setup_complete;
                imported.setup_complete = current.setup_complete;
                let port_changed = imported.general.port != current.general.port;
                self.core.update_config(|config| *config = imported);
                if port_changed {
                    self.restart_server();
                }
                self.set_status("Settings imported.");
            }
            None => self.set_status("That file is not a valid settings file. Nothing was changed."),
        }
    }

    /// Shows the settings window, starting its program if it is not already open.
    pub fn open_window(&self, page: Option<&str>) {
        let mut settings = self.settings.borrow_mut();
        if let Some(child) = settings.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                // SAFETY: plain call; lets that process bring its window to the front.
                unsafe { AllowSetForegroundWindow(child.id()) };
                let mut state = self.state();
                state.rt.focus_ui = state.rt.focus_ui.wrapping_add(1);
                state.rt.focus_page = page.map(str::to_owned);
                return;
            }
        }
        let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(brand::SETTINGS_EXE)));
        let mut command = Command::new(program.unwrap_or_else(|| brand::SETTINGS_EXE.into()));
        if let Some(page) = page {
            command.args(["--page", page]);
        }
        match command.spawn() {
            Ok(child) => *settings = Some(child),
            Err(error) => {
                *settings = None;
                self.core.log.write(&format!("could not start the settings window: {error}"));
                self.balloon("The settings window could not be opened. Reinstalling Studio Presence should fix this.");
            }
        }
    }

    /// Runs what the settings window asked for that needs this thread.
    fn run_pending(&self) {
        let pending = std::mem::take(&mut self.state().rt.pending);
        for command in pending {
            match command {
                UiCommand::RestartServer => self.restart_server(),
                UiCommand::ExportSettings => self.export_settings(),
                UiCommand::ImportSettings => self.import_settings(),
                UiCommand::CopyDiagnostics => {
                    self.copy_text(&self.core.diagnostic_report());
                    self.set_status("Diagnostic report copied.");
                }
                UiCommand::CheckUpdates => self.check_updates(),
                UiCommand::InstallUpdate => uiapi::install_update_in_background(&self.core),
                // SAFETY: plain call that ends the message loop.
                UiCommand::Exit => unsafe { PostQuitMessage(0) },
            }
        }
    }

    fn balloon(&self, message: &str) {
        let mut data = self.tray_data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        for (target, source) in [(&mut data.szInfoTitle[..], brand::APP_NAME), (&mut data.szInfo[..], message)] {
            let text = wide(source);
            let length = text.len().min(target.len() - 1);
            target[..length].copy_from_slice(&text[..length]);
        }
        // SAFETY: `data` is fully initialised and refers to our tray icon.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    fn sync_foreground_hook(&self) {
        let needed = {
            let state = self.state();
            let config = &state.config;
            config.enabled
                && (config.idle.hide_when_unfocused
                    || config.sessions.mode == SessionMode::Foreground
                    || (config.idle.enabled && config.idle.use_system_input))
        };
        let hook = self.hook.get();
        if needed && hook.is_null() {
            // SAFETY: the callback is a plain function that lives for the whole process;
            // out-of-context hooks are delivered through this thread's message loop.
            let hook =
                unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(foreground_changed), 0, 0, 0) };
            self.hook.set(hook);
            self.state().rt.foreground = platform::foreground();
        } else if !needed && !hook.is_null() {
            // SAFETY: `hook` was returned by SetWinEventHook and is removed once.
            unsafe { UnhookWinEvent(hook) };
            self.hook.set(null_mut());
            self.state().rt.foreground = Foreground::Unknown;
        }
    }

    fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.owner.get();
        data.uID = 1;
        data
    }

    fn describe_tray(&self) -> (TrayState, String) {
        let state = self.state();
        let now = Instant::now();
        let tray = if matches!(state.rt.server, ServerStatus::Failed(_))
            || matches!(state.rt.discord, DiscordStatus::InvalidApplicationId | DiscordStatus::Error(_))
        {
            TrayState::Error
        } else if !state.config.enabled || state.paused(now) {
            TrayState::Paused
        } else if state.sessions.is_empty() {
            TrayState::WaitingForStudio
        } else if state.rt.discord != DiscordStatus::Connected {
            TrayState::WaitingForDiscord
        } else {
            TrayState::Connected
        };
        let detail = match tray {
            TrayState::Error => "Needs attention",
            TrayState::Paused if !state.config.enabled => "Rich Presence is off",
            TrayState::Paused => "Sharing is paused",
            TrayState::WaitingForStudio => "Waiting for Roblox Studio",
            TrayState::WaitingForDiscord => "Waiting for Discord",
            TrayState::Connected => "Sharing your Studio activity",
        };
        (tray, format!("{} \u{2013} {}", brand::APP_NAME, detail))
    }

    /// Adds or refreshes the tray icon. `force` re-adds it after Explorer restarts.
    fn update_tray(&self, force: bool) {
        let (tray, tip) = self.describe_tray();
        if !force && self.tray_state.get() == Some(tray) {
            return;
        }
        let previous = self.tray_state.replace(Some(tray));
        let accent = self.config().appearance.accent.rgb();
        let dot = match tray {
            TrayState::Connected => 0x3FB950,
            TrayState::WaitingForStudio => 0x8B949E,
            TrayState::WaitingForDiscord => 0xD29922,
            TrayState::Paused => 0x58A6FF,
            TrayState::Error => 0xF85149,
        };
        // SAFETY: plain metric query.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let icon = gfx::status_icon(size, accent, (dot, 0x15181D));
        let mut data = self.tray_data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon;
        let tip = wide(&tip);
        let length = tip.len().min(data.szTip.len() - 1);
        data.szTip[..length].copy_from_slice(&tip[..length]);
        let notify = previous.is_some()
            && tray == TrayState::Connected
            && previous != Some(TrayState::Connected)
            && self.config().general.notifications;
        if notify {
            data.uFlags |= NIF_INFO;
            data.dwInfoFlags = NIIF_INFO;
            for (target, source) in [
                (&mut data.szInfoTitle[..], brand::APP_NAME),
                (&mut data.szInfo[..], "Connected. Your Studio activity is showing on Discord."),
            ] {
                let text = wide(source);
                let length = text.len().min(target.len() - 1);
                target[..length].copy_from_slice(&text[..length]);
            }
        }
        // SAFETY: `data` is fully initialised and refers to our owner window.
        unsafe {
            if force || previous.is_none() {
                Shell_NotifyIconW(NIM_ADD, &data);
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &data);
            } else {
                Shell_NotifyIconW(NIM_MODIFY, &data);
            }
            let old = self.tray_icon.replace(icon);
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
    }

    fn show_tray_menu(&self) {
        let (enabled, privacy, paused, mode, manual, sessions, update) = {
            let state = self.state();
            let sessions: Vec<(String, String)> = state.sessions.iter().map(|s| (s.id.clone(), s.display_name().to_owned())).collect();
            (
                state.config.enabled,
                state.config.privacy.privacy_mode,
                state.paused(Instant::now()),
                state.config.sessions.mode,
                state.sessions.manual.clone(),
                sessions,
                state.rt.update.clone(),
            )
        };
        let (_, tip) = self.describe_tray();
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        // SAFETY: the menus are created, shown and destroyed here; all strings are
        // NUL-terminated temporaries that outlive each call.
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            let add = |menu: HMENU, flags: u32, id: usize, label: &str| {
                AppendMenuW(menu, MF_STRING | flags, id, wide(label).as_ptr());
            };
            add(menu, 0, command::OPEN, &format!("Open {}", brand::APP_NAME));
            add(menu, MF_GRAYED, 0, tip.split(" \u{2013} ").last().unwrap_or(""));
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add(menu, check(enabled), command::ENABLE, "Enable Rich Presence");
            add(menu, check(privacy), command::PRIVACY, "Privacy mode");
            let pause = CreatePopupMenu();
            add(pause, 0, command::PAUSE_15, "For 15 minutes");
            add(pause, 0, command::PAUSE_60, "For 1 hour");
            add(pause, 0, command::PAUSE_UNTIL_RESUMED, "Until I resume");
            AppendMenuW(menu, MF_POPUP | if paused { MF_GRAYED } else { 0 }, pause as usize, wide("Pause sharing").as_ptr());
            add(menu, if paused { 0 } else { MF_GRAYED }, command::RESUME, "Resume sharing");
            let session_menu = CreatePopupMenu();
            add(session_menu, check(mode != SessionMode::Manual), command::SESSION_AUTO, "Choose automatically");
            for (index, (id, name)) in sessions.iter().enumerate().take(16) {
                let selected = mode == SessionMode::Manual && manual.as_deref() == Some(id.as_str());
                add(session_menu, check(selected), command::SESSION_FIRST + index, name);
            }
            AppendMenuW(
                menu,
                MF_POPUP | if sessions.is_empty() { MF_GRAYED } else { 0 },
                session_menu as usize,
                wide("Active Studio session").as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add(menu, check(platform::startup_enabled()), command::STARTUP, "Start with Windows");
            add(menu, 0, command::RECONNECT, "Reconnect");
            let update_label = match &update {
                UpdateStatus::Available(version) => format!("Update available: {version}"),
                _ => "Check for updates".into(),
            };
            add(menu, 0, command::UPDATES, &update_label);
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add(menu, 0, command::EXIT, "Exit");
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            // Required so the menu closes when the user clicks elsewhere.
            SetForegroundWindow(self.owner.get());
            let chosen =
                TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, point.x, point.y, 0, self.owner.get(), null());
            DestroyMenu(menu);
            chosen as usize
        };
        match chosen {
            command::OPEN => self.open_window(None),
            command::ENABLE => {
                if !enabled && !self.config().setup_complete {
                    self.open_window(Some("setup"));
                } else {
                    self.core.update_config(|c| c.enabled = !enabled);
                }
            }
            command::PRIVACY => self.core.update_config(|c| c.privacy.privacy_mode = !privacy),
            command::PAUSE_15 => self.core.pause(Some(Duration::from_secs(15 * 60))),
            command::PAUSE_60 => self.core.pause(Some(Duration::from_secs(60 * 60))),
            command::PAUSE_UNTIL_RESUMED => self.core.pause(None),
            command::RESUME => self.core.resume(),
            command::STARTUP => {
                let _ = platform::set_startup(!platform::startup_enabled());
                self.core.notify_ui();
            }
            command::RECONNECT => {
                self.restart_server();
                self.core.request_reconnect();
            }
            command::UPDATES => match update {
                UpdateStatus::Available(_) => platform::open_external(brand::RELEASES_URL),
                _ => {
                    self.open_window(Some("general"));
                    self.check_updates();
                }
            },
            command::EXIT => {
                // SAFETY: plain call that ends the message loop.
                unsafe { PostQuitMessage(0) };
            }
            command::SESSION_AUTO => self.core.update_config(|c| {
                if c.sessions.mode == SessionMode::Manual {
                    c.sessions.mode = SessionMode::MostRecentlyActive;
                }
            }),
            id if id >= command::SESSION_FIRST => {
                if let Some((session, _)) = sessions.get(id - command::SESSION_FIRST) {
                    self.state().sessions.manual = Some(session.clone());
                    self.core.update_config(|c| c.sessions.mode = SessionMode::Manual);
                }
            }
            _ => {}
        }
    }

    fn sync_studio_timer(&self) {
        let needed = !self.state().sessions.is_empty();
        if needed == self.studio_timer.get() {
            return;
        }
        // SAFETY: the owner is this UI's live window and receives WM_TIMER on the tray thread.
        unsafe {
            if needed {
                self.studio_timer.set(SetTimer(self.owner.get(), STUDIO_TIMER, 1_000, None) != 0);
            } else {
                KillTimer(self.owner.get(), STUDIO_TIMER);
                self.studio_timer.set(false);
            }
        }
    }

    fn check_studio_closed(&self) {
        let running = platform::studio_running();
        let titles = if running == Some(true) { Some(platform::studio_window_titles()) } else { None };
        let mut state = self.state();
        if state.sessions.is_empty() {
            return;
        }
        let changed = if running == Some(false) {
            state.sessions.clear();
            state.rt.urgent = true;
            true
        } else {
            titles.is_some_and(|titles| state.sessions.confirm_open_windows(titles))
        };
        drop(state);
        if changed {
            self.core.changed();
        }
    }

    fn state_changed(&self) {
        self.run_pending();
        self.sync_studio_timer();
        apply_menu_theme(&self.config());
        self.sync_foreground_hook();
        self.update_tray(false);
    }
}

unsafe extern "system" fn foreground_changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(ui) = ui() {
        let foreground = platform::foreground();
        let changed = {
            let mut state = ui.state();
            let changed = state.rt.foreground != foreground;
            state.rt.foreground = foreground;
            changed
        };
        if changed {
            ui.core.wake_worker();
        }
    }
}

unsafe extern "system" fn owner_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = ui() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_TRAY => {
            match (lparam & 0xFFFF) as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_KEYSELECT => ui.open_window(None),
                WM_CONTEXTMENU | WM_RBUTTONUP => ui.show_tray_menu(),
                _ => {}
            }
            0
        }
        WM_STATE => {
            NOTIFY_PENDING.store(false, Ordering::SeqCst);
            ui.state_changed();
            0
        }
        WM_TIMER if wparam == STUDIO_TIMER => {
            ui.check_studio_closed();
            0
        }
        WM_SHOW => {
            ui.open_window(None);
            0
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                ui.shutdown();
            }
            0
        }
        _ if message == ui.taskbar_created.get() && message != 0 => {
            ui.update_tray(true);
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

const NIN_KEYSELECT: u32 = WM_USER + 1;

impl Ui {
    /// Clears the presence, stops the threads and removes the tray icon.
    fn shutdown(&self) {
        self.core.request_shutdown();
        if let Some(mut child) = self.settings.borrow_mut().take() {
            let _ = child.kill();
        }
        security::clear_ui_endpoint(&self.core.paths);
        let worker = self.worker.borrow_mut().take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        let server = self.server.borrow_mut().take();
        if let Some(server) = server {
            server.stop();
        }
        let data = self.tray_data();
        // SAFETY: removes the icon registered for our owner window.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        let hook = self.hook.replace(null_mut());
        if !hook.is_null() {
            // SAFETY: the hook was installed by this thread.
            unsafe { UnhookWinEvent(hook) };
        }
    }
}

/// The tray menu follows the app's theme setting.
fn apply_menu_theme(config: &Config) {
    platform::set_menu_theme(match config.appearance.theme {
        config::Theme::Dark => Some(true),
        config::Theme::Light => Some(false),
        config::Theme::System => None,
    });
}

pub fn run() {
    let minimized_flag = std::env::args().any(|a| a == "--minimized");
    // SAFETY: start-up calls on the main thread before any window exists. The mutex
    // handle is intentionally kept for the life of the process.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CreateMutexW(null(), 0, wide(brand::SINGLE_INSTANCE_MUTEX).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let existing = FindWindowW(wide(OWNER_CLASS).as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, WM_SHOW, 0, 0);
            }
            return;
        }
    }

    let core = Arc::new(Core::load(config::Paths::for_current_user()));
    let initial = core.lock().config.clone();
    apply_menu_theme(&initial);
    let ui: &'static Ui = Box::leak(Box::new(Ui {
        core: Arc::clone(&core),
        owner: Cell::new(null_mut()),
        settings: RefCell::new(None),
        tray_state: Cell::new(None),
        tray_icon: Cell::new(null_mut()),
        server: RefCell::new(None),
        worker: RefCell::new(None),
        studio_timer: Cell::new(false),
        hook: Cell::new(null_mut()),
        taskbar_created: Cell::new(0),
    }));
    UI.store(ui as *const Ui as isize, Ordering::SeqCst);

    // SAFETY: class registration and window creation with NUL-terminated names and a
    // window procedure that lives for the whole process.
    let owner = unsafe {
        let instance = GetModuleHandleW(null());
        let class_name = wide(OWNER_CLASS);
        let mut class: WNDCLASSEXW = std::mem::zeroed();
        class.cbSize = size_of::<WNDCLASSEXW>() as u32;
        class.lpfnWndProc = Some(owner_proc);
        class.hInstance = instance;
        class.lpszClassName = class_name.as_ptr();
        RegisterClassExW(&class);
        ui.taskbar_created.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        // A normal (never shown) top-level window, so it receives the TaskbarCreated broadcast.
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide(brand::APP_NAME).as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if owner.is_null() {
        core.log.write("could not create the owner window");
        return;
    }
    ui.owner.set(owner);
    NOTIFY_TARGET.store(owner as isize, Ordering::SeqCst);
    core.set_notifier(Box::new(|| {
        // Coalesces bursts of changes into one message for the interface thread.
        if !NOTIFY_PENDING.swap(true, Ordering::SeqCst) {
            let target = NOTIFY_TARGET.load(Ordering::SeqCst) as HWND;
            // SAFETY: PostMessageW may be called from any thread; a stale handle only makes it fail.
            unsafe { PostMessageW(target, WM_STATE, 0, 0) };
        }
    }));

    *ui.server.borrow_mut() = server::start(Arc::clone(&core), initial.general.port).ok();
    core.publish_ui_endpoint(initial.general.port);
    let worker_core = Arc::clone(&core);
    let worker = std::thread::Builder::new()
        .name("discord".into())
        .stack_size(256 * 1024)
        .spawn(move || discord::run(worker_core, Box::new(DiscordConnector), brand::DISCORD_APPLICATION_ID, platform::system_idle));
    *ui.worker.borrow_mut() = worker.ok();

    ui.update_tray(true);
    ui.sync_foreground_hook();
    if !initial.setup_complete || !(minimized_flag || initial.general.start_minimized) {
        ui.open_window((!initial.setup_complete).then_some("setup"));
    }
    if initial.general.check_updates_on_start || initial.general.auto_install_updates {
        ui.check_updates();
    }

    // SAFETY: standard message loop; `message` is written by GetMessageW before use.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    ui.shutdown();
}
