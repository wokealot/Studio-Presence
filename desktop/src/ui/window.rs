//! The settings window: a sidebar of pages and a scrolling panel of cards.
//!
//! It is created when opened and destroyed when closed, so it costs nothing
//! while the app sits in the tray. Shapes and icons are drawn anti-aliased
//! by `canvas` into an off-screen bitmap; text is drawn by GDI with
//! ClearType. Controls are real child windows (so keyboard navigation and
//! screen readers work) that are painted here.

use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::time::Instant;

use studio_presence::app::{DiscordStatus, Published};
use studio_presence::brand;
use studio_presence::canvas::{draw_icon, mix, Canvas, Icon};
use studio_presence::config::{unix_now, Density};
use studio_presence::formatter;
use studio_presence::platform::{self, wide};
use studio_presence::presence::{sample_fields, Activity, Desired, Env};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::gfx::{self, Fonts, Surface, CENTER, LEFT, RIGHT, WRAP};
use super::pages::{self, Kind, PageId, Row, Span, TextStyle, Tone};
use super::theme::Palette;
use super::{ui, Placed, Ui, WM_REBUILD};

const MAIN_CLASS: &str = "StudioPresenceMain";
const PANEL_CLASS: &str = "StudioPresencePanel";
const NAV_ID: i32 = 1000;
const ROW_ID: i32 = 2000;
const TIMER_ID: usize = 1;

const SIDEBAR: i32 = 244;
const PAD: i32 = 24;
const CARD_PAD: i32 = 20;
const GAP: i32 = 20;
const CARD_RADIUS: i32 = 12;
const CONTROL_RADIUS: i32 = 8;
const SCROLL_ZONE: i32 = 14;
const ODS_SELECTED: u32 = 0x0001;
const ODS_FOCUS: u32 = 0x0010;
const BN_SETFOCUS_CODE: u32 = 6;
const EN_SETFOCUS_CODE: u32 = 0x0100;
const EN_KILLFOCUS_CODE: u32 = 0x0200;
const EM_SETLIMITTEXT: u32 = 0x00C5;
const WM_MOUSELEAVE: u32 = 0x02A3;

type WindowProcedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub unsafe fn register_classes(instance: HINSTANCE) {
    for (name, procedure) in [(MAIN_CLASS, main_proc as WindowProcedure), (PANEL_CLASS, panel_proc as WindowProcedure)] {
        let class_name = wide(name);
        let mut class: WNDCLASSEXW = std::mem::zeroed();
        class.cbSize = size_of::<WNDCLASSEXW>() as u32;
        class.lpfnWndProc = Some(procedure);
        class.hInstance = instance;
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        // Resource 1 is the application icon embedded by the build script.
        class.hIcon = LoadIconW(instance, 1 as _);
        class.lpszClassName = class_name.as_ptr();
        RegisterClassExW(&class);
    }
}

fn fonts(ui: &Ui) -> Option<Rc<Fonts>> {
    ui.fonts.borrow().clone()
}

fn client(window: HWND) -> (i32, i32) {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `rect` is writable; a dead handle just leaves it zeroed.
    unsafe { GetClientRect(window, &mut rect) };
    (rect.right, rect.bottom)
}

pub fn apply_title_bar(ui: &Ui) {
    let main = ui.main.get();
    if main.is_null() {
        return;
    }
    let palette = ui.palette.get();
    let dark: i32 = palette.dark.into();
    let caption = gfx::colorref(palette.sidebar);
    let border = gfx::colorref(palette.border);
    // SAFETY: each attribute takes a 4-byte value. 20 is immersive dark mode, 35 the
    // caption colour and 34 the border colour (Windows 11); failures on older builds
    // are harmless. The old brush is no longer in use once replaced.
    unsafe {
        DwmSetWindowAttribute(main, 20, (&raw const dark).cast(), 4);
        DwmSetWindowAttribute(main, 35, (&raw const caption).cast(), 4);
        DwmSetWindowAttribute(main, 34, (&raw const border).cast(), 4);
        let old = ui.field_brush.replace(CreateSolidBrush(gfx::colorref(palette.field)));
        if !old.is_null() {
            DeleteObject(old);
        }
        SetWindowPos(main, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
    }
}

/// Subclass procedure for the owner-drawn buttons: tracks hover and shows the hand cursor.
unsafe extern "system" fn button_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = ui() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_MOUSEMOVE if ui.hover.get() != window => {
            let previous = ui.hover.replace(window);
            let mut track =
                TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            TrackMouseEvent(&mut track);
            InvalidateRect(window, null(), 0);
            if !previous.is_null() {
                InvalidateRect(previous, null(), 0);
            }
        }
        WM_MOUSELEAVE if ui.hover.get() == window => {
            ui.hover.set(null_mut());
            InvalidateRect(window, null(), 0);
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }
        _ => {}
    }
    // SAFETY: `button_proc` holds the original BUTTON class procedure saved in `make_button`.
    let original: WNDPROC = std::mem::transmute::<isize, WNDPROC>(ui.button_proc.get());
    CallWindowProcW(original, window, message, wparam, lparam)
}

unsafe fn make_button(ui: &Ui, parent: HWND, id: i32, text: &str) -> HWND {
    let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_OWNERDRAW | BS_NOTIFY) as u32;
    let button = CreateWindowExW(
        0,
        wide("BUTTON").as_ptr(),
        wide(text).as_ptr(),
        style,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        instance,
        null(),
    );
    if !button.is_null() {
        let original = SetWindowLongPtrW(button, GWLP_WNDPROC, button_proc as *const () as isize);
        ui.button_proc.set(original);
    }
    button
}

pub fn open(ui: &Ui) {
    let existing = ui.main.get();
    // SAFETY: window creation and showing on the thread that owns the windows.
    unsafe {
        if !existing.is_null() {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            ui.rebuild_later();
            return;
        }
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
        let main = CreateWindowExW(
            0,
            wide(MAIN_CLASS).as_ptr(),
            wide(brand::APP_NAME).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            980,
            900,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if main.is_null() {
            return;
        }
        ui.main.set(main);
        ui.dpi.set(GetDpiForWindow(main).max(96));
        *ui.fonts.borrow_mut() = Some(Rc::new(Fonts::new(|v| ui.scale(v))));
        // 980 x 900 at 100% scaling, reduced to fit smaller screens.
        let width = ui.scale(1240).min(GetSystemMetrics(SM_CXFULLSCREEN) - ui.scale(40));
        let height = ui.scale(840).min(GetSystemMetrics(SM_CYFULLSCREEN) - ui.scale(20));
        let left = (GetSystemMetrics(SM_CXFULLSCREEN) - width) / 2;
        let top = ((GetSystemMetrics(SM_CYFULLSCREEN) - height) / 2).max(0);
        SetWindowPos(main, null_mut(), left.max(0), top, width, height, SWP_NOZORDER);
        for (index, (_, label, _)) in PageId::NAV.iter().enumerate() {
            make_button(ui, main, NAV_ID + index as i32, label);
        }
        let panel = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            wide(PANEL_CLASS).as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            10,
            10,
            main,
            null_mut(),
            instance,
            null(),
        );
        ui.panel.set(panel);
        apply_title_bar(ui);
        rebuild(ui);
        ShowWindow(main, SW_SHOW);
        SetForegroundWindow(main);
        SetTimer(main, TIMER_ID, 1000, None);
    }
}

fn arrange_main(ui: &Ui, width: i32, height: i32) {
    let main = ui.main.get();
    let sidebar = ui.scale(SIDEBAR);
    let setup_done = ui.state().config.setup_complete;
    let mut y = ui.scale(112);
    // SAFETY: moving and showing our own child windows.
    unsafe {
        for (index, (page, _, _)) in PageId::NAV.iter().enumerate() {
            let button = GetDlgItem(main, NAV_ID + index as i32);
            let visible = *page != PageId::Setup || !setup_done;
            ShowWindow(button, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                MoveWindow(button, ui.scale(14), y, sidebar - ui.scale(22), ui.scale(46), 1);
                y += ui.scale(50);
            }
        }
        MoveWindow(ui.panel.get(), sidebar, 0, (width - sidebar).max(0), height, 1);
    }
}

