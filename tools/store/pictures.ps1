# Throwaway: pictures of the Store version for its page in the Store.
$ErrorActionPreference = 'Continue'
Add-Type -Path "$PSScriptRoot\See.cs" -ReferencedAssemblies System.Drawing, System.Windows.Forms
[void][S]::SetProcessDPIAware()
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
Set-DisplayResolution -Width 1600 -Height 900 -Force
$k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced' IconsOnly 0; Set-ItemProperty $k AppsUseLightTheme 0; Set-ItemProperty $k SystemUsesLightTheme 0
[void][S]::Wall("$PSScriptRoot\wall.jpg")
New-Item -ItemType Directory "$env:LOCALAPPDATA\Sheen" -Force | Out-Null
[IO.File]::WriteAllText("$env:LOCALAPPDATA\Sheen\config.toml", "[general]`nname = `"Alex`"`nwelcomed = true`ntips_enabled = false`n")
$trip = 'C:\Road trip'; New-Item -ItemType Directory $trip, "$trip\Exports", "$trip\Footage", "$trip\Music" -Force | Out-Null
Copy-Item "$PSScriptRoot\trip\*" $trip; Set-Content "$trip\Shot list.txt" 'Sunrise, the pass, the lake'; Set-Content "$trip\Notes.md" '# Road trip'
Start-Process powershell -ArgumentList '-NoProfile', '-File', "$PSScriptRoot\cover.ps1" -WindowStyle Hidden; Start-Sleep 4
[S]::HideConsoles()
Add-AppxPackage "$root\one.msix"; $p = Get-AppxPackage UBDStudio.SheenDesktop; "$($p.PackageFullName) $($p.Status)"
$app = "shell:AppsFolder\$($p.PackageFamilyName)!Sheen"; $alias = "$env:LOCALAPPDATA\Microsoft\WindowsApps\sheen.exe"
function shot($n) { [S]::Move(1590, 5); Start-Sleep -Milliseconds 700; $b = [S]::Picture(); for ($i = 0; $i -lt $b.Length; $i += 30000) { "PIC $n $($b.Substring($i, [Math]::Min(30000, $b.Length - $i)))" } }
function win($t) { (Get-Process sheen | Where-Object { $_.MainWindowTitle -like $t } | Select-Object -First 1).MainWindowHandle }
function away { Get-Process sheen | Where-Object { $_.MainWindowTitle } | ForEach-Object { [void]$_.CloseMainWindow() }; Start-Sleep 2 }
Start-Process explorer.exe $app; Start-Sleep 11; [S]::HideConsoles(); shot 'desktop'
[S]::Click(1041, 870); Start-Sleep 3; shot 'home'; [S]::Key(27); Start-Sleep 1
[S]::Key(0x5B); Start-Sleep 2; foreach ($c in 'PAINT'.ToCharArray()) { [S]::Key([byte]$c) }; Start-Sleep 3; shot 'start'; [S]::Key(27); [S]::Key(27); Start-Sleep 1
[S]::Chord(0x5B, 0x41); Start-Sleep 3; shot 'quick'; [S]::Key(27); Start-Sleep 1
Start-Process $alias '--files "C:\Road trip"'; Start-Sleep 6; [S]::Keys(@(0x11, 0x10, 0x31)); Start-Sleep 5; shot 'files-large'
[S]::Keys(@(0x11, 0x10, 0x36)); Start-Sleep 1; foreach ($n in 1..6) { [S]::Key(0x28) }; [S]::Chord(0x12, 0x50); Start-Sleep 4; shot 'files'
away; Start-Process $alias '--tasks'; Start-Sleep 5; $w = Get-Process sheen | Where-Object { $_.MainWindowTitle } | Select-Object -First 1; "title: $($w.MainWindowTitle)"; [S]::ClickIn($w.MainWindowHandle, 89, 117)
Start-Sleep 25; shot 'tasks'; away
Start-Process $alias; Start-Sleep 3; shot 'settings'
Start-Process $alias '--quit' -Wait; Start-Sleep 2; Get-AppxPackage UBDStudio.SheenDesktop | Remove-AppxPackage; Remove-Item "$env:LOCALAPPDATA\Sheen" -Recurse -Force
"## a first start"; "taskbar before: $([S]::Taskbar())"; Add-AppxPackage "$root\one.msix"; Start-Process explorer.exe $app; Start-Sleep 9; "taskbar at the welcome: $([S]::Taskbar())"
[S]::Key(13); Start-Sleep 1; [S]::Key(13); Start-Sleep 1; shot 'welcome'; "taskbar at the question: $([S]::Taskbar())"
[S]::Key(13); Start-Sleep 3; "taskbar after yes: $([S]::Taskbar())"; [S]::Key(13); Start-Sleep 2
Start-Process $alias '--quit' -Wait; Start-Sleep 3; "taskbar after quit: $([S]::Taskbar())"
Get-AppxPackage UBDStudio.SheenDesktop | Remove-AppxPackage; Remove-Item "$env:LOCALAPPDATA\Sheen" -Recurse -Force -ErrorAction SilentlyContinue
