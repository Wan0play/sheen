# Takes WinRust off this PC when its own uninstaller is missing, then lets Sheen take over.
#
# It follows WinRust's own removal step by step (src/install in github.com/HuhDept/WinRust): the values WinRust
# saved before changing them go back, its tasks, shortcuts and programs go away, and Explorer is the shell again.
#
#   front    runs as you: asks, starts the second half, brings the desktop back, starts Sheen
#   remove   runs as administrator: everything under Program Files, HKLM, services and tasks
#   lib      only defines the functions (for the tests)
param(
    [ValidateSet('front', 'remove', 'lib')][string]$Stage = 'front',
    [string]$Sid = '',
    [switch]$KeepTweaks
)

$ErrorActionPreference = 'Stop'
$Top = Split-Path -Parent $PSCommandPath
$Data = Join-Path $Top 'data'
$Sheen = Join-Path $Top 'sheen.exe'
$Log = Join-Path $Data 'replace.log'
$Backup = Join-Path $Data 'winrust-backup'
$Ask = Join-Path $Data 'winrust-wants-desktop.txt'
$Answer = Join-Path $Data 'winrust-desktop-is-back.txt'
$Pf = $env:ProgramW6432
if (-not $Pf) { $Pf = $env:ProgramFiles }
$ProgData = $env:ProgramData
$Win = $env:SystemRoot
$Sys = Join-Path $Win 'System32'
$State = 'HKLM\SOFTWARE\plugin-launcher'
$Ifeo = 'HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options'
$Winlogon = 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
$Run = 'HKCU\Software\Microsoft\Windows\CurrentVersion\Run'
$Verbs = 'Software\Classes\Directory\shell\open', 'Software\Classes\Folder\shell\open', 'Software\Classes\Drive\shell\open'
$Folders = 'topbar', 'rust-explorer', 'rtaskmgr', 'rs-search', 'rust-settings', 'rust-shortcuts', 'photoview',
    'winrust-disk', 'winrust-files', 'debloat', 'purge', 'WinRust'
$script:Failed = 0
$script:Started = $false
$script:HooksOff = $false
$script:CanLook = $true

function Write-Log([string]$text) {
    $line = '{0:HH:mm:ss} {1}' -f (Get-Date), $text
    [void][IO.Directory]::CreateDirectory($Data)
    # both halves write to this file: one waits for the other
    for ($i = 0; $i -lt 40; $i++) {
        try { [IO.File]::AppendAllText($Log, $line + "`r`n"); return } catch { Start-Sleep -Milliseconds 50 }
    }
}

# One step: what goes wrong is written down and the next step still runs, so the desktop always comes back.
function Invoke-Step([string]$name, [scriptblock]$do) {
    try {
        & $do
        Write-Log "ok      $name"
    } catch {
        $script:Failed++
        Write-Log "FAILED  ${name}: $($_.Exception.Message)"
    }
}

# ---------- registry (always the 64-bit view; "HKCU" means the person's own hive, also from the administrator half) ----------

function Resolve-UserPath([string]$path) {
    if ($path -like 'HKCU\*') { return "HKU\$Sid" + $path.Substring(4) }
    return $path
}

function Open-Key([string]$path, [bool]$write, [bool]$create = $false) {
    $hive, $sub = (Resolve-UserPath $path) -split '\\', 2
    $id = switch ($hive) {
        'HKLM' { [Microsoft.Win32.RegistryHive]::LocalMachine }
        'HKU' { [Microsoft.Win32.RegistryHive]::Users }
        default { throw "unknown hive in $path" }
    }
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey($id, [Microsoft.Win32.RegistryView]::Registry64)
    $key = $base.OpenSubKey($sub, $write)
    if (-not $key -and $create) { $key = $base.CreateSubKey($sub) }
    return $key
}

function Test-Key([string]$path) {
    $key = Open-Key $path $false
    if ($key) { $key.Close(); return $true }
    return $false
}

function Get-RegValue([string]$path, [string]$name) {
    $key = Open-Key $path $false
    if (-not $key) { return $null }
    try { return $key.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Close() }
}

function Set-RegValue([string]$path, [string]$name, $value, [string]$kind) {
    $key = Open-Key $path $true $true
    try { $key.SetValue($name, $value, [Microsoft.Win32.RegistryValueKind]$kind) } finally { $key.Close() }
}

function Remove-RegValue([string]$path, [string]$name) {
    $key = Open-Key $path $true
    if (-not $key) { return }
    try { $key.DeleteValue($name, $false) } finally { $key.Close() }
}

function Remove-RegTree([string]$path) {
    $at = $path.LastIndexOf('\')
    $key = Open-Key $path.Substring(0, $at) $true
    if (-not $key) { return }
    try { $key.DeleteSubKeyTree($path.Substring($at + 1), $false) } finally { $key.Close() }
}

# ---------- programs, tasks, services, files ----------

function Invoke-Exe([string]$exe, [string]$arguments, [int]$seconds = 60) {
    $info = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $p = [Diagnostics.Process]::Start($info)
    $out = $p.StandardOutput.ReadToEndAsync()
    $err = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit($seconds * 1000)) {
        try { $p.Kill() } catch { Write-Verbose 'already gone' }
        return @{ Code = -1; Text = "no end after $seconds s" }
    }
    # a program it started may keep the pipes open: do not wait for that one
    $text = ''
    if ($out.Wait(2000)) { $text += $out.Result }
    if ($err.Wait(2000)) { $text += $err.Result }
    return @{ Code = $p.ExitCode; Text = $text.Trim() }
}

