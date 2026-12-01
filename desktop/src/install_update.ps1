$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$download = $null
$stage = $null
try {
    $app = $env:STUDIO_PRESENCE_UPDATE_EXE
    $version = $env:STUDIO_PRESENCE_UPDATE_VERSION
    if ($version -cnotmatch '^\d+\.\d+\.\d+$') { exit 1 }
    $folder = Split-Path -Parent $app
    $arch = $env:STUDIO_PRESENCE_UPDATE_ARCH
    if ($arch -cnotmatch '^(x64|arm64)$') { exit 1 }
    $registered = (Get-ItemProperty 'HKCU:\Software\StudioPresence' -ErrorAction SilentlyContinue).InstallDir
    $installed = $arch -eq 'x64' -and $registered -eq $folder -and (Test-Path -LiteralPath (Join-Path $folder 'Uninstall.exe') -PathType Leaf)
    $format = if ($installed) { 'setup.exe' } else { 'portable.zip' }

    $headers = @{ 'User-Agent' = 'Studio-Presence'; 'Accept' = 'application/vnd.github+json' }
    $release = Invoke-RestMethod -UseBasicParsing -Headers $headers -TimeoutSec 30 -Uri "https://api.github.com/repos/wokealot/Studio-Presence/releases/tags/v$version"
    if ($release.draft -or $release.prerelease -or $release.tag_name -cne "v$version") { exit 1 }
    $name = "StudioPresence-$version-windows-$arch-$format"
    $asset = @($release.assets | Where-Object { $_.name -ceq $name })
    $url = "https://github.com/wokealot/Studio-Presence/releases/download/v$version/$name"
    if ($asset.Count -ne 1 -or $asset[0].browser_download_url -cne $url -or $asset[0].digest -notmatch '^sha256:([0-9a-f]{64})$') { exit 1 }
    $digest = $asset[0].digest.Substring(7)
    $suffix = if ($installed) { '.exe' } else { '.zip' }
    $download = Join-Path $env:TEMP ("StudioPresence-" + [guid]::NewGuid() + $suffix)
    Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 -Uri $url -OutFile $download
    if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ine $digest) { exit 1 }

    if ($installed) {
        $process = Start-Process -FilePath $download -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
        if ($process.ExitCode -ne 0) { exit 1 }
    } else {
        $names = @('StudioPresenceSettings.exe', 'StudioPresence.exe')
        $stage = Join-Path $folder ('.studio-presence-update-' + [guid]::NewGuid())
        Expand-Archive -LiteralPath $download -DestinationPath $stage
        foreach ($file in $names) {
            if (-not (Test-Path -LiteralPath (Join-Path $stage $file) -PathType Leaf) -or
                -not (Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) { exit 1 }
        }
        $tray = Get-Process -Id ([int]$env:STUDIO_PRESENCE_UPDATE_PID) -ErrorAction SilentlyContinue
        if (-not $tray -or $tray.Path -ne $app) { exit 1 }
        $settingsPath = Join-Path $folder 'StudioPresenceSettings.exe'
        $settings = Get-Process -Name 'StudioPresenceSettings' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $settingsPath }
        $replaced = @()
        try {
            foreach ($item in $settings) {
                Stop-Process -InputObject $item -Force
                $item.WaitForExit()
            }
            Stop-Process -InputObject $tray -Force
            $tray.WaitForExit()
            foreach ($file in $names) {
                [IO.File]::Replace((Join-Path $stage $file), (Join-Path $folder $file), (Join-Path $stage "$file.old"))
                $replaced += $file
            }
        } catch {
            foreach ($file in $replaced) {
                [IO.File]::Replace((Join-Path $stage "$file.old"), (Join-Path $folder $file), (Join-Path $stage "$file.failed"))
            }
            if ($tray.HasExited) { Start-Process -FilePath $app -ArgumentList '--minimized' -WindowStyle Hidden }
            throw
        }
        $plugins = Join-Path $env:LOCALAPPDATA 'Roblox\Plugins'
        if ((Test-Path -LiteralPath (Join-Path $plugins 'StudioPresence.rbxm')) -or
            (Test-Path -LiteralPath (Join-Path $plugins 'StudioPresence.rbxmx'))) {
            Start-Process -FilePath $app -ArgumentList '--install-plugin' -WindowStyle Hidden -Wait
        }
    }
    Start-Process -FilePath $app -ArgumentList '--minimized' -WindowStyle Hidden
} finally {
    if ($download) { Remove-Item -LiteralPath $download -Force -ErrorAction SilentlyContinue }
    if ($stage) {
        Get-ChildItem -LiteralPath $stage -File | Remove-Item -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $stage -Force -ErrorAction SilentlyContinue
    }
}
