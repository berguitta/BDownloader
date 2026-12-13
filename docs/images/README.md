# README screenshots

The pictures in this folder are rendered by the app itself with the
headless `snapshot` feature (see [building.md](../building.md#headless-screenshots)).
`BD_SNAPSHOT_DEMO` swaps the real queue and link grabber for sample data
(open-source files, made-up links), so the screenshots show no personal
folders or links and can be made again at any time.

To refresh them after a UI change, run this from the repository root in
PowerShell:

```powershell
cargo build --release -p bd-app --features snapshot
$exe = (Resolve-Path target\release\bdownloader.exe).Path
$out = (Resolve-Path docs\images).Path

# A throwaway settings file with a neutral download folder. A relative path
# keeps your own folders out of the "Settings file" line of the settings page.
$work = New-Item -ItemType Directory -Force (Join-Path $env:TEMP "bd-readme-shots")
New-Item -ItemType Directory -Force (Join-Path $work "data") | Out-Null
@'
theme = "dark"
language = "en"
download_dir = 'D:\Downloads'
start_on_launch = false

[modules]
click-n-load = false
clipboard = false
notifications = false
tray = false
'@ | Set-Content (Join-Path $work "data\settings.toml")

Push-Location $work
$env:BD_SETTINGS = "data\settings.toml"
$env:BD_SNAPSHOT_DEMO = "1"
$env:BD_SNAPSHOT_SECONDS = "6"
$shots = @(
    @{ name = "downloads-dark";  vars = @{ BD_SNAPSHOT_THEME = "2"; BD_SNAPSHOT_PAGE = "0"; BD_SNAPSHOT_SELECT = "0" } },
    @{ name = "downloads-light"; vars = @{ BD_SNAPSHOT_THEME = "1"; BD_SNAPSHOT_PAGE = "0"; BD_SNAPSHOT_SELECT = "0" } },
    @{ name = "link-grabber";    vars = @{ BD_SNAPSHOT_THEME = "2"; BD_SNAPSHOT_PAGE = "1" } },
    @{ name = "settings";        vars = @{ BD_SNAPSHOT_THEME = "2"; BD_SNAPSHOT_PAGE = "4" } },
    @{ name = "command-palette"; vars = @{ BD_SNAPSHOT_THEME = "2"; BD_SNAPSHOT_PAGE = "0"; BD_SNAPSHOT_KEYS = "Control+K" } },
    @{ name = "torrent";         vars = @{ BD_SNAPSHOT_THEME = "2"; BD_SNAPSHOT_PAGE = "0"; BD_SNAPSHOT_SELECT = "2"; BD_SNAPSHOT_TORRENT = "1" } }
)
foreach ($shot in $shots) {
    $env:BD_SNAPSHOT = Join-Path $out "$($shot.name).png"
    foreach ($kv in $shot.vars.GetEnumerator()) { Set-Item "env:$($kv.Key)" $kv.Value }
    # The app is a GUI program: wait for it, or PowerShell moves on at once.
    Start-Process $exe -Wait -NoNewWindow
    foreach ($kv in $shot.vars.GetEnumerator()) { Remove-Item "env:$($kv.Key)" }
}
Pop-Location
Remove-Item env:BD_SETTINGS, env:BD_SNAPSHOT, env:BD_SNAPSHOT_DEMO, env:BD_SNAPSHOT_SECONDS
```

Check every picture before committing it: no personal path, name or link
should appear. Keep them at 1440 × 900 so the README layout stays even.
