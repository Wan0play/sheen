# Throwaway: puts the Store package on a GitHub machine and looks at what happens. Runs in Windows PowerShell.
$ErrorActionPreference = 'Continue'
Add-Type -Path "$PSScriptRoot\See.cs" -ReferencedAssemblies System.Drawing, System.Windows.Forms
[void][S]::SetProcessDPIAware()
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
function say($t) { ''; "### $t"; "  taskbar: $([S]::Taskbar())"; "  sheen: $([S]::Ours())"; Get-Process sheen -ErrorAction SilentlyContinue | ForEach-Object { "    $($_.Id) package=$([S]::Family($_.Id)) $($_.Path)" } }
function shot($n) { "SHOT $n $([S]::Shot(900))" }
say 'before'
# What a copy from GitHub would have left behind.
New-Item -ItemType Directory "$env:LOCALAPPDATA\Sheen\deep" -Force | Out-Null
Set-Content "$env:LOCALAPPDATA\Sheen\deep\marker.txt" 'from the other copy'
Set-Content "$env:LOCALAPPDATA\Sheen\config.toml" "[general]`nwelcomed = true"
'## install'; Add-AppxPackage "$root\one.msix"; $p = Get-AppxPackage UBDStudio.SheenDesktop; "$($p.PackageFullName) $($p.Status)"
$app = "shell:AppsFolder\$($p.PackageFamilyName)!Sheen"
$data = "$env:LOCALAPPDATA\Packages\$($p.PackageFamilyName)\LocalCache\Local\Sheen"
$alias = "$env:LOCALAPPDATA\Microsoft\WindowsApps\sheen.exe"; "alias: $(Test-Path $alias)"
function begin { Start-Process explorer.exe $app; Start-Sleep 9 }
begin; say 'started'; shot 'started'
"data brought along: $(Get-Content "$data\deep\marker.txt" -ErrorAction SilentlyContinue)"; Get-ChildItem $data | ForEach-Object { "    $($_.Name)" }
[S]::Key(0x5B); Start-Sleep 2; [S]::Key(0x5B); Start-Sleep 2; say 'Windows key'; shot 'start'
foreach ($c in 'charmap'.ToUpper().ToCharArray()) { [S]::Key([byte]$c) }; Start-Sleep 2; shot 'search'; [S]::Key(13); Start-Sleep 3
Get-Process charmap -ErrorAction SilentlyContinue | ForEach-Object { "charmap started from Sheen: package=$([S]::Family($_.Id))"; $_ | Stop-Process }
'## crash'; function main { Get-Process sheen -ErrorAction SilentlyContinue | Sort-Object WorkingSet64 | Select-Object -Last 1 }
main | Stop-Process -Force; Start-Sleep 5; say 'killed'
begin; say 'started again'
'## update while it runs, as the Store does when nobody closes it'
try { Add-AppxPackage "$root\two.msix" -DeferRegistrationWhenPackagesAreInUse -ErrorAction Stop; 'accepted' } catch { "refused: $($_.Exception.Message -split "`n" | Select-Object -First 1)" }
Start-Sleep 9; say 'update waiting'; "installed: $((Get-AppxPackage UBDStudio.SheenDesktop).Version)"
Start-Process $alias '--quit' -Wait; Start-Sleep 3; say 'quit'; begin; say 'started after the update'; "installed: $((Get-AppxPackage UBDStudio.SheenDesktop).Version)"
'## update that closes it'
try { Add-AppxPackage "$root\three.msix" -ForceApplicationShutdown -ErrorAction Stop; 'accepted' } catch { "refused: $($_.Exception.Message -split "`n" | Select-Object -First 1)" }
foreach ($s in 2, 6, 15) { Start-Sleep $s; say "+$s s" }; shot 'after-forced-update'
"installed: $((Get-AppxPackage UBDStudio.SheenDesktop).Version)"
begin; say 'started for the uninstall'
'## uninstall while it runs'; Get-AppxPackage UBDStudio.SheenDesktop | Remove-AppxPackage; foreach ($s in 2, 6, 10) { Start-Sleep $s; say "+$s s" }; shot 'after-uninstall'
"left behind: data=$(Test-Path $data) alias=$(Test-Path $alias)"
