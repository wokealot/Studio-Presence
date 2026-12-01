//! Windows services used by the core. Every `unsafe` block states the
//! invariant that makes the call sound.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_NO_MORE_FILES, ERROR_SUCCESS, FILETIME, HWND, INVALID_HANDLE_VALUE, MAX_PATH,
};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER, SW_SHOWNORMAL,
};

use super::{Connector, Pipe, ProcessStats};
use crate::brand;
use crate::presence::Foreground;

/// UTF-16, NUL-terminated copy of `text` for passing to Windows.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

pub fn random_bytes(buffer: &mut [u8]) -> io::Result<()> {
    // SAFETY: the pointer and length describe `buffer`, which is valid for writes.
    let status = unsafe { BCryptGenRandom(null_mut(), buffer.as_mut_ptr(), buffer.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status >= 0 {
        Ok(())
    } else {
        Err(io::Error::other("the system random number generator failed"))
    }
}

fn dpapi(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `input` points at `data` for the duration of the call and is only read.
    // `output` is filled with a LocalAlloc buffer that is copied and freed below.
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success `output` describes `cbData` readable bytes owned by us.
    let result = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    // SAFETY: the buffer came from the data protection API and is freed exactly once.
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(result)
}

/// Encrypts for the current Windows user (DPAPI). Other accounts cannot decrypt the result.
pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, true)
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, false)
}

/// Time since the last keyboard or mouse input in this Windows session.
/// This is a single counter kept by Windows; no input is hooked or recorded.
pub fn system_idle() -> Option<Duration> {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `info` is a correctly sized, writable LASTINPUTINFO.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    // SAFETY: GetTickCount has no preconditions.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime))))
}

/// Checks whether Windows still has a Roblox Studio process. A failed lookup leaves
/// session expiry to the plugin heartbeat.
pub fn studio_running() -> Option<bool> {
    // SAFETY: these calls use a process snapshot and a correctly sized entry; the
    // snapshot handle, when valid, is closed on every path.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut found = Process32FirstW(snapshot, &mut entry);
        while found != 0 {
            if from_wide(&entry.szExeFile).eq_ignore_ascii_case(brand::STUDIO_PROCESS_NAME) {
                CloseHandle(snapshot);
                return Some(true);
            }
            found = Process32NextW(snapshot, &mut entry);
        }
        let complete = GetLastError() == ERROR_NO_MORE_FILES;
        CloseHandle(snapshot);
        complete.then_some(false)
    }
}

/// Reports whether the focused window belongs to Roblox Studio. Only the
/// foreground window is examined; no other process is enumerated.
pub fn foreground() -> Foreground {
    // SAFETY: GetForegroundWindow has no preconditions and may return null.
    let window: HWND = unsafe { GetForegroundWindow() };
    studio_window_title(window).map_or(Foreground::Other, Foreground::Studio)
}

/// Lists visible top-level Studio windows, including minimized and background windows.
pub fn studio_window_titles() -> Vec<String> {
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((time, titles)) = &*cache {
        if time.elapsed() < Duration::from_secs(1) {
            return titles.clone();
        }
    }

    unsafe extern "system" fn collect(window: HWND, data: isize) -> i32 {
        // SAFETY: EnumWindows calls this synchronously with a live window handle
        // and the pointer to the local vector supplied below.
        if unsafe { IsWindowVisible(window) == 0 || !GetWindow(window, GW_OWNER).is_null() } {
            return 1;
        }
        if let Some(title) = studio_window_title(window).filter(|title| !title.is_empty()) {
            let titles = unsafe { &mut *(data as *mut Vec<String>) };
            titles.push(title);
        }
        1
    }

    let mut titles = Vec::<String>::new();
    // SAFETY: the callback uses this vector pointer only during enumeration.
    unsafe { EnumWindows(Some(collect), (&mut titles as *mut Vec<String>) as isize) };
    titles.sort_unstable();
    *cache = Some((Instant::now(), titles.clone()));
    titles
}

