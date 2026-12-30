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
if ($part -ne 'busy') {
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