fn control_text(row: &Row, ui: &Ui) -> String {
    match &row.kind {
        Kind::Button { caption, .. } if row.label.is_empty() => caption.clone(),
        Kind::Button { caption, .. } => format!("{}: {}", row.label, caption),
        Kind::Hero => format!("Enable Rich Presence: {}", if ui.state().config.enabled { "on" } else { "off" }),
        Kind::Toggle { get, .. } => format!("{}: {}", row.label, if get(&ui.state()) { "on" } else { "off" }),
        Kind::Choice { options, get, .. } => {
            let index = get(&ui.state());
            format!("{}: {}", row.label, options.get(index).map(String::as_str).unwrap_or("Custom"))
        }
        _ => row.label.clone(),
    }
}

/// Destroys the page's controls and creates them again from the row definitions.
fn rebuild(ui: &Ui) {
    let panel = ui.panel.get();
    if panel.is_null() {
        return;
    }
    // SAFETY: all handles are our own child windows on this thread.
    let focused = unsafe { GetDlgCtrlID(GetFocus()) };
    let old = std::mem::replace(&mut *ui.placed.borrow_mut(), Rc::new(Vec::new()));
    ui.hover.set(null_mut());
    for placed in old.iter().filter(|p| !p.control.is_null()) {
        unsafe { DestroyWindow(placed.control) };
    }
    let rows = Rc::new(pages::build(ui, ui.page.get()));
    *ui.rows.borrow_mut() = Rc::clone(&rows);
    let Some(fonts) = fonts(ui) else {
        return;
    };
    let mut placed = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let id = ROW_ID + index as i32;
        let control = unsafe {
            match &row.kind {
                Kind::Toggle { .. } | Kind::Choice { .. } | Kind::Button { .. } | Kind::Hero => {
                    make_button(ui, panel, id, &control_text(row, ui))
                }
                Kind::Text { get, style, .. } => {
                    let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
                    let mut edit_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
                    edit_style |= if *style == TextStyle::Multiline {
                        (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32
                    } else {
                        ES_AUTOHSCROLL as u32
                    };
                    let value = get(&ui.state());
                    let edit = CreateWindowExW(
                        0,
                        wide("EDIT").as_ptr(),
                        wide(&value).as_ptr(),
                        edit_style,
                        0,
                        0,
                        10,
                        10,
                        panel,
                        id as usize as HMENU,
                        instance,
                        null(),
                    );
                    SendMessageW(edit, WM_SETFONT, fonts.body as WPARAM, 0);
                    SendMessageW(edit, EM_SETLIMITTEXT, if *style == TextStyle::Multiline { 8000 } else { 512 }, 0);
                    edit
                }
                _ => null_mut(),
            }
        };
        placed.push(Placed { y: 0, height: 0, control, rect: (0, 0, 0, 0), card_first: false, in_card: false, x: 0, width: 0 });
    }
    *ui.placed.borrow_mut() = Rc::new(placed);
    layout(ui);
    let (width, height) = client(ui.main.get());
    arrange_main(ui, width, height);
    unsafe {
        if focused >= ROW_ID {
            let again = GetDlgItem(panel, focused);
            if !again.is_null() {
                SetFocus(again);
            }
        }
        // Navigation buttons are clipped out of the parent's update region, so repaint them directly.
        for index in 0..PageId::NAV.len() {
            InvalidateRect(GetDlgItem(ui.main.get(), NAV_ID + index as i32), null(), 0);
        }
        InvalidateRect(ui.main.get(), null(), 0);
        InvalidateRect(panel, null(), 0);
    }
}

fn control_size(ui: &Ui, kind: &Kind) -> (i32, i32) {
    match kind {
        Kind::Hero => (ui.scale(62), ui.scale(34)),
        Kind::Toggle { .. } => (ui.scale(50), ui.scale(27)),
        Kind::Choice { .. } => (ui.scale(240), ui.scale(34)),
        Kind::Button { primary: true, .. } => (ui.scale(210), ui.scale(38)),
        Kind::Button { .. } => (ui.scale(150), ui.scale(34)),
        Kind::Text { style: TextStyle::Inline, .. } => (ui.scale(220), ui.scale(20)),
        _ => (0, 0),
    }
}

fn content_width(ui: &Ui, panel_width: i32) -> i32 {
    (panel_width - 2 * ui.scale(PAD)).clamp(ui.scale(320), ui.scale(1240))
}