fn studio_window_title(window: HWND) -> Option<String> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `window` is a window handle and `pid` is writable.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid == 0 {
        return None;
    }
    // SAFETY: OpenProcess returns null on failure, which is checked.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut path = [0u16; MAX_PATH as usize * 2];
    let mut length = path.len() as u32;
    // SAFETY: `path` has room for `length` UTF-16 units and `process` is a live handle,
    // closed immediately afterwards.
    let ok = unsafe {
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        ok
    };
    if ok == 0 {
        return None;
    }
    let image = String::from_utf16_lossy(&path[..length as usize]);
    let is_studio = image.rsplit(['\\', '/']).next().is_some_and(|name| name.eq_ignore_ascii_case(brand::STUDIO_PROCESS_NAME));
    if !is_studio {
        return None;
    }
    let mut title = [0u16; 512];
    // SAFETY: `title` has room for the stated number of UTF-16 units.
    let copied = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
    Some(String::from_utf16_lossy(&title[..copied.max(0) as usize]))
}

pub fn process_stats() -> Option<ProcessStats> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the pseudo handle for the current process is always valid; `counters`
    // is the EX layout, whose prefix is PROCESS_MEMORY_COUNTERS, and `cb` gives its
    // full size; the FILETIME outputs are writable.
    let ok = unsafe {
        let process = GetCurrentProcess();
        K32GetProcessMemoryInfo(process, (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb) != 0
            && GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) != 0
    };
    if !ok {
        return None;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(ProcessStats {
        private_bytes: counters.PrivateUsage as u64,
        working_set_bytes: counters.WorkingSetSize as u64,
        cpu_time: Duration::from_nanos((ticks(kernel) + ticks(user)) * 100),
    })
}

struct NamedPipe(File);

impl NamedPipe {
    fn available(&self) -> io::Result<u32> {
        let mut available = 0u32;
        // SAFETY: the handle is owned by `self.0` and stays open for the call; only the
        // byte count output is requested.
        let ok = unsafe { PeekNamedPipe(self.0.as_raw_handle(), null_mut(), 0, null_mut(), &mut available, null_mut()) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(available)
        }
    }
}