function Stop-Program([string[]]$names) {
    foreach ($n in $names) { Get-Process -Name $n -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }
}

function Remove-LogonTask([string]$name) {
    $r = Invoke-Exe "$Sys\schtasks.exe" "/query /tn `"$name`""
    if ($r.Code -ne 0) { return }
    $r = Invoke-Exe "$Sys\schtasks.exe" "/delete /tn `"$name`" /f"
    if ($r.Code -ne 0) { throw "task ${name}: $($r.Text)" }
}

function Remove-StartShortcut([string]$name) {
    $f = Join-Path $ProgData "Microsoft\Windows\Start Menu\Programs\$name.lnk"
    if (Test-Path -LiteralPath $f) { [IO.File]::Delete($f) }
}

# Only WinRust's own folders directly under Program Files, never through a link.
function Remove-ProgramFolder([string]$name) {
    if ($Folders -notcontains $name) { throw "$name is not one of WinRust's folders" }
    $d = Join-Path $Pf $name
    if (-not (Test-Path -LiteralPath $d)) { return }
    if ((Get-Item -LiteralPath $d -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "$d is a link" }
    $last = $null
    for ($i = 0; $i -lt 40; $i++) {
        try {
            [IO.Directory]::Delete($d, $true)
            $last = $null
        } catch {
            $last = $_.Exception.Message
            Get-ChildItem -LiteralPath $d -Recurse -Force -File -ErrorAction SilentlyContinue |
                Where-Object { $_.IsReadOnly } | ForEach-Object { $_.IsReadOnly = $false }
        }
        if (-not (Test-Path -LiteralPath $d)) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "$d is still there: $last"
}

function Remove-Tool([string]$folder, [string[]]$programs, [string]$shortcut) {
    if ($shortcut) { Remove-StartShortcut $shortcut }
    Stop-Program $programs
    Remove-ProgramFolder $folder
}

function Test-Service([string]$name) { return Test-Key "HKLM\SYSTEM\CurrentControlSet\Services\$name" }

function Set-ServiceMode([string]$name, [string]$mode) {
    if (-not (Test-Service $name)) { return }
    $r = Invoke-Exe "$Sys\sc.exe" "config $name start= $mode"
    if ($r.Code -ne 0) { throw "${name}: $($r.Text)" }
}

function Start-Quietly([string]$name) {
    if (Test-Service $name) { [void](Invoke-Exe "$Sys\sc.exe" "start $name") }
}

# ---------- the saved originals ----------

# rust-search's list of what it changed, oldest first: reg|key|name|- , reg|key|name|type|data , svc|name|mode
function Restore-Journal([string]$file) {
    if (-not (Test-Path -LiteralPath $file)) { return }
    $lines = @([IO.File]::ReadAllLines($file) | Where-Object { $_ })
    [array]::Reverse($lines)
    $bad = @()
    foreach ($line in $lines) {
        $f = $line -split '\|', 5
        try {
            if ($f[0] -eq 'svc' -and $f.Count -eq 3 -and @('auto', 'delayed-auto', 'demand', 'disabled') -contains $f[2]) {
                Set-ServiceMode $f[1] $f[2]
            } elseif ($f[0] -eq 'reg' -and $f.Count -eq 4 -and $f[3] -eq '-') {
                Remove-RegValue $f[1] $f[2]
            } elseif ($f[0] -eq 'reg' -and $f.Count -eq 5 -and $f[3] -eq 'REG_DWORD') {
                Set-RegValue $f[1] $f[2] ([BitConverter]::ToInt32([BitConverter]::GetBytes([uint32]$f[4]), 0)) 'DWord'
            } elseif ($f[0] -eq 'reg' -and $f.Count -eq 5 -and $f[3] -eq 'REG_SZ') {
                Set-RegValue $f[1] $f[2] $f[4] 'String'
            } elseif ($f[0] -eq 'reg' -and $f.Count -eq 5 -and $f[3] -eq 'REG_EXPAND_SZ') {
                Set-RegValue $f[1] $f[2] $f[4] 'ExpandString'
            } else {
                throw 'not understood'
            }
        } catch {
            # Windows itself guards the width of its search box; that value is only looks
            if ($f.Count -gt 2 -and $f[2] -eq 'SearchboxTaskbarMode') { Write-Log "        search box mode: $($_.Exception.Message)" }
            else { $bad += "${line}: $($_.Exception.Message)" }
        }
    }
    if ($bad) { throw ($bad -join '; ') }
}

# The services rust-explorer turned down: start mode and running state from its saved values.
function Restore-Services {
    $rx = "$State\rust-explorer"
    $bad = @()
    foreach ($n in 'PcaSvc', 'InventorySvc', 'lfsvc', 'cbdhsvc', 'DoSvc') {
        $start = Get-RegValue $rx $n
        if ($null -eq $start) { continue }
        $key = "HKLM\SYSTEM\CurrentControlSet\Services\$n"
        if (-not (Test-Key $key)) { continue }
        if (Get-RegValue $key 'LaunchProtected') { Write-Log "        ${n}: protected by Windows, left alone"; continue }
        try {
            $late = Get-RegValue $key 'DelayedAutostart'
            $mode = switch ($start) { 2 { if ($late) { 'delayed-auto' } else { 'auto' } } 3 { 'demand' } 4 { 'disabled' } default { throw "unknown start mode $start" } }
            if ((Get-RegValue $key 'Start') -ne $start) { Set-ServiceMode $n $mode }
            if ((Get-RegValue $rx "${n}State") -eq 4 -and $start -ne 4) { Start-Quietly $n }
        } catch { $bad += $_.Exception.Message }
    }
    $split = Get-RegValue $rx 'SvcHostSplitThresholdInKB'
    if ($null -ne $split) { Set-RegValue 'HKLM\SYSTEM\CurrentControlSet\Control' 'SvcHostSplitThresholdInKB' $split 'DWord' }
    if ($bad) { throw ($bad -join '; ') }
}

# Windows starts its shell again when it ends unexpectedly: off while rust-explorer was the shell.
function Restore-ShellRestart {
    $rx = "$State\rust-explorer"
    $old = Get-RegValue $rx 'AutoRestartShell'
    if ($null -ne $old) { Set-RegValue "HKLM\$Winlogon" 'AutoRestartShell' $old 'DWord'; return }
    if ((Get-RegValue $rx 'AutoRestartShellAbsent') -eq 1) { Remove-RegValue "HKLM\$Winlogon" 'AutoRestartShell'; return }
    if ((Get-RegValue "HKLM\$Winlogon" 'AutoRestartShell') -eq 0) { Set-RegValue "HKLM\$Winlogon" 'AutoRestartShell' 1 'DWord' }
}

# A saved .reg may only write below the one key that it is about, in this person's hive.
function Convert-FolderExport([string]$text, [string]$verb) {
    $lines = $text -split "\r?\n"
    if ($lines[0] -ne 'Windows Registry Editor Version 5.00') { throw 'not a registry export' }
    $root = "HKEY_USERS\$Sid\$verb"
    $found = $false
    $out = foreach ($line in $lines) {
        if ($line -notmatch '^\s*\[') { $line; continue }
        if ($line -notmatch '^\s*\[(?<k>[^\]]+)\]\s*$') { throw 'broken key line' }
        $key = $Matches['k']
        $tail = $null
        foreach ($p in $root, "HKEY_CURRENT_USER\$verb") {
            if ($key -eq $p -or $key.StartsWith("$p\", [StringComparison]::OrdinalIgnoreCase)) { $tail = $key.Substring($p.Length); break }
        }
        if ($null -eq $tail) { throw "it is about another key: $key" }
        if ($tail -eq '') { $found = $true }
        "[$root$tail]"
    }
    if (-not $found) { throw 'its main key is missing' }
    return ($out -join "`r`n")
}

function Test-OurFolderVerb([string]$verb) {
    $c = Get-RegValue "HKCU\$verb\command" ''
    if (-not $c) { return $false }
    $exe = (Join-Path $Pf 'rust-explorer\rust-explorer.exe')
    return ($c.TrimStart().TrimStart('"')).StartsWith($exe, [StringComparison]::OrdinalIgnoreCase)
}

function Restore-FolderVerbs {
    $bad = @()
    for ($i = 0; $i -lt $Verbs.Count; $i++) {
        $verb = $Verbs[$i]
        $saved = Join-Path $Pf "rust-explorer\folders-$i.reg"
        $tmp = $null
        $pre = $null
        try {
            if (Test-Path -LiteralPath $saved) {
                $text = Convert-FolderExport ([IO.File]::ReadAllText($saved, [Text.Encoding]::Unicode)) $verb
                $id = [Guid]::NewGuid().ToString('N')
                $tmp = Join-Path $env:TEMP "sheen-restore-$i-$id.reg"
                [IO.File]::WriteAllText($tmp, $text, [Text.Encoding]::Unicode)
                if (Test-Key "HKCU\$verb") {
                    $pre = Join-Path $env:TEMP "sheen-prev-$i-$id.reg"
                    $exp = Invoke-Exe "$Sys\reg.exe" "export `"$(Resolve-UserPath "HKCU\$verb")`" `"$pre`" /y"
                    if ($exp.Code -ne 0) { $pre = $null }
                }
                Remove-RegTree "HKCU\$verb"
                $r = Invoke-Exe "$Sys\reg.exe" "import `"$tmp`""
                if ($r.Code -ne 0) {
                    if ($pre -and (Test-Path -LiteralPath $pre)) {
                        [void](Invoke-Exe "$Sys\reg.exe" "import `"$pre`"")
                    }
                    throw $r.Text
                }
            } elseif (Test-OurFolderVerb $verb) {
                Remove-RegTree "HKCU\$verb"
            }
        } catch {
            $bad += "${verb}: $($_.Exception.Message)"
        } finally {
            if ($tmp -and (Test-Path -LiteralPath $tmp)) { [IO.File]::Delete($tmp) }
            if ($pre -and (Test-Path -LiteralPath $pre)) { [IO.File]::Delete($pre) }
        }
    }
    if ($bad) { throw ($bad -join '; ') }
}

# ---------- the administrator half ----------

function Save-Backup {
    if ((Test-Path -LiteralPath $Backup) -and @(Get-ChildItem -LiteralPath $Backup -Force -ErrorAction SilentlyContinue).Count -gt 0) {
        return
    }
    [void][IO.Directory]::CreateDirectory($Backup)
    $keys = [ordered]@{
        'winrust-state' = $State
        'winlogon' = "HKLM\$Winlogon"
        'ifeo-taskmgr' = "$Ifeo\taskmgr.exe"
        'ifeo-searchhost' = "$Ifeo\SearchHost.exe"
        'installed-apps-entry' = 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WinRust'
        'winrust-machine' = 'HKLM\SOFTWARE\WinRust'
        'winrust-user' = 'HKCU\Software\WinRust'
        'rs-shell' = 'HKCU\Software\rs-shell'
        'run' = $Run
        'folders-0' = "HKCU\$($Verbs[0])"
        'folders-1' = "HKCU\$($Verbs[1])"
        'folders-2' = "HKCU\$($Verbs[2])"
    }
    foreach ($k in $keys.Keys) {
        if (-not (Test-Key $keys[$k])) { continue }
        $r = Invoke-Exe "$Sys\reg.exe" "export `"$(Resolve-UserPath $keys[$k])`" `"$Backup\$k.reg`" /y"
        if ($r.Code -ne 0) { throw "${k}: $($r.Text)" }
    }
    foreach ($f in (Join-Path $Pf 'WinRust\journal\rust-search.txt'), (Join-Path $ProgData 'plugin-launcher\install.log')) {
        if (Test-Path -LiteralPath $f) { Copy-Item -LiteralPath $f -Destination $Backup -Force }
    }
    $undo = Join-Path $ProgData 'winrust-debloat'
    if (Test-Path -LiteralPath $undo) { Copy-Item -Path "$undo\undo*.txt" -Destination $Backup -Force }
}

function Request-Desktop {
    if (Test-Path -LiteralPath $Answer) { [IO.File]::Delete($Answer) }
    [IO.File]::WriteAllText($Ask, 'now')
    for ($i = 0; $i -lt 240; $i++) {
        if (Test-Path -LiteralPath $Answer) { return }
        Start-Sleep -Milliseconds 250
    }
    throw 'the desktop did not come back within a minute'
}

function Remove-Shell {
    $script:ServicesBack = $false
    Invoke-Step 'service settings' { Restore-Services; $script:ServicesBack = $true }
    Invoke-Step 'shell restart' { Restore-ShellRestart }
    Invoke-Step 'its place as the shell' {
        Remove-RegValue $Run 'rs-overlay'
        Remove-RegValue 'HKCU\Software\rs-shell' 'ReplaceExplorer'
        $mine = Get-RegValue "HKCU\$Winlogon" 'Shell'
        if ($mine -and $mine -match 'rs-shell') { Remove-RegValue "HKCU\$Winlogon" 'Shell' }
        Remove-LogonTask 'rs-overlay'
    }
    $script:FoldersBack = $false
    Invoke-Step 'who opens folders' { Restore-FolderVerbs; $script:FoldersBack = $true }
    # Explorer becomes the shell only while nobody else has a desktop or a taskbar, so the bar ends here too
    Invoke-Step 'what starts the bar' { foreach ($n in 'topbar', 'reshell') { Remove-RegValue $Run $n; Remove-LogonTask $n } }
    Stop-Program 'rs-shell', 'rust-explorer', 'reshell', 'topbar', 'ShellAppRuntime'
    Invoke-Step 'the Windows desktop' { Request-Desktop }
    Invoke-Step 'Rust Explorer' {
        $lnk = Join-Path $ProgData 'plugin-launcher\rs-overlay.lnk'
        if (Test-Path -LiteralPath $lnk) { [IO.File]::Delete($lnk) }
        Remove-StartShortcut 'Rust Explorer'
        if (-not $script:FoldersBack) { throw 'its folder is kept, because the saved folder settings are in it' }
        Stop-Program 'rs-shell', 'rust-explorer'
        Remove-ProgramFolder 'rust-explorer'
        if ($script:ServicesBack) { Remove-RegTree "$State\rust-explorer" }
    }
}

function Remove-Bar {
    Invoke-Step 'blocked Start menu and widgets' {
        foreach ($exe in 'StartMenuExperienceHost.exe', 'Widgets.exe', 'WidgetService.exe', 'PhoneExperienceHost.exe') {
            $d = Get-RegValue "$Ifeo\$exe" 'Debugger'
            if ($d -and $d -like '*\system32\systray.exe') { Remove-RegValue "$Ifeo\$exe" 'Debugger' }
        }
    }
    Invoke-Step 'the bar' {
        Stop-Program 'reshell', 'topbar', 'oxid-settings', 'rusty-lyrics', 'view-bar-spotify'
        $exe = Join-Path $Pf 'topbar\topbar.exe'
        if (Test-Path -LiteralPath $exe) {
            # gives back the taskbar, the touchpad swipes and the tray colours it had changed
            $r = Invoke-Exe $exe '--restore' 30
            if ($r.Code -ne 0) { Write-Log "        topbar --restore: $($r.Code) $($r.Text)" }
        }
        Remove-ProgramFolder 'topbar'
    }
}

function Remove-TaskManager {
    $dir = Join-Path $Pf 'rtaskmgr'
    $script:Undone = $true
    Invoke-Step 'what its Speed page switched on' {
        $exe = Join-Path $dir 'rtaskmgr-win32.exe'
        if (Test-Path -LiteralPath $exe) {
            Stop-Program 'rtaskmgr-win32'
            $r = Invoke-Exe $exe '--undo-speed' 120
            if ($r.Code -ne 0) { $script:Undone = $false; throw "$($r.Code) $($r.Text)" }
        }
    }
    Invoke-Step 'the task manager' {
        Remove-StartShortcut 'Task manager'
        Remove-LogonTask 'rtaskmgr'
        $old = Get-RegValue "$State\rtaskmgr-win32" 'Debugger'
        $now = Get-RegValue "$Ifeo\taskmgr.exe" 'Debugger'
        if ($old) { Set-RegValue "$Ifeo\taskmgr.exe" 'Debugger' $old 'String' }
        elseif ($now -and $now -like '*rtaskmgr*') { Remove-RegValue "$Ifeo\taskmgr.exe" 'Debugger' }
        Remove-RegTree "$State\rtaskmgr-win32"
        Stop-Program 'rtaskmgr-win32', 'rs-du'
        # its disk cleaner keeps what it set aside in a list per drive: with files in there the program has to stay
        $held = @(Get-ChildItem -LiteralPath $dir -Filter 'quarantine-*.tsv' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 0 })
        if ($held) { throw "the disk cleaner still holds files ($(($held | ForEach-Object Name) -join ', ')), so its folder is kept" }
        if (-not $script:Undone) { throw 'its folder is kept, so that the Speed page can be undone' }
        Remove-ProgramFolder 'rtaskmgr'
    }
}

function Remove-Search {
    Invoke-Step 'Windows Search' {
        $journal = Join-Path $Pf 'WinRust\journal\rust-search.txt'
        Restore-Journal $journal
        $svc = 'HKLM\SYSTEM\CurrentControlSet\Services\WSearch'
        if ((Get-RegValue $svc 'Start') -eq 2) { Start-Quietly 'WSearch' }
    }
    Invoke-Step 'the search' {
        Stop-Program 'rs-launcher'
        Remove-RegValue $Run 'rs-launcher'
        Remove-LogonTask 'rs-launcher'
        Get-ScheduledTask -TaskName 'rs-search*' -ErrorAction SilentlyContinue | ForEach-Object {
            Stop-ScheduledTask -InputObject $_ -ErrorAction SilentlyContinue
            Unregister-ScheduledTask -InputObject $_ -Confirm:$false
        }
        Stop-Program 'rs'
        Remove-ProgramFolder 'rs-search'
        $cache = Join-Path $Sys 'config\systemprofile\AppData\Local\rs-search'
        if (Test-Path -LiteralPath $cache) { [IO.Directory]::Delete($cache, $true) }
    }
}

function Remove-SmallTools {
    Invoke-Step 'purge' { Remove-Tool 'purge' 'purge' '' }
    Invoke-Step 'the Windows tweaks' {
        $exe = Join-Path $Pf 'debloat\debloat.exe'
        $undo = Join-Path $ProgData 'winrust-debloat\undo.txt'
        if (-not $KeepTweaks -and (Test-Path -LiteralPath $undo)) {
            if (-not (Test-Path -LiteralPath $exe)) { throw 'debloat.exe is missing, so they stay as they are (the old values are in the backup)' }
            $r = Invoke-Exe $exe '--undo' 180
            if ($r.Code -ne 0) { throw "its folder is kept, so that this can be repeated: $($r.Text)" }
        }
        Remove-Tool 'debloat' 'debloat' ''
    }
    Invoke-Step 'WinRust Explorer' { Remove-Tool 'winrust-files' 'rs-files' 'WinRust Explorer' }
    Invoke-Step 'WinRust Shortcuts' { Remove-Tool 'rust-shortcuts' 'rust-shortcuts' 'WinRust Shortcuts' }
    Invoke-Step 'WinRust Settings' {
        foreach ($n in 'WinRustWallpaper', 'WinRustNightLight') { Remove-RegValue $Run $n }
        Remove-RegTree 'HKCU\Software\WinRust\NightLight'
        $blocked = 'HKCU\Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked'
        $key = Open-Key $blocked $false
        if ($key) {
            $ids = @($key.GetValueNames() | Where-Object { $_ -like '{*' -and "$($key.GetValue($_))" -eq 'WinRust' })
            $key.Close()
            foreach ($id in $ids) { Remove-RegValue $blocked $id }
        }
        Remove-Tool 'rust-settings' @('rust-settings', 'rs-wallpaper') 'WinRust Settings'
    }
    Invoke-Step 'Photo viewer' {
        foreach ($e in 'jpg', 'jpeg', 'jfif', 'png', 'bmp', 'gif', 'tif', 'tiff', 'webp', 'heic', 'avif') {
            Remove-RegValue "HKLM\SOFTWARE\Classes\.$e\OpenWithProgids" 'WinRustPhoto'
        }
        Remove-RegValue 'HKLM\SOFTWARE\RegisteredApplications' 'WinRust Photo Viewer'
        Remove-RegTree 'HKLM\SOFTWARE\Classes\WinRustPhoto'
        Remove-RegTree 'HKLM\SOFTWARE\WinRust\PhotoView'
        Remove-Tool 'photoview' 'photoview' 'Photo viewer'
    }
    Invoke-Step 'WinRust Disk' { Remove-Tool 'winrust-disk' 'wiztree' 'WinRust Disk' }
}

function Invoke-Removal {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) { Write-Log 'STOPPED no administrator rights'; return 2 }
    if ($Sid -notmatch '^S-1-5-21-[\d-]+$|^S-1-12-1-[\d-]+$' -or -not (Test-Key "HKU\$Sid\Software")) { Write-Log 'STOPPED the user could not be found'; return 2 }
    $owner = Get-RegValue "$State\rust-explorer" 'UserSid'
    if ($owner -and $owner -ne $Sid) { Write-Log 'STOPPED WinRust was installed for another Windows account'; return 2 }
    try { Save-Backup; Write-Log 'ok      backup' } catch { Write-Log "STOPPED backup: $($_.Exception.Message)"; return 2 }

    Invoke-Step 'its updater' { Remove-LogonTask 'WinRust-update' }
    Remove-SmallTools
    Remove-Shell
    Remove-Bar
    Remove-TaskManager
    Remove-Search
    Invoke-Step 'its entry in Installed apps' {
        Remove-StartShortcut 'WinRust Updater'
        Remove-RegTree 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WinRust'
        foreach ($k in 'HKCU\Software\Classes\AppUserModelId\WinRust.Updater', 'HKCU\Software\Classes\winrust-update') { Remove-RegTree $k }
        if ($script:Failed -eq 0) { Remove-ProgramFolder 'WinRust'; Remove-RegTree $State } else { Write-Log '        its folder is kept, because something above failed' }
    }
    Write-Log "end     $($script:Failed) step(s) failed"
    if ($script:Failed) { return 1 }
    return 0
}

