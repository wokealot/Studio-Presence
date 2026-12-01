# Measures StudioPresence on real Windows: startup time, private memory, working set and CPU.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 [-Exe path\to\StudioPresence.exe] [-Port 47821]
param(
    [string]$Exe = "$env:LOCALAPPDATA\Programs\StudioPresence\StudioPresence.exe",
    [int]$Port = 47821,
    [int]$Seconds = 30
)

Get-Process StudioPresence -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500

$watch = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process $Exe -ArgumentList "--minimized" -PassThru
while ($watch.Elapsed.TotalSeconds -lt 10) {
    try {
        Invoke-RestMethod "http://127.0.0.1:$Port/v1/health" -TimeoutSec 1 | Out-Null
        break
    } catch { Start-Sleep -Milliseconds 10 }
}
"Startup to accepting connections: {0:N0} ms" -f $watch.Elapsed.TotalMilliseconds

function Sample($label) {
    $p = Get-Process -Id $process.Id
    $cpuBefore = $p.TotalProcessorTime
    Start-Sleep -Seconds $Seconds
    $p = Get-Process -Id $process.Id
    $cpu = ($p.TotalProcessorTime - $cpuBefore).TotalSeconds / $Seconds / [Environment]::ProcessorCount * 100
    "{0,-34} private {1,6:N2} MB   working set {2,6:N2} MB   CPU {3:N3}%   threads {4}" -f $label, ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $cpu, $p.Threads.Count
}

Start-Sleep -Seconds 3
Sample "Tray only"
Write-Host "Open the window now (double-click the tray icon), stay on Home, then wait..."
Start-Sleep -Seconds 10
Sample "Window open"
Write-Host "Close the window to the tray now, then wait..."
Start-Sleep -Seconds 10
Sample "Window closed again"
(Get-Item $Exe).Length | ForEach-Object { "Executable size: {0:N0} KB" -f ($_ / 1KB) }