impl Pipe for NamedPipe {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    fn read_exact(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<()> {
        // A blocking pipe read has no timeout, so wait for the bytes to arrive first.
        // This short sleep loop only runs while a reply from Discord is outstanding.
        let deadline = Instant::now() + timeout;
        let mut filled = 0;
        while filled < buffer.len() {
            let available = self.available()? as usize;
            if available == 0 {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            let take = available.min(buffer.len() - filled);
            self.0.read_exact(&mut buffer[filled..filled + take])?;
            filled += take;
        }
        Ok(())
    }

    fn alive(&mut self) -> bool {
        self.available().is_ok()
    }
}

#[derive(Default)]
pub struct DiscordConnector;

impl Connector for DiscordConnector {
    fn open(&mut self, index: u8) -> io::Result<Box<dyn Pipe>> {
        let file = OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{index}"))?;
        Ok(Box::new(NamedPipe(file)))
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn registry_string(key: &str, value: &str) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: all strings are NUL-terminated and `buffer` has `bytes` writable bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS).then(|| from_wide(&buffer))
}

fn registry_dword(key: &str, value: &str) -> Option<u32> {
    let mut data = 0u32;
    let mut bytes = 4u32;
    // SAFETY: all strings are NUL-terminated and `data` is four writable bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut data).cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

fn startup_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --minimized", exe.display()))
}

/// True when the per-user Run entry points at this executable.
pub fn startup_enabled() -> bool {
    match (registry_string(RUN_KEY, brand::STARTUP_VALUE_NAME), startup_command()) {
        (Some(current), Some(expected)) => current.eq_ignore_ascii_case(&expected),
        _ => false,
    }
}

/// Adds or removes the standard per-user "run at sign-in" entry. No administrator rights are needed.
pub fn set_startup(enabled: bool) -> io::Result<()> {
    let mut key: HKEY = null_mut();
    // SAFETY: the key path is NUL-terminated and `key` receives the opened handle.
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let name = wide(brand::STARTUP_VALUE_NAME);
    let status = if enabled {
        let command = wide(&startup_command().ok_or_else(|| io::Error::other("unknown executable path"))?);
        // SAFETY: `command` is a NUL-terminated UTF-16 string of the stated byte length.
        unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, command.as_ptr().cast(), (command.len() * 2) as u32) }
    } else {
        // SAFETY: `key` is open and `name` is NUL-terminated.
        unsafe { RegDeleteValueW(key, name.as_ptr()) }
    };
    // SAFETY: `key` was opened above and is closed exactly once.
    unsafe { RegCloseKey(key) };
    if status == ERROR_SUCCESS || (!enabled && status == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

/// Whether Windows is set to light mode for applications.
pub fn system_uses_light_theme() -> bool {
    registry_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(1)
}

/// Makes this process's popup menus (the tray menu) dark, light, or follow Windows.
///
/// Windows has no documented switch for menu colours; this uses the same
/// `uxtheme.dll` entry points (ordinals 135 and 136, Windows 10 1903 and later)
/// that File Explorer uses. On older builds the lookups fail and nothing changes.
pub fn set_menu_theme(dark: Option<bool>) {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let mode: i32 = match dark {
        None => 1,
        Some(true) => 2,
        Some(false) => 3,
    };
    // SAFETY: uxtheme.dll is a system library that stays loaded. Ordinal 135 is
    // `SetPreferredAppMode(i32) -> i32` and 136 is `FlushMenuThemes()`; both are only
    // called when found, with the signatures they have had since Windows 10 1903.
    unsafe {
        let library = LoadLibraryW(wide("uxtheme.dll").as_ptr());
        if library.is_null() {
            return;
        }
        if let Some(set_mode) = GetProcAddress(library, 135 as _) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(mode);
        }
        if let Some(flush) = GetProcAddress(library, 136 as _) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

/// Opens a web address or folder with the user's default handler.
pub fn open_external(target: &str) {
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(target).as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

struct Internet(*mut core::ffi::c_void);

impl Drop for Internet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle came from WinHTTP and is closed exactly once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// HTTPS GET with the system proxy settings and certificate store. Used only for update checks.
pub fn https_get(host: &str, path: &str) -> io::Result<String> {
    const MAX_BODY: usize = 256 * 1024;
    let fail = || io::Error::last_os_error();
    let agent = wide(&format!("{}/{}", brand::APP_ID, brand::APP_VERSION));
    // SAFETY: every string passed below is NUL-terminated and outlives its call; every
    // handle is checked for null and closed by `Internet::drop`.
    unsafe {
        let session = Internet(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
        if session.0.is_null() {
            return Err(fail());
        }
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000);
        let connection = Internet(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0));
        if connection.0.is_null() {
            return Err(fail());
        }
        let request = Internet(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(fail());
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(fail());
        }
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        );
        if status != 200 {
            return Err(io::Error::other(format!("server answered {status}")));
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                return Err(fail());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return Err(io::Error::other("response too large"));
            }
        }
        String::from_utf8(body).map_err(|_| io::Error::other("response was not text"))
    }
}

/// True when a Discord client is offering its IPC channel. Does not open a connection.
pub fn discord_available() -> bool {
    (0..10).any(|index| {
        let name = wide(&format!(r"\\.\pipe\discord-ipc-{index}"));
        // SAFETY: `name` is NUL-terminated. A failed wait with any error other than
        // "not found" still means the pipe exists (all instances busy).
        let ok = unsafe { windows_sys::Win32::System::Pipes::WaitNamedPipeW(name.as_ptr(), 1) };
        ok != 0 || io::Error::last_os_error().raw_os_error() != Some(windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND as i32)
    })
}

/// Folder Roblox Studio loads local plugins from.
pub fn studio_plugins_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|local| std::path::PathBuf::from(local).join("Roblox").join("Plugins"))
}