# ---------- the half that runs as you ----------

$script:ShellApi = $null

function Initialize-WindowCheck {
    if ($script:ShellApi) { return }
    $existing = 'SheenWin32ShellApi' -as [type]
    if ($existing) { $script:ShellApi = $existing; return }
    $asmName = New-Object System.Reflection.AssemblyName('SheenWin32ShellAsm')
    $ab = [AppDomain]::CurrentDomain.DefineDynamicAssembly($asmName, [System.Reflection.Emit.AssemblyBuilderAccess]::Run)
    $mb = $ab.DefineDynamicModule('SheenWin32ShellMod')
    $tb = $mb.DefineType('SheenWin32ShellApi', [System.Reflection.TypeAttributes]'Public,Abstract,Sealed,BeforeFieldInit')
    $attrs = [System.Reflection.MethodAttributes]'Public,Static,PinvokeImpl'
    $cc = [System.Reflection.CallingConventions]::Standard
    $winapi = [System.Runtime.InteropServices.CallingConvention]::Winapi
    $ucs = [System.Runtime.InteropServices.CharSet]::Unicode

    $m1 = $tb.DefinePInvokeMethod('GetShellWindow', 'user32.dll', $attrs, $cc, [IntPtr], [Type[]]@(), $winapi, $ucs)
    $m1.SetImplementationFlags([System.Reflection.MethodImplAttributes]::PreserveSig)

    $m2 = $tb.DefinePInvokeMethod('GetWindowThreadProcessId', 'user32.dll', $attrs, $cc, [uint32], [Type[]]@([IntPtr], [uint32].MakeByRefType()), $winapi, $ucs)
    $m2.SetImplementationFlags([System.Reflection.MethodImplAttributes]::PreserveSig)

    $m3 = $tb.DefinePInvokeMethod('FindWindowExW', 'user32.dll', $attrs, $cc, [IntPtr], [Type[]]@([IntPtr], [IntPtr], [string], [string]), $winapi, $ucs)
    $m3.SetImplementationFlags([System.Reflection.MethodImplAttributes]::PreserveSig)

    $script:ShellApi = $tb.CreateType()
}

