param($part)
Add-Type -Path "$PSScriptRoot\Screens.cs"
[S]::Aware()
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$env:SHEEN_HOME = "$root\home"
New-Item -ItemType Directory $env:SHEEN_HOME -Force | Out-Null
$sheen = "$root\sheen-fast\sheen.exe"
function screen { $script:p = Start-Process "$root\driver\IddSampleApp.exe" -PassThru -WindowStyle Minimized; Start-Sleep 7 }
function second { [S]::All() | Where-Object { -not ($_.flags -band 1) } | Select-Object -First 1 }
function own($n, $x, $y) {
  $env:APP_HOME = "$root\apphome-$n"; $env:APP_X = $x; $env:APP_Y = $y; $env:APP_TITLE = "try-$n"
  Start-Process "$PSScriptRoot\app\node_modules\electron\dist\electron.exe" -ArgumentList "$PSScriptRoot\app", '--no-sandbox'
  for ($i = 0; $i -lt 40 -and [S]::Find("try-$n") -eq 0; $i++) { Start-Sleep -Milliseconds 250 }
  Start-Sleep 1
}
function act($n) { $h = [S]::Find("try-$n"); Start-Process "$root\sheen-fast\act.exe" $h -Wait; Start-Sleep 1 }
function down($n) { [void][S]::ShowWindow([S]::Find("try-$n"), 6); Start-Sleep 1 }
screen
$s = second
own 'before' ($s.mon.l + 60) ($s.mon.t + 60)
[S]::Say('maximised on the second screen, no Sheen yet')
function halt($on) { Get-Process electron | ForEach-Object { if ($on) { [void][S]::NtSuspendProcess($_.Handle) } else { [void][S]::NtResumeProcess($_.Handle) } } }
if ($part -notmatch 'hung-app') {
  Start-Process $sheen; Start-Sleep 7
  own 'after' ($s.mon.l + 60) ($s.mon.t + 60)
  own 'main' 60 60
  [S]::Say('Sheen started, two more, one on each screen')
}
if ($part -eq 'windows') {
  down 'before'; act 'before'; [S]::Say('minimised and brought back from the bar')
  down 'after'
  Start-Process $sheen '--quit' -Wait; [S]::Say('Sheen ended')
  Start-Process $sheen; Start-Sleep 7
  [S]::Say('and started again, one still minimised')
  act 'after'; [S]::Say('and that one brought back')
  Get-Process sheen | Stop-Process -Force; Start-Sleep 5; [S]::Say('Sheen killed')
  Start-Process $sheen; Start-Sleep 7; [S]::Say('and started again')
  Stop-Process -Name explorer -Force; Start-Sleep 9
  if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer; Start-Sleep 8 }
  [S]::Say('Explorer started again')
}
if ($part -eq 'screens') {
  Stop-Process -Id $p.Id; Start-Sleep 4; [S]::Say('second screen pulled')
  screen; [S]::Say('second screen back')
  Stop-Process -Id $p.Id; Start-Sleep -Milliseconds 150; screen; [S]::Say('gone and back in a moment')
  $d = (second).dev
  "smaller and back: $([S]::Move($d, 1024, 0, 1920, 1080)) $([S]::Move($d, 1024, 0, 2560, 1440))"; Start-Sleep 4
  [S]::Say('changed and back in a moment')
  "scale: $([S]::Scale($d, 1))"; Start-Sleep 4; [S]::Say('scaled up')
  "scale: $([S]::Scale($d, 0)) move: $([S]::Move($d, -2560, -300, 0, 0))"; Start-Sleep 4; [S]::Say('left and higher')
}
if ($part -eq 'busy') {
  foreach ($seconds in 4, 9, 20) {
    $e = Get-Process explorer | Select-Object -First 1
    [void][S]::NtSuspendProcess($e.Handle)
    Start-Process $sheen; Start-Sleep $seconds
    [void][S]::NtResumeProcess($e.Handle); Start-Sleep 8
    [S]::Say("Sheen started while Explorer was busy for $seconds seconds")
    Get-Process sheen | Stop-Process -Force; Start-Sleep 5
  }
}

if ($part -eq 'hung-app') {
  foreach ($seconds in 3, 12) {
    halt $true; Start-Process $sheen; Start-Sleep $seconds; halt $false; Start-Sleep 8
    [S]::Say("Sheen started while the app hung for $seconds seconds")
    Start-Sleep 5
    halt $true; Get-Process sheen | Stop-Process -Force; Start-Sleep 4; Start-Process $sheen; Start-Sleep $seconds; halt $false; Start-Sleep 8
    [S]::Say("Sheen killed and started while it hung")
    Start-Process $sheen '--quit' -Wait; Start-Sleep 3
    [S]::Say("Sheen ended")
  }
}
if ($part -eq 'hung-explorer') {
  $d = (second).dev; $n = 0
  foreach ($seconds in 2, 4, 7, 12) {
    $n = 1 - $n; $e = Get-Process explorer | Select-Object -First 1
    [void][S]::NtSuspendProcess($e.Handle)
    "scale: $([S]::Scale($d, $n))"; Start-Sleep $seconds
    [void][S]::NtResumeProcess($e.Handle); Start-Sleep 8
    [S]::Say("scale changed while Explorer hung for $seconds seconds")
  }
}
if ($part -eq 'moved') {
  $m = [S]::Find('try-main')
  $w = $s.mon.l + 900
  Start-Process "$root\sheen-fast\act.exe" $m -Wait
  "scale: $([S]::Scale($s.dev, 2))"; Start-Sleep 5
  [S]::Say('second screen at another scale')
  foreach ($r in 1..3) { [S]::Keys(0x5B, 0x10, 0x27); Start-Sleep 2; [S]::Say('Win+Shift+Right') }
}

if ($part -eq 'tall') {
  $env:APP_TALL = '1'; own 'tall' ($s.mon.l + 60) ($s.mon.t + 60); $env:APP_TALL = ''
  [S]::Say('an app whose own size is the whole screen, maximised')
  down 'tall'; act 'tall'; [S]::Say('2.6.0: minimised and brought back')
  Start-Process $sheen '--quit' -Wait; Start-Process "$root\newer\sheen.exe"; Start-Sleep 8
  [S]::Say('now 2.7.0')
  [void][S]::ShowWindow([S]::Find('try-tall'), 3); Start-Sleep 1
  [S]::Say('maximised by hand')
  $env:PATH = $env:PATH; Copy-Item "$root\newer\act.exe" "$root\sheen-fast\act.exe" -Force
  down 'tall'; act 'tall'; [S]::Say('2.7.0: minimised and brought back')
}