/// Positions every row and control for the current width and scroll offset.
///
/// Rows flow top to bottom. Rows marked left or right share a two-column band
/// whose cards are stretched to the same height; narrow windows use one column.
fn layout(ui: &Ui) {
    let panel = ui.panel.get();
    let (Some(fonts), false) = (fonts(ui), panel.is_null()) else {
        return;
    };
    let rows = Rc::clone(&ui.rows.borrow());
    let mut placed: Vec<Placed> = ui.placed.borrow().as_ref().clone();
    if rows.len() != placed.len() {
        return;
    }
    let compact = ui.state().config.appearance.density == Density::Compact;
    let (width, height) = client(panel);
    let pad = ui.scale(PAD);
    let card_pad = ui.scale(CARD_PAD);
    let gap = ui.scale(GAP);
    let content = content_width(ui, width);
    let two_columns = content >= ui.scale(700);
    let left_width = (content - gap) * 56 / 100;
    let columns = [(pad, content), (pad, left_width), (pad + left_width + gap, content - gap - left_width)];

    // Breathing room under the last row of a card.
    let card_end = ui.scale(8);
    let mut cards: Vec<(i32, i32, i32, i32)> = Vec::new();
    // Per column (full, left, right): the vertical cursor and the card being filled.
    let mut cursor = [ui.scale(26); 3];
    let mut open: [Option<i32>; 3] = [None; 3];
    let mut right_used = false;
    let mut after_title = true;

    // Ends the two-column band: both columns' cards are closed at the same height.
    let end_band = |cursor: &mut [i32; 3], open: &mut [Option<i32>; 3], cards: &mut Vec<(i32, i32, i32, i32)>| {
        let any_open = open[1].is_some() || open[2].is_some();
        let bottom = cursor[1].max(cursor[2]) + if any_open { card_end } else { 0 };
        for column in [1, 2] {
            if let Some(top) = open[column].take() {
                cards.push((columns[column].0, top, columns[column].1, bottom - top));
            }
        }
        *cursor = [cursor[0].max(bottom); 3];
    };

    for (index, row) in rows.iter().enumerate() {
        let column = match row.span {
            Span::Left if two_columns => 1,
            Span::Right if two_columns => 2,
            _ => 0,
        };
        let in_card = !matches!(row.kind, Kind::Title | Kind::Hero | Kind::Connections);
        let is_section = matches!(row.kind, Kind::Section { .. });
        if column == 0 || (column == 1 && right_used && is_section) {
            end_band(&mut cursor, &mut open, &mut cards);
            right_used = false;
        }
        right_used |= column == 2;
        let starts_card = in_card && (open[column].is_none() || is_section);
        if starts_card || !in_card {
            if let Some(top) = open[column].take() {
                cursor[column] += card_end;
                cards.push((columns[column].0, top, columns[column].1, cursor[column] - top));
            }
            if !after_title && !matches!(row.kind, Kind::Title) {
                cursor[column] += gap;
            }
        }
        let (column_x, column_width) = columns[column];
        let inner = column_width - 2 * card_pad;
        let y = cursor[column];
        if starts_card {
            open[column] = Some(y);
        }

        let icon_width = if row.icon.is_some() { ui.scale(40) } else { 0 };
        let (control_width, control_height) = control_size(ui, &row.kind);
        let label_width = (inner - control_width - icon_width - ui.scale(24)).max(ui.scale(120));
        let desc_height = if row.desc.is_empty() { 0 } else { gfx::wrapped_height(panel, fonts.small, &row.desc, label_width) };
        let base = match (compact, row.desc.is_empty()) {
            (false, true) => 50,
            (false, false) => 66,
            (true, true) => 42,
            (true, false) => 56,
        };
        let row_height = match &row.kind {
            Kind::Title => ui.scale(84),
            Kind::Section { .. } => ui.scale(58),
            Kind::Note => gfx::wrapped_height(panel, fonts.body, &row.label, inner) + ui.scale(32),
            Kind::Hero => ui.scale(112),
            Kind::Connections => ui.scale(96),
            Kind::Preview { .. } => ui.scale(170),
            Kind::Text { style: TextStyle::Wide, .. } => ui.scale(if compact { 76 } else { 84 }) + desc_height,
            Kind::Text { style: TextStyle::Multiline, .. } => {
                ui.scale(50) + gfx::wrapped_height(panel, fonts.small, &row.desc, inner) + ui.scale(140)
            }
            Kind::Value { large: true, .. } => ui.scale(64),
            _ => ui.scale(base).max(ui.scale(36) + desc_height + ui.scale(14)),
        };
        let x = column_x + card_pad;
        let right = column_x + column_width - card_pad;
        let rect = match &row.kind {
            Kind::Text { style: TextStyle::Wide, .. } => {
                (x + ui.scale(12), y + ui.scale(42) + desc_height, inner - ui.scale(24), ui.scale(20))
            }
            Kind::Text { style: TextStyle::Multiline, .. } => {
                let top = y + ui.scale(46) + gfx::wrapped_height(panel, fonts.small, &row.desc, inner);
                (x + ui.scale(12), top + ui.scale(10), inner - ui.scale(24), ui.scale(110))
            }
            Kind::Text { .. } => {
                (right - control_width - ui.scale(12), y + (row_height - control_height) / 2, control_width, control_height)
            }
            Kind::Hero => (right - control_width - ui.scale(12), y + (row_height - control_height) / 2, control_width, control_height),
            _ => (right - control_width, y + (row_height - control_height) / 2, control_width, control_height),
        };
        let slot = &mut placed[index];
        slot.y = y;
        slot.height = row_height;
        slot.rect = rect;
        slot.in_card = in_card;
        slot.card_first = starts_card;
        slot.x = column_x;
        slot.width = column_width;
        after_title = matches!(row.kind, Kind::Title);
        cursor[column] = y + row_height;
        if column == 0 {
            cursor = [cursor[0]; 3];
        }
    }
    end_band(&mut cursor, &mut open, &mut cards);
    if let Some(top) = open[0].take() {
        cursor[0] += card_end;
        cards.push((columns[0].0, top, columns[0].1, cursor[0] - top));
    }
    // Cards get a little padding under their last row.
    let content_height = cursor[0] + pad;
    ui.content_height.set(content_height);
    let scroll = ui.scroll.get().clamp(0, (content_height - height).max(0));
    ui.scroll.set(scroll);
    // SAFETY: repositioning our own child windows.
    unsafe {
        for slot in placed.iter().filter(|p| !p.control.is_null()) {
            SetWindowPos(
                slot.control,
                null_mut(),
                slot.rect.0,
                slot.rect.1 - scroll,
                slot.rect.2,
                slot.rect.3,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
            );
        }
    }
    *ui.placed.borrow_mut() = Rc::new(placed);
    *ui.cards.borrow_mut() = Rc::new(cards);
}

fn set_scroll(ui: &Ui, target: i32) {
    let (_, height) = client(ui.panel.get());
    let target = target.clamp(0, (ui.content_height.get() - height).max(0));
    if target != ui.scroll.get() {
        ui.scroll.set(target);
        layout(ui);
        unsafe { InvalidateRect(ui.panel.get(), null(), 0) };
    }
}

/// The custom scroll thumb: (top, height) in panel pixels, or `None` when everything fits.
fn scroll_thumb(ui: &Ui, height: i32) -> Option<(i32, i32)> {
    let content = ui.content_height.get();
    if content <= height || height <= 0 {
        return None;
    }
    let track = height - ui.scale(8);
    let thumb = (track as i64 * height as i64 / content as i64).max(ui.scale(36) as i64) as i32;
    let top = ui.scale(4) + ((track - thumb) as i64 * ui.scroll.get() as i64 / (content - height) as i64) as i32;
    Some((top, thumb))
}

fn tone_color(palette: &Palette, tone: Tone) -> u32 {
    match tone {
        Tone::Plain => palette.text,
        Tone::Good => palette.good,
        Tone::Warn => palette.warn,
        Tone::Bad => palette.bad,
        Tone::Muted => palette.muted,
    }
}

fn elapsed(start: u64) -> String {
    let seconds = unix_now().saturating_sub(start);
    format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
}

/// What the Discord-style preview shows.
struct Preview {
    lines: Vec<(Option<Icon>, String)>,
    live: bool,
    small_image: bool,
}

fn activity_preview(activity: &Activity) -> Preview {
    let mut lines = Vec::new();
    lines.extend(activity.details.clone().map(|t| (Some(Icon::Controller), t)));
    lines.extend(activity.state.clone().map(|t| (Some(Icon::Code), t)));
    lines.extend(activity.start.map(|s| (Some(Icon::Clock), format!("{} elapsed", elapsed(s)))));
    if !activity.buttons.is_empty() {
        let labels: Vec<&str> = activity.buttons.iter().map(|(label, _)| label.as_str()).collect();
        lines.push((Some(Icon::Link), labels.join("  \u{b7}  ")));
    }
    Preview { lines, live: true, small_image: activity.small_image.is_some() }
}

fn preview(ui: &Ui, sample: bool) -> Preview {
    let mut state = ui.state();
    let env = Env { now: Instant::now(), unix: unix_now(), foreground: state.rt.foreground.clone(), system_idle: None };
    match state.resolve(&env).0.desired {
        Desired::Show(activity) if !sample => activity_preview(&activity),
        Desired::Clear(reason) if !sample => Preview {
            lines: vec![(None, "Nothing is shown on Discord right now.".to_owned()), (None, format!("{}.", reason.describe()))],
            live: false,
            small_image: false,
        },
        _ => {
            let fields = sample_fields();
            let template = &state.config.templates.editing;
            let max = state.config.presence.max_length as usize;
            let mut lines = Vec::new();
            for (icon, text) in [
                (Icon::Controller, formatter::render(&template.details, &fields)),
                (Icon::Code, formatter::render(&template.state, &fields)),
            ] {
                if !text.is_empty() {
                    lines.push((Some(icon), formatter::truncate(&text, max)));
                }
            }
            if state.config.visibility.elapsed {
                lines.push((Some(Icon::Clock), "01:24:36 elapsed".to_owned()));
            }
            Preview { lines, live: true, small_image: state.config.visibility.small_image }
        }
    }
}