# Explorer is the shell and its own taskbar is there.
function Test-ExplorerShell {
    if (-not $script:CanLook) { return $false }
    if (-not $script:ShellApi) { Initialize-WindowCheck }
    $w = $script:ShellApi::GetShellWindow()
    if ($w -eq [IntPtr]::Zero) { return $false }
    [uint32]$id = 0
    [void]$script:ShellApi::GetWindowThreadProcessId($w, [ref]$id)
    if ($id -eq 0) { return $false }
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $p -or $p.ProcessName -ne 'explorer') { return $false }
    $t = [IntPtr]::Zero
    while (($t = $script:ShellApi::FindWindowExW([IntPtr]::Zero, $t, 'Shell_TrayWnd', $null)) -ne [IntPtr]::Zero) {
        [uint32]$tp = 0
        [void]$script:ShellApi::GetWindowThreadProcessId($t, [ref]$tp)
        if ($tp -eq $id) { return $true }
    }
    return $false
}

function Wait-Explorer([int]$seconds) {
    for ($i = 0; $i -lt $seconds * 4; $i++) {
        if (Test-ExplorerShell) { return $true }
        Start-Sleep -Milliseconds 250
    }
    return $false
}

function Restore-Explorer {
    $script:CanLook = $true
    try { Initialize-WindowCheck } catch { $script:CanLook = $false; Write-Log "        window check: $($_.Exception.Message)" }
    if ($script:CanLook -and (Wait-Explorer 3)) { return $true }
    if (-not $script:CanLook -and $script:Started) { return $true }
    # an Explorer that is no shell keeps a new one from becoming it
    Get-CimInstance Win32_Process -Filter "Name='explorer.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandLine -match '^\s*("[^"]*explorer\.exe"|\S*explorer\.exe)(\s+/[A-Za-z]+)*\s*$' } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    # everything that starts with Windows is running already: a new shell would start it all again
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    foreach ($n in 'RunStuffHasBeenRun', 'StartupHasBeenRun') {
        try {
            $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\$session\$n",
                [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree, [Microsoft.Win32.RegistryOptions]::Volatile)
            if ($k) { $k.Close() }
        } catch { Write-Log "        ${n}: $($_.Exception.Message)" }
    }
    Start-Process -FilePath "$Win\explorer.exe"
    $script:Started = $true
    if ($script:CanLook) { return (Wait-Explorer 30) }
    Start-Sleep -Seconds 10
    return [bool](Get-Process -Name 'explorer' -ErrorAction SilentlyContinue)
}

