//! Prints memory and CPU figures for running StudioPresence processes, as
//! Windows reports them. Used by scripts/benchmark.ps1 alternatives and CI.
//!
//!     cargo run --example probe -- [seconds to sample CPU, default 10]

#[cfg(not(windows))]
fn main() {
    eprintln!("probe only runs on Windows.");
}

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};

    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    // SAFETY: standard ToolHelp enumeration; the entry struct is sized before use and
    // the snapshot handle is closed afterwards.
    let pids = unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut pids = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case("StudioPresence.exe") {
                pids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        pids
    };
    let Some(&pid) = pids.first() else {
        println!("StudioPresence.exe is not running");
        return;
    };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // SAFETY: the handle is checked and closed; output structs are correctly sized.
    let sample = || unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        K32GetProcessMemoryInfo(process, (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb);
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut a, mut b, mut kernel, mut user) = (zero, zero, zero, zero);
        GetProcessTimes(process, &mut a, &mut b, &mut kernel, &mut user);
        CloseHandle(process);
        (counters.PrivateUsage as f64 / 1048576.0, counters.WorkingSetSize as f64 / 1048576.0, ticks(kernel) + ticks(user))
    };
    let (_, _, cpu_before) = sample();
    let started = Instant::now();
    std::thread::sleep(Duration::from_secs(seconds));
    let (private, working_set, cpu_after) = sample();
    let wall = started.elapsed().as_secs_f64();
    let cpu = (cpu_after - cpu_before) as f64 / 10_000_000.0 / wall * 100.0;
    println!(
        "pid={pid} private_mb={private:.2} working_set_mb={working_set:.2} cpu_percent={cpu:.3} cpu_seconds_in_window={:.3}",
        (cpu_after - cpu_before) as f64 / 1e7
    );
}