fn hero_text(ui: &Ui) -> (String, String, bool) {
    let state = ui.state();
    let now = Instant::now();
    if !state.config.setup_complete {
        return ("Setup is not finished".into(), "Open Setup to choose what to share. Nothing is shared until you do.".into(), false);
    }
    if !state.config.enabled {
        return ("Rich Presence is off".into(), "Nothing is being shared.".into(), false);
    }
    if state.paused(now) {
        return ("Sharing is paused".into(), "Your presence is hidden until you resume.".into(), false);
    }
    match (&state.rt.published, &state.rt.discord) {
        (Published::Showing(_), _) => {
            ("Rich Presence is enabled".into(), "Your Roblox Studio activity is being shown on Discord.".into(), true)
        }
        (_, DiscordStatus::NotRunning) if !state.sessions.is_empty() => {
            ("Waiting for Discord".into(), "Start the Discord desktop app and your presence will appear.".into(), true)
        }
        (_, DiscordStatus::InvalidApplicationId) => {
            ("Discord rejected this build".into(), "The Discord application ID in this build is not valid.".into(), false)
        }
        _ if state.token.is_none() => {
            ("Pair the Studio plugin".into(), "Use \u{201c}Show code\u{201d} below, then enter the code in Studio.".into(), true)
        }
        (Published::Cleared(reason), _) => ("Rich Presence is enabled".into(), format!("{}.", reason), true),
        _ => ("Rich Presence is enabled".into(), "Waiting for Roblox Studio.".into(), true),
    }
}

/// Text or an icon drawn after the shapes pass.
enum Deferred {
    Text(HFONT, u32, (i32, i32, i32, i32), String, u32),
    AppIcon(i32, i32, i32),
    /// The Discord logo on its tile: x, y, size.
    DiscordLogo(i32, i32, i32),
    /// Small round overlay: centre x, centre y, radius, ring colour.
    Badge(i32, i32, i32, u32),
}

struct Painter<'a> {
    ui: &'a Ui,
    palette: Palette,
    fonts: Rc<Fonts>,
    deferred: Vec<Deferred>,
}