function Remove-ProfileBlock([string]$file) {
    if (-not (Test-Path -LiteralPath $file)) { return }
    $enc = New-Object Text.UTF8Encoding($true, $true)
    try {
        $r = New-Object IO.StreamReader($file, $enc, $true)
        try { $old = $r.ReadToEnd(); $enc = $r.CurrentEncoding } finally { $r.Close() }
        $bytes = [IO.File]::ReadAllBytes($file)
        $bom = $bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF
        if ($enc.WebName -eq 'utf-8' -and -not $bom) { $enc = New-Object Text.UTF8Encoding($false) }
    } catch {
        $enc = [Text.Encoding]::GetEncoding(28591)
        $old = [IO.File]::ReadAllText($file, $enc)
    }
    $new = [regex]::Replace($old, '(?s)# >>> topbar >>>.*?# <<< topbar <<<\r?\n?', '')
    if ($new -ceq $old) { return }
    if ($new.Trim()) { [IO.File]::WriteAllText($file, $new, $enc) } else { [IO.File]::Delete($file) }
}

function Remove-UserParts {
    Invoke-Step 'its files in your profile' {
        $local = $env:LOCALAPPDATA
        $roam = $env:APPDATA
        foreach ($f in "$roam\WinRust\mods\rusty-lyrics.txt", "$roam\WinRust\mods\settings\rusty-lyrics.ini", "$roam\WinRust\mods\view-bar-spotify.txt",
            "$local\Microsoft\WindowsApps\viewbar.cmd", "$local\rs-search\content.bin") {
            if (Test-Path -LiteralPath $f) { [IO.File]::Delete($f) }
        }
        $widget = "$local\WinRust\spotify-widget"
        if (Test-Path -LiteralPath $widget) { [IO.Directory]::Delete($widget, $true) }
    }
    Invoke-Step 'its lines in your PowerShell profile' {
        $docs = [Environment]::GetFolderPath('MyDocuments')
        foreach ($d in 'WindowsPowerShell', 'PowerShell') { Remove-ProfileBlock (Join-Path $docs "$d\Microsoft.PowerShell_profile.ps1") }
    }
}

# The bar listened to Claude Code through a line in its settings; the program itself takes that line out again.
function Remove-ClaudeHooks {
    $settings = Join-Path $env:USERPROFILE '.claude\settings.json'
    $bar = Join-Path $Pf 'topbar\topbar.exe'
    if (-not (Test-Path -LiteralPath $settings) -or -not (Test-Path -LiteralPath $bar)) { return }
    if ([IO.File]::ReadAllText($settings) -notmatch 'topbar\.exe') { return }
    Invoke-Step 'its line in the Claude Code settings' {
        Copy-Item -LiteralPath $settings -Destination (Join-Path $Data 'claude-settings-before.json') -Force
        $script:HooksOff = $true
        $r = Invoke-Exe $bar '--claude-hooks off' 15
        if ([IO.File]::ReadAllText($settings) -match 'topbar\.exe') { throw "still there ($($r.Code) $($r.Text))" }
    }
}

# Nothing was removed after all: the line goes back as well.
function Undo-ClaudeHooks {
    if (-not $script:HooksOff) { return }
    Copy-Item -LiteralPath (Join-Path $Data 'claude-settings-before.json') -Destination (Join-Path $env:USERPROFILE '.claude\settings.json') -Force
}

function Clear-Signals {
    foreach ($f in $Ask, $Answer) {
        try { if (Test-Path -LiteralPath $f) { [IO.File]::Delete($f) } } catch { Write-Log "        ${f}: $($_.Exception.Message)" }
    }
}