impl Painter<'_> {
    fn s(&self, value: i32) -> i32 {
        self.ui.scale(value)
    }

    fn text(&mut self, font: HFONT, color: u32, rect: (i32, i32, i32, i32), value: &str, format: u32) {
        self.deferred.push(Deferred::Text(font, color, rect, value.to_owned(), format));
    }

    fn hero(&mut self, canvas: &mut Canvas<'_>, x: i32, y: i32, width: i32, height: i32) {
        let p = self.palette;
        let (heading, detail, active) = hero_text(self.ui);
        let tint = if active { p.accent } else { p.faint };
        let radius = self.s(14);
        // A soft outer ring, the accent border, then the blue gradient fill.
        canvas.round_rect(x - 2, y - 2, width + 4, height + 4, radius + 2, mix(p.background, tint, if active { 0.28 } else { 0.0 }));
        canvas.round_rect(x, y, width, height, radius, mix(p.card, tint, if active { 0.95 } else { 0.45 }));
        let (left, right) = (mix(p.card, tint, if active { 0.34 } else { 0.08 }), mix(p.card, tint, if active { 0.12 } else { 0.04 }));
        canvas.round_gradient(x + 2, y + 2, width - 4, height - 4, radius - 2, left, right);
        let icon = self.s(68);
        self.deferred.push(Deferred::AppIcon(x + self.s(36), y + (height - icon) / 2, icon));
        let text_x = x + self.s(136);
        let room = width - self.s(136) - self.s(110);
        self.text(self.fonts.hero, p.text, (text_x, y + height / 2 - self.s(33), room, self.s(34)), &heading, LEFT);
        self.text(self.fonts.lead, mix(p.text, p.muted, 0.5), (text_x, y + height / 2 + self.s(3), room, self.s(26)), &detail, LEFT);
    }

    fn connections(&mut self, canvas: &mut Canvas<'_>, x: i32, y: i32, width: i32, height: i32) {
        let p = self.palette;
        let gap = self.s(GAP);
        let wide = width >= self.s(700);
        let count = if wide { 3 } else { 2 };
        let card = (width - gap * (count - 1)) / count;
        let tile = self.s(54);
        let sessions = self.ui.state().sessions.len();
        let session_text = match sessions {
            0 => "No Studio instance".to_owned(),
            1 => "1 Studio instance".to_owned(),
            n => format!("{n} Studio instances"),
        };
        let entries = [
            ("Discord", pages::discord_value(self.ui)),
            ("Roblox Studio", pages::studio_value(self.ui)),
            ("Active Sessions", (session_text, Tone::Plain)),
        ];
        for (index, (name, (status, tone))) in entries.into_iter().enumerate().take(count as usize) {
            let left = x + index as i32 * (card + gap);
            canvas.bordered(left, y, card, height, self.s(CARD_RADIUS), 1, p.border, p.card);
            let (tile_x, tile_y) = (left + self.s(CARD_PAD), y + (height - tile) / 2);
            match index {
                0 => {
                    canvas.round_rect(tile_x, tile_y, tile, tile, self.s(12), 0x5865F2);
                    let glyph = self.s(34);
                    self.deferred.push(Deferred::DiscordLogo(tile_x + (tile - glyph) / 2, tile_y + (tile - glyph) / 2, glyph));
                }
                1 => self.deferred.push(Deferred::AppIcon(tile_x, tile_y, tile)),
                _ => {
                    let glyph = self.s(34);
                    draw_icon(canvas, Icon::Layers, tile_x + (tile - glyph) / 2, tile_y + (tile - glyph) / 2, glyph, p.text);
                    let chevron = self.s(20);
                    draw_icon(canvas, Icon::ChevronRight, left + card - chevron - self.s(16), y + (height - chevron) / 2, chevron, p.muted);
                }
            }
            let text_x = tile_x + tile + self.s(16);
            let room = card - (text_x - left) - self.s(if index == 2 { 40 } else { 12 });
            self.text(self.fonts.heading, p.text, (text_x, y + height / 2 - self.s(25), room, self.s(24)), name, LEFT);
            if index == 2 {
                self.text(self.fonts.body, p.muted, (text_x, y + height / 2 + self.s(1), room, self.s(24)), &status, LEFT);
            } else {
                let dot = tone_color(&p, if tone == Tone::Plain { Tone::Muted } else { tone });
                canvas.circle((text_x + self.s(6)) as f32, (y + height / 2 + self.s(13)) as f32, self.s(5) as f32, dot);
                self.text(
                    self.fonts.body,
                    dot,
                    (text_x + self.s(22), y + height / 2 + self.s(1), room - self.s(22), self.s(24)),
                    &status,
                    LEFT,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn preview(&mut self, canvas: &mut Canvas<'_>, x: i32, y: i32, width: i32, height: i32, sample: bool, discord: bool) {
        let p = self.palette;
        let data = preview(self.ui, sample);
        let box_height = height - self.s(22);
        // The Discord-style card sits on a lighter surface with its "PLAYING A GAME" header.
        let surface = if discord { mix(p.raised, p.muted, 0.10) } else { p.raised };
        canvas.bordered(x, y, width, box_height, self.s(10), 1, mix(p.border, p.muted, if discord { 0.25 } else { 0.0 }), surface);
        let header = if discord { self.s(34) } else { 0 };
        if discord {
            self.text(self.fonts.bold, p.muted, (x + self.s(18), y + self.s(6), width - self.s(36), self.s(30)), "PLAYING A GAME", LEFT);
            canvas.round_rect(
                x + self.s(10),
                y + header + self.s(2),
                width - self.s(20),
                box_height - header - self.s(12),
                self.s(8),
                mix(surface, 0x000000, 0.22),
            );
        }
        let body_top = y + header;
        let body_height = box_height - header;
        let inset = self.s(if discord { 20 } else { 14 });
        let image = (body_height - 2 * inset - if discord { self.s(6) } else { 0 }).min(width / 3);
        let (image_x, image_y) = (x + inset, body_top + (body_height - image) / 2 - if discord { self.s(4) } else { 0 });
        self.deferred.push(Deferred::AppIcon(image_x, image_y, image));
        if discord && data.small_image && data.live {
            // Stands in for the small overlay image Discord draws on the corner.
            self.deferred.push(Deferred::Badge(
                image_x + image - self.s(8),
                image_y + image - self.s(8),
                self.s(13),
                mix(surface, 0x000000, 0.22),
            ));
        }
        let text_x = image_x + image + self.s(18);
        let room = x + width - text_x - self.s(16);
        let line_height = self.s(if discord { 24 } else { 30 });
        let name_height = self.s(if discord { 26 } else { 34 });
        let total = name_height + line_height * data.lines.len() as i32;
        let mut top = body_top + (body_height - total) / 2 - if discord { self.s(4) } else { 0 };
        self.text(self.fonts.section, p.text, (text_x, top, room, name_height), brand::DISCORD_DISPLAY_NAME, LEFT);
        top += name_height;
        for (icon, line) in &data.lines {
            let mut left = text_x;
            // The Discord card only marks the elapsed line; the summary marks every line.
            if let Some(icon) = icon.filter(|i| !discord || *i == Icon::Clock) {
                let size = self.s(if discord { 17 } else { 20 });
                draw_icon(canvas, icon, text_x, top + (line_height - size) / 2, size, p.text);
                left += self.s(if discord { 26 } else { 36 });
            }
            self.text(self.fonts.body, mix(p.text, p.muted, 0.35), (left, top, room - (left - text_x), line_height), line, LEFT);
            top += line_height;
        }
    }
}

fn paint_panel(ui: &Ui, panel: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    // SAFETY: BeginPaint/EndPaint bracket all drawing on this window's DC.
    let target = unsafe { BeginPaint(panel, &mut paint) };
    let (width, height) = client(panel);
    let reusable = ui.back_buffer.borrow().as_ref().is_some_and(|s| s.width == width && s.height == height);
    if !reusable {
        *ui.back_buffer.borrow_mut() = Surface::new(width, height);
    }
    let mut buffer = ui.back_buffer.borrow_mut();
    let (Some(fonts), Some(surface)) = (fonts(ui), buffer.as_mut()) else {
        unsafe { EndPaint(panel, &paint) };
        return;
    };
    // Only the invalidated part of the page is redrawn and copied to the screen.
    let clip = paint.rcPaint;
    let touches = |top: i32, bottom: i32| bottom >= clip.top && top <= clip.bottom;
    let palette = ui.palette.get();
    let rows = Rc::clone(&ui.rows.borrow());
    let placed = Rc::clone(&ui.placed.borrow());
    let scroll = ui.scroll.get();
    let card_pad = ui.scale(CARD_PAD);
    let visible = |slot: &Placed| touches(slot.y - scroll, slot.y + slot.height - scroll);
    // SAFETY: plain focus query.
    let focus = unsafe { GetFocus() };
    let mut painter = Painter { ui, palette, fonts: Rc::clone(&fonts), deferred: Vec::new() };

    {
        let mut canvas = surface.canvas();
        canvas.rect(clip.left, clip.top, clip.right - clip.left, clip.bottom - clip.top, palette.background);
        for (card_x, card_y, card_width, card_height) in ui.cards.borrow().iter().copied() {
            if touches(card_y - scroll, card_y + card_height - scroll) {
                canvas.bordered(card_x, card_y - scroll, card_width, card_height, ui.scale(CARD_RADIUS), 1, palette.border, palette.card);
            }
        }
        for (index, (row, slot)) in rows.iter().zip(placed.iter()).enumerate() {
            if !visible(slot) {
                continue;
            }
            let y = slot.y - scroll;
            let (pad, content) = (slot.x, slot.width);
            let x = pad + card_pad;
            let inner = content - 2 * card_pad;
            let after_header = index > 0 && matches!(rows[index - 1].kind, Kind::Section { .. });
            if slot.in_card && !slot.card_first && !after_header {
                canvas.rect(x, y, inner, 1, palette.border);
            }
            let icon_width = if row.icon.is_some() { ui.scale(40) } else { 0 };
            if let Some(icon) = row.icon {
                let size = ui.scale(24);
                draw_icon(&mut canvas, icon, x, y + (slot.height - size) / 2, size, mix(palette.text, palette.muted, 0.4));
            }
            let label_x = x + icon_width;
            match &row.kind {
                Kind::Title => {
                    painter.text(fonts.title, palette.text, (pad, y - ui.scale(4), content, ui.scale(46)), &row.label, LEFT);
                    painter.text(fonts.lead, palette.muted, (pad, y + ui.scale(42), content, ui.scale(26)), &row.desc, LEFT);
                }
                Kind::Section { pill } => {
                    painter.text(fonts.section, palette.text, (x, y + ui.scale(8), inner, slot.height - ui.scale(8)), &row.label, LEFT);
                    if let Some(pill) = pill {
                        let (label, tone) = pill(ui);
                        let color = tone_color(&palette, tone);
                        let (pill_width, pill_height) = (ui.scale(26) + label.chars().count() as i32 * ui.scale(8), ui.scale(26));
                        let (pill_x, pill_y) = (x + inner - pill_width, y + ui.scale(8) + (slot.height - ui.scale(8) - pill_height) / 2);
                        canvas.round_rect(pill_x, pill_y, pill_width, pill_height, pill_height / 2, mix(palette.card, color, 0.2));
                        painter.text(fonts.bold, color, (pill_x, pill_y, pill_width, pill_height), &label, CENTER);
                    }
                }
                Kind::Note => painter.text(fonts.body, palette.muted, (x, y + ui.scale(16), inner, slot.height), &row.label, WRAP),
                Kind::Hero => painter.hero(&mut canvas, pad, y, content, slot.height),
                Kind::Connections => painter.connections(&mut canvas, pad, y, content, slot.height),
                Kind::Preview { sample, discord } => painter.preview(&mut canvas, x, y, inner, slot.height, *sample, *discord),
                Kind::Text { style, .. } => {
                    let (rx, top, w, h) = slot.rect;
                    let focused = focus == slot.control;
                    canvas.bordered(
                        rx - ui.scale(12),
                        top - scroll - ui.scale(8),
                        w + ui.scale(24),
                        h + ui.scale(16),
                        ui.scale(CONTROL_RADIUS),
                        1,
                        if focused { palette.accent } else { palette.border },
                        palette.field,
                    );
                    if *style == TextStyle::Inline {
                        row_label(&mut painter, row, label_x, y, inner - icon_width - w - ui.scale(48), slot.height);
                    } else {
                        painter.text(fonts.body, palette.text, (x, y + ui.scale(10), inner, ui.scale(22)), &row.label, LEFT);
                        painter.text(fonts.small, palette.muted, (x, y + ui.scale(33), inner, slot.height), &row.desc, WRAP);
                    }
                }
                Kind::Value { get, large } => {
                    let label_width = (inner - icon_width) * 2 / 5;
                    row_label(&mut painter, row, label_x, y, label_width, slot.height);
                    let (text, tone) = get(ui);
                    let font = if *large && text.starts_with(|c: char| c.is_ascii_digit()) { fonts.code } else { fonts.body };
                    painter.text(
                        font,
                        tone_color(&palette, tone),
                        (label_x + label_width, y, inner - icon_width - label_width, slot.height),
                        &text,
                        RIGHT,
                    );
                }
                _ => row_label(&mut painter, row, label_x, y, inner - icon_width - slot.rect.2 - ui.scale(24), slot.height),
            }
        }
        if let Some((top, thumb)) = scroll_thumb(ui, height) {
            let thick = ui.scale(if ui.drag.get().is_some() { 8 } else { 6 });
            canvas.round_rect(
                width - thick - ui.scale(4),
                top,
                thick,
                thumb,
                thick / 2,
                if ui.drag.get().is_some() { palette.faint } else { palette.border },
            );
        }
    }

    let toast =
        ui.toast_until.get().filter(|until| *until > Instant::now()).map(|_| ui.status_line.borrow().clone()).filter(|t| !t.is_empty());
    for item in std::mem::take(&mut painter.deferred) {
        match item {
            Deferred::AppIcon(x, y, size) => gfx::draw_app_icon(surface, x, y, size, palette.accent),
            Deferred::DiscordLogo(x, y, size) => {
                if !gfx::draw_resource_icon(surface, gfx::DISCORD_ICON, x, y, size) {
                    draw_icon(&mut surface.canvas(), Icon::Chat, x, y, size, 0xFFFFFF);
                }
            }
            Deferred::Badge(cx, cy, radius, ring) => {
                let mut canvas = surface.canvas();
                canvas.circle(cx as f32, cy as f32, (radius + ui.scale(3)) as f32, ring);
                canvas.circle(cx as f32, cy as f32, radius as f32, palette.accent);
                let glyph = radius * 5 / 4;
                draw_icon(&mut canvas, Icon::Code, cx - glyph / 2, cy - glyph / 2, glyph, 0xFFFFFF);
            }
            Deferred::Text(font, color, rect, value, format) => gfx::text(surface.dc(), font, color, rect, &value, format),
        }
    }
    if let Some(message) = toast {
        let toast_width = (ui.scale(60) + message.chars().count() as i32 * ui.scale(8)).min(width - ui.scale(40));
        let (toast_x, toast_y, toast_height) = ((width - toast_width) / 2, height - ui.scale(64), ui.scale(42));
        surface.canvas().bordered(toast_x, toast_y, toast_width, toast_height, ui.scale(10), 1, palette.accent, palette.raised);
        gfx::text(
            surface.dc(),
            fonts.body,
            palette.text,
            (toast_x + ui.scale(12), toast_y, toast_width - ui.scale(24), toast_height),
            &message,
            CENTER,
        );
    }
    // SAFETY: both device contexts are valid; only the invalidated rectangle is copied.
    unsafe {
        BitBlt(target, clip.left, clip.top, clip.right - clip.left, clip.bottom - clip.top, surface.dc(), clip.left, clip.top, SRCCOPY)
    };
    unsafe { EndPaint(panel, &paint) };
}

/// Invalidates only the rows whose content changes on its own (timers, statuses).
fn invalidate_live_rows(ui: &Ui) {
    let panel = ui.panel.get();
    let scroll = ui.scroll.get();
    let (_, height) = client(panel);
    let rows = Rc::clone(&ui.rows.borrow());
    let placed = Rc::clone(&ui.placed.borrow());
    for (row, slot) in rows.iter().zip(placed.iter()) {
        // Statuses repaint when the state changes; only clocks and countdowns tick on their own.
        let live = matches!(row.kind, Kind::Preview { .. } | Kind::Value { .. });
        let (top, bottom) = (slot.y - scroll, slot.y + slot.height - scroll);
        if !live || bottom < 0 || top > height {
            continue;
        }
        let rect = RECT { left: slot.x, top, right: slot.x + slot.width, bottom };
        // SAFETY: invalidating part of our own window.
        unsafe { InvalidateRect(panel, &rect, 0) };
    }
}

/// The label and description on the left of an ordinary row.
fn row_label(painter: &mut Painter<'_>, row: &Row, x: i32, y: i32, width: i32, height: i32) {
    let (fonts, palette) = (Rc::clone(&painter.fonts), painter.palette);
    if row.desc.is_empty() {
        painter.text(fonts.body, palette.text, (x, y, width, height), &row.label, LEFT);
    } else {
        let (top, label_height, below) = (y + painter.s(11), painter.s(22), painter.s(23));
        painter.text(fonts.bold, palette.text, (x, top, width, label_height), &row.label, LEFT);
        painter.text(fonts.small, palette.muted, (x, top + below, width, height), &row.desc, WRAP);
    }
}

fn paint_main(ui: &Ui, main: HWND) {
    let mut paint: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    // SAFETY: BeginPaint/EndPaint bracket all drawing on this window's DC.
    let target = unsafe { BeginPaint(main, &mut paint) };
    let (_, height) = client(main);
    let sidebar = ui.scale(SIDEBAR);
    if let (Some(fonts), Some(mut surface)) = (fonts(ui), Surface::new(sidebar, height)) {
        let palette = ui.palette.get();
        let (status, tone) = {
            let state = ui.state();
            if !state.config.enabled {
                ("Off", Tone::Muted)
            } else if matches!(state.rt.published, Published::Showing(_)) {
                ("Connected", Tone::Good)
            } else if state.sessions.is_empty() {
                ("Waiting for Studio", Tone::Muted)
            } else {
                ("Waiting for Discord", Tone::Warn)
            }
        };
        {
            let mut canvas = surface.canvas();
            canvas.fill(palette.sidebar);
            canvas.rect(sidebar - 1, 0, 1, height, palette.border);
            canvas.circle(ui.scale(35) as f32, (height - ui.scale(61)) as f32, ui.scale(6) as f32, tone_color(&palette, tone));
        }
        gfx::draw_app_icon(&mut surface, ui.scale(22), ui.scale(30), ui.scale(48), palette.accent);
        let dc = surface.dc();
        gfx::text(dc, fonts.brand, palette.text, (ui.scale(80), ui.scale(28), sidebar - ui.scale(86), ui.scale(28)), brand::APP_NAME, LEFT);
        gfx::text(
            dc,
            fonts.small,
            palette.muted,
            (ui.scale(80), ui.scale(56), sidebar - ui.scale(86), ui.scale(20)),
            brand::APP_TAGLINE,
            LEFT,
        );
        gfx::text(
            dc,
            fonts.body,
            mix(palette.text, palette.muted, 0.5),
            (ui.scale(52), height - ui.scale(74), sidebar - ui.scale(64), ui.scale(24)),
            status,
            LEFT,
        );
        gfx::text(
            dc,
            fonts.small,
            palette.faint,
            (ui.scale(30), height - ui.scale(44), sidebar - ui.scale(60), ui.scale(22)),
            &format!("v{}", brand::APP_VERSION),
            LEFT,
        );
        surface.blit(target, 0, 0);
    }
    unsafe { EndPaint(main, &paint) };
}

/// Paints one owner-drawn control in its normal, hover, pressed or focused state.
fn draw_item(ui: &Ui, item: &DRAWITEMSTRUCT) {
    let width = item.rcItem.right - item.rcItem.left;
    let height = item.rcItem.bottom - item.rcItem.top;
    let (Some(fonts), Some(mut surface)) = (fonts(ui), Surface::new(width, height)) else {
        return;
    };
    let p = ui.palette.get();
    let focused = item.itemState & ODS_FOCUS != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let hover = ui.hover.get() == item.hwndItem;
    let id = item.CtlID as i32;
    let radius = ui.scale(CONTROL_RADIUS);

    if (NAV_ID..ROW_ID).contains(&id) {
        let Some((page, label, icon)) = PageId::NAV.get((id - NAV_ID) as usize) else {
            return;
        };
        let selected = *page == ui.page.get();
        let color = if selected || hover { p.text } else { mix(p.text, p.muted, 0.55) };
        let sessions = ui.state().sessions.len();
        let badge = (*page == PageId::Sessions && sessions > 0).then(|| sessions.to_string());
        {
            let mut canvas = surface.canvas();
            canvas.fill(p.sidebar);
            let fill = if selected {
                p.selected
            } else if pressed {
                p.hover
            } else if hover {
                p.raised
            } else {
                p.sidebar
            };
            canvas.bordered(0, 0, width, height, radius, 1, if focused { p.accent } else { fill }, fill);
            if selected {
                canvas.round_gradient(
                    1,
                    1,
                    width - 2,
                    height - 2,
                    radius - 1,
                    mix(p.sidebar, p.accent, 0.62),
                    mix(p.sidebar, p.accent, 0.36),
                );
            }
            let size = ui.scale(24);
            draw_icon(&mut canvas, *icon, ui.scale(18), (height - size) / 2, size, color);
            if let Some(count) = badge.as_ref() {
                let badge_width = ui.scale(18) + count.len() as i32 * ui.scale(9);
                canvas.round_rect(
                    width - badge_width - ui.scale(10),
                    (height - ui.scale(24)) / 2,
                    badge_width,
                    ui.scale(24),
                    ui.scale(12),
                    p.hover,
                );
            }
        }
        if let Some(count) = badge.as_ref() {
            let badge_width = ui.scale(18) + count.len() as i32 * ui.scale(9);
            gfx::text(surface.dc(), fonts.bold, p.text, (width - badge_width - ui.scale(10), 0, badge_width, height), count, CENTER);
        }
        gfx::text(
            surface.dc(),
            if selected { fonts.nav_bold } else { fonts.nav },
            color,
            (ui.scale(58), 0, width - ui.scale(64), height),
            label,
            LEFT,
        );
        surface.blit(item.hDC, item.rcItem.left, item.rcItem.top);
        return;
    }

    let rows = Rc::clone(&ui.rows.borrow());
    let Some(row) = rows.get((id - ROW_ID).max(0) as usize) else {
        return;
    };
    let mut label: Option<(String, u32, bool, u32)> = None;
    {
        let on = match &row.kind {
            Kind::Toggle { get, .. } => get(&ui.state()),
            Kind::Hero => ui.state().config.enabled,
            _ => false,
        };
        let mut canvas = surface.canvas();
        match &row.kind {
            Kind::Toggle { .. } | Kind::Hero => {
                // The banner behind the master switch is a gradient; its right end is this tint.
                let behind = if matches!(row.kind, Kind::Hero) { mix(p.card, p.accent, if on { 0.14 } else { 0.05 }) } else { p.card };
                canvas.fill(behind);
                let track = match (on, hover || pressed) {
                    (true, false) => p.accent,
                    (true, true) => mix(p.accent, 0xFFFFFF, 0.14),
                    (false, false) => p.border,
                    (false, true) => mix(p.border, p.muted, 0.3),
                };
                canvas.bordered(0, 0, width, height, height / 2, ui.scale(2).max(1), if focused { p.text } else { track }, track);
                let knob = height as f32 / 2.0 - ui.scale(4) as f32;
                let centre = if on { width as f32 - height as f32 / 2.0 } else { height as f32 / 2.0 };
                canvas.circle(centre, height as f32 / 2.0, knob, if on { 0xFFFFFF } else { p.muted });
            }
            Kind::Choice { options, get, .. } => {
                canvas.fill(p.card);
                let border = if focused {
                    p.accent
                } else if hover {
                    p.faint
                } else {
                    p.border
                };
                canvas.bordered(0, 0, width, height, radius, 1, border, if pressed { p.raised } else { p.field });
                let size = ui.scale(18);
                draw_icon(&mut canvas, Icon::Chevron, width - size - ui.scale(10), (height - size) / 2, size, p.muted);
                let index = get(&ui.state());
                label = Some((options.get(index).cloned().unwrap_or_else(|| "Custom".into()), p.text, false, LEFT));
            }
            Kind::Button { caption, primary, .. } => {
                canvas.fill(p.card);
                let fill = match (*primary, pressed, hover) {
                    (true, true, _) => mix(p.accent, 0x000000, 0.16),
                    (true, _, true) => mix(p.accent, 0xFFFFFF, 0.12),
                    (true, _, _) => p.accent,
                    (false, true, _) => p.border,
                    (false, _, true) => p.hover,
                    (false, _, _) => p.raised,
                };
                let border = if focused {
                    p.text
                } else if *primary {
                    fill
                } else {
                    p.border
                };
                canvas.bordered(0, 0, width, height, radius, 1, border, fill);
                label = Some((caption.clone(), if *primary { p.on_accent } else { p.text }, true, CENTER));
            }
            _ => {}
        }
    }
    if let Some((text, color, bold, format)) = label {
        let (inset, reserved) = if format == CENTER { (0, 0) } else { (ui.scale(12), ui.scale(26)) };
        gfx::text(
            surface.dc(),
            if bold { fonts.bold } else { fonts.body },
            color,
            (inset, 0, width - 2 * inset - reserved, height),
            &text,
            format,
        );
    }
    surface.blit(item.hDC, item.rcItem.left, item.rcItem.top);
}

/// Repaints every control and keeps accessible names in step with new values.
fn refresh_all(ui: &Ui) {
    let rows = Rc::clone(&ui.rows.borrow());
    let placed = Rc::clone(&ui.placed.borrow());
    for (row, slot) in rows.iter().zip(placed.iter()) {
        if slot.control.is_null() || matches!(row.kind, Kind::Text { .. }) {
            continue;
        }
        unsafe {
            SetWindowTextW(slot.control, wide(&control_text(row, ui)).as_ptr());
            InvalidateRect(slot.control, null(), 0);
        }
    }
    ui.invalidate();
}

fn clicked(ui: &Ui, index: usize, control: HWND) {
    let rows = Rc::clone(&ui.rows.borrow());
    let Some(row) = rows.get(index) else {
        return;
    };
    match &row.kind {
        Kind::Toggle { get, set } => {
            let current = get(&ui.state());
            set(ui, !current);
            refresh_all(ui);
        }
        Kind::Hero => {
            let (enabled, setup) = {
                let state = ui.state();
                (state.config.enabled, state.config.setup_complete)
            };
            if !setup {
                ui.show_page(PageId::Setup);
            } else {
                ui.core.update_config(|c| c.enabled = !enabled);
                refresh_all(ui);
            }
        }
        Kind::Choice { options, get, set } => {
            let current = get(&ui.state());
            // SAFETY: the menu is created, shown modally and destroyed here.
            let chosen = unsafe {
                let menu = CreatePopupMenu();
                for (option, label) in options.iter().enumerate() {
                    let flags = MF_STRING | if option == current { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(menu, flags, option + 1, wide(label).as_ptr());
                }
                let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetWindowRect(control, &mut rect);
                let chosen = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN,
                    rect.left,
                    rect.bottom + 2,
                    0,
                    ui.main.get(),
                    null(),
                );
                DestroyMenu(menu);
                chosen as usize
            };
            if chosen > 0 && chosen - 1 != current {
                set(ui, chosen - 1);
                ui.rebuild_later();
            }
        }
        Kind::Button { action, .. } => {
            action(ui);
            ui.rebuild_later();
        }
        _ => {}
    }
}

fn edit_committed(ui: &Ui, index: usize, control: HWND) {
    let rows = Rc::clone(&ui.rows.borrow());
    let Some(Kind::Text { get, set, .. }) = rows.get(index).map(|r| &r.kind) else {
        return;
    };
    // SAFETY: the buffer is sized from the control's own reported text length.
    let text = unsafe {
        let length = GetWindowTextLengthW(control).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32);
        platform::from_wide(&buffer)
    };
    let current = get(&ui.state());
    if text != current {
        set(ui, text);
        let stored = get(&ui.state());
        // Shows the value as it was actually stored (for example a clamped number).
        unsafe { SetWindowTextW(control, wide(&stored).as_ptr()) };
    }
    ui.invalidate();
}

fn reveal(ui: &Ui, index: usize) {
    let placed = Rc::clone(&ui.placed.borrow());
    let Some(slot) = placed.get(index) else {
        return;
    };
    let (_, height) = client(ui.panel.get());
    let scroll = ui.scroll.get();
    if slot.y < scroll {
        set_scroll(ui, slot.y - ui.scale(12));
    } else if slot.y + slot.height > scroll + height {
        set_scroll(ui, slot.y + slot.height - height + ui.scale(12));
    }
}

fn mouse_y(lparam: LPARAM) -> i32 {
    ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32
}

fn mouse_x(lparam: LPARAM) -> i32 {
    (lparam & 0xFFFF) as u16 as i16 as i32
}

unsafe extern "system" fn panel_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = ui() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_panel(ui, window);
            0
        }
        WM_SIZE => {
            layout(ui);
            InvalidateRect(window, null(), 0);
            0
        }
        WM_DRAWITEM => {
            // SAFETY: for WM_DRAWITEM, lparam points at a DRAWITEMSTRUCT valid for this call.
            if let Some(item) = (lparam as *const DRAWITEMSTRUCT).as_ref() {
                draw_item(ui, item);
            }
            1
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            let control = lparam as HWND;
            if id >= ROW_ID && !control.is_null() {
                let index = (id - ROW_ID) as usize;
                let is_edit = matches!(ui.rows.borrow().get(index).map(|r| &r.kind), Some(Kind::Text { .. }));
                match (is_edit, code) {
                    (false, 0) => clicked(ui, index, control),
                    (true, EN_KILLFOCUS_CODE) => edit_committed(ui, index, control),
                    (false, BN_SETFOCUS_CODE) => reveal(ui, index),
                    (true, EN_SETFOCUS_CODE) => {
                        reveal(ui, index);
                        InvalidateRect(window, null(), 0);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let palette = ui.palette.get();
            let dc = wparam as HDC;
            SetTextColor(dc, gfx::colorref(palette.text));
            SetBkColor(dc, gfx::colorref(palette.field));
            ui.field_brush.get() as LRESULT
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            set_scroll(ui, ui.scroll.get() - delta * ui.scale(80) / 120);
            0
        }
        WM_LBUTTONDOWN => {
            let (width, height) = client(window);
            if let (true, Some((top, thumb))) = (mouse_x(lparam) >= width - ui.scale(SCROLL_ZONE), scroll_thumb(ui, height)) {
                let y = mouse_y(lparam);
                if y < top {
                    set_scroll(ui, ui.scroll.get() - height);
                } else if y > top + thumb {
                    set_scroll(ui, ui.scroll.get() + height);
                } else {
                    ui.drag.set(Some((y, ui.scroll.get())));
                    SetCapture(window);
                    InvalidateRect(window, null(), 0);
                }
            } else {
                // Clicking empty space commits whatever text field was being edited.
                SetFocus(window);
                let (x, y) = (mouse_x(lparam), mouse_y(lparam) + ui.scroll.get());
                let rows = Rc::clone(&ui.rows.borrow());
                let placed = Rc::clone(&ui.placed.borrow());
                for (row, slot) in rows.iter().zip(placed.iter()) {
                    // The third connection card opens the Sessions page.
                    let third = slot.x + (slot.width + ui.scale(GAP)) * 2 / 3;
                    if matches!(row.kind, Kind::Connections)
                        && slot.width >= ui.scale(700)
                        && x >= third
                        && (slot.y..slot.y + slot.height).contains(&y)
                    {
                        ui.show_page(PageId::Sessions);
                    }
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if let Some((start_y, start_scroll)) = ui.drag.get() {
                let (_, height) = client(window);
                if let Some((_, thumb)) = scroll_thumb(ui, height) {
                    let track = (height - ui.scale(8) - thumb).max(1);
                    let range = (ui.content_height.get() - height).max(0);
                    set_scroll(ui, start_scroll + ((mouse_y(lparam) - start_y) as i64 * range as i64 / track as i64) as i32);
                }
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if ui.drag.take().is_some() {
                if message == WM_LBUTTONUP {
                    ReleaseCapture();
                }
                InvalidateRect(window, null(), 0);
            }
            0
        }
        WM_KEYDOWN => {
            let (_, height) = client(window);
            match wparam as u32 {
                0x21 => set_scroll(ui, ui.scroll.get() - height),
                0x22 => set_scroll(ui, ui.scroll.get() + height),
                0x26 => set_scroll(ui, ui.scroll.get() - ui.scale(60)),
                0x28 => set_scroll(ui, ui.scroll.get() + ui.scale(60)),
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

unsafe extern "system" fn main_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = ui() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_main(ui, window);
            0
        }
        WM_SIZE => {
            arrange_main(ui, (lparam & 0xFFFF) as i32, ((lparam >> 16) & 0xFFFF) as i32);
            InvalidateRect(window, null(), 0);
            0
        }
        WM_GETMINMAXINFO => {
            // SAFETY: for this message lparam points at a writable MINMAXINFO.
            if let Some(info) = (lparam as *mut MINMAXINFO).as_mut() {
                info.ptMinTrackSize = POINT { x: ui.scale(760), y: ui.scale(520) };
            }
            0
        }
        WM_DRAWITEM => {
            if let Some(item) = (lparam as *const DRAWITEMSTRUCT).as_ref() {
                draw_item(ui, item);
            }
            1
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            if ((wparam >> 16) & 0xFFFF) == 0 {
                if let Some((page, _, _)) = PageId::NAV.get((id - NAV_ID).max(0) as usize).filter(|_| id >= NAV_ID) {
                    ui.show_page(*page);
                }
            }
            0
        }
        WM_REBUILD => {
            rebuild(ui);
            0
        }
        WM_MOUSEWHEEL => SendMessageW(ui.panel.get(), message, wparam, lparam),
        WM_TIMER => {
            let page = ui.page.get();
            if page == PageId::Advanced {
                if let Some(stats) = platform::process_stats() {
                    let now = Instant::now();
                    let cpu = match ui.stats.get() {
                        Some((before, at, _)) => {
                            let wall = now.saturating_duration_since(at).as_secs_f32().max(0.001);
                            stats.cpu_time.saturating_sub(before.cpu_time).as_secs_f32() / wall * 100.0
                        }
                        None => 0.0,
                    };
                    ui.stats.set(Some((stats, now, cpu)));
                }
            }
            let toast_expired = ui.toast_until.get().is_some_and(|until| until <= Instant::now());
            if toast_expired {
                ui.toast_until.set(None);
            }
            // Nothing is redrawn while minimised or when the page shows no live values.
            if IsIconic(window) == 0 {
                if toast_expired {
                    InvalidateRect(ui.panel.get(), null(), 0);
                } else if page.live() {
                    invalidate_live_rows(ui);
                }
            }
            0
        }
        WM_DPICHANGED => {
            ui.dpi.set(((wparam & 0xFFFF) as u32).max(96));
            *ui.fonts.borrow_mut() = Some(Rc::new(Fonts::new(|v| ui.scale(v))));
            // SAFETY: lparam points at the suggested window rectangle.
            if let Some(rect) = (lparam as *const RECT).as_ref() {
                SetWindowPos(
                    window,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            ui.rebuild_later();
            0
        }
        WM_SETTINGCHANGE => {
            // Only a real change of the Windows light/dark setting is worth a rebuild.
            let wanted = Palette::from(&ui.state().config.appearance).dark;
            if wanted != ui.palette.get().dark {
                ui.apply_appearance();
            }
            0
        }
        WM_SYSCOMMAND if (wparam & 0xFFF0) as u32 == SC_MINIMIZE && ui.state().config.general.minimize_to_tray => {
            DestroyWindow(window);
            0
        }
        WM_CLOSE => {
            let to_tray = ui.state().config.general.close_to_tray;
            DestroyWindow(window);
            if !to_tray {
                PostQuitMessage(0);
            }
            0
        }
        WM_DESTROY => {
            // Everything the window allocated is released here; only the tray remains.
            KillTimer(window, TIMER_ID);
            ui.main.set(null_mut());
            ui.panel.set(null_mut());
            ui.hover.set(null_mut());
            ui.drag.set(None);
            *ui.rows.borrow_mut() = Rc::new(Vec::new());
            *ui.placed.borrow_mut() = Rc::new(Vec::new());
            *ui.fonts.borrow_mut() = None;
            ui.stats.set(None);
            ui.toast_until.set(None);
            ui.status_line.borrow_mut().clear();
            *ui.back_buffer.borrow_mut() = None;
            gfx::release_icons();
            let brush = ui.field_brush.replace(null_mut());
            if !brush.is_null() {
                DeleteObject(brush);
            }
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}