function Test-Ended($process) {
    try { return $process.HasExited } catch {
        return [bool]([IO.File]::ReadAllText($Log) -match '(?m)^\S+ (end |STOPPED |FAILED  unexpected)')
    }
}

function Write-Lines([string[]]$lines) { Write-Host ''; foreach ($l in $lines) { Write-Host "  $l" } }

function Wait-Enter([string]$text) { Write-Host ''; [void](Read-Host "  $text") }

function Invoke-Front {
    $host.UI.RawUI.WindowTitle = 'Replace WinRust with Sheen'
    if (-not (Test-Path -LiteralPath $Sheen)) { Write-Lines 'sheen.exe is not here.'; Wait-Enter 'Press Enter to close'; return }
    if (-not [Environment]::Is64BitProcess) { Write-Lines 'This has to run in the 64-bit PowerShell.'; Wait-Enter 'Press Enter to close'; return }
    $me = [Security.Principal.WindowsIdentity]::GetCurrent()
    $admin = ([Security.Principal.WindowsPrincipal]$me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($admin) {
        Write-Lines 'Please do not start this as administrator: just double-click it.', 'Otherwise the desktop and Sheen would run with administrator rights.'
        Wait-Enter 'Press Enter to close'
        return
    }

    Write-Lines 'This removes WinRust and lets Sheen take over.', '',
        'WinRust''s own uninstaller is missing, so this does the same steps itself.',
        'A backup of the settings it touches goes to data\winrust-backup first.', '',
        'Windows asks for permission once. The bar and the desktop disappear for up to',
        'a minute and come back. Your open programs keep running.'
    $keep = $false
    if (Test-Path -LiteralPath (Join-Path $ProgData 'winrust-debloat\undo.txt')) {
        Write-Lines 'WinRust also switched off Windows telemetry, Copilot, Recall snapshots and the', 'suggestions and ads in Start.'
        Write-Host ''
        $a = Read-Host '  Keep those off? Enter = keep them off, N = back to how Windows had them'
        $keep = $a -notmatch '^\s*n'
    }
    Wait-Enter 'Press Enter to begin, or close this window to stop'

    [void][IO.Directory]::CreateDirectory($Data)
    [IO.File]::WriteAllText($Log, "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') begin, tweaks kept: $keep`r`n")
    Clear-Signals

    Remove-ClaudeHooks
    $ps = "$Sys\WindowsPowerShell\v1.0\powershell.exe"
    $list = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Stage remove -Sid $($me.User.Value)"
    if ($keep) { $list += ' -KeepTweaks' }
    Write-Lines 'Waiting for your permission...'
    try { $p = Start-Process -FilePath $ps -ArgumentList $list -Verb RunAs -WindowStyle Hidden -PassThru } catch {
        Write-Log "STOPPED $($_.Exception.Message)"
        Undo-ClaudeHooks
        Write-Lines 'Windows did not get permission, so nothing was changed.'
        Wait-Enter 'Press Enter to close'
        return
    }
    Write-Lines 'Removing WinRust...'
    [void](Invoke-Exe $Sheen '--quit' 15)
    $asked = $false
    while (-not (Test-Ended $p)) {
        if (-not $asked -and (Test-Path -LiteralPath $Ask)) {
            $asked = $true
            Write-Lines 'Bringing the Windows desktop back...'
            $up = $false
            try { $up = Restore-Explorer } catch { Write-Log "        desktop: $($_.Exception.Message)" }
            if ($up) { [IO.File]::WriteAllText($Answer, 'up') }
        }
        Start-Sleep -Milliseconds 200
    }
    Clear-Signals
    $text = [IO.File]::ReadAllText($Log)
    if ($text -match '(?m)^\S+ STOPPED (?<why>.*)$') {
        Undo-ClaudeHooks
        Write-Lines "It stopped before changing anything: $($Matches['why'].Trim())"
        Start-Process -FilePath $Sheen -ArgumentList '--try'
        Wait-Enter 'Press Enter to close'
        return
    }

    $up = $false
    try { $up = Restore-Explorer } catch { Write-Log "        desktop: $($_.Exception.Message)" }
    Remove-UserParts
    if (-not $up) {
        Write-Log 'the desktop is not back'
        Write-Lines 'WinRust is off, but the Windows desktop did not come back.', 'Restart the PC, then double-click sheen.exe.'
        Wait-Enter 'Press Enter to close'
        return
    }
    if ((Get-Process -Name 'topbar', 'rs-shell' -ErrorAction SilentlyContinue)) {
        Write-Log 'WinRust still runs, Sheen stays beside it'
        Write-Lines 'WinRust is still running, so Sheen does not take over yet.'
        Start-Process -FilePath $Sheen -ArgumentList '--try'
        Wait-Enter 'Press Enter to close'
        return
    }

    $cu = [Microsoft.Win32.Registry]::CurrentUser
    $k = $cu.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    $k.SetValue('Sheen', "`"$Sheen`"")
    $k.Close()
    $k = $cu.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', $true)
    if ($k) { $k.DeleteValue('Sheen', $false); $k.Close() }
    Write-Log 'ok      Sheen starts with Windows'
    Start-Sleep -Seconds 4
    Start-Process -FilePath $Sheen
    Write-Log 'ok      Sheen started'

    $bad = @([IO.File]::ReadAllLines($Log) | Where-Object { $_ -match '^\S+ FAILED' })
    if ($bad) {
        Write-Lines (@('Sheen has taken over. These parts of WinRust could not be removed:', '') + ($bad | ForEach-Object { $_ -replace '^\S+ FAILED\s+', '- ' }))
    } else {
        Write-Lines 'Done. WinRust is gone, and Sheen starts with Windows from now on.'
    }
    Write-Lines 'If anything looks wrong, run "Stop Sheen.cmd".'
    Wait-Enter 'Press Enter to close'
}

if ($Stage -eq 'remove') {
    $code = 2
    try { $code = Invoke-Removal } catch { Write-Log "FAILED  unexpected: $($_.Exception.Message)" }
    exit $code
}
if ($Stage -eq 'front') {
    try { Invoke-Front } catch {
        Write-Log "FAILED  unexpected: $($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)"
        Write-Lines "Something went wrong: $($_.Exception.Message)", 'If the taskbar is missing: Ctrl+Alt+Del, Task Manager, Run new task, explorer.exe.'
        Wait-Enter 'Press Enter to close'
    }
}
