Add-Type -Path "$PSScriptRoot\Screens.cs"
[S]::Aware()
$root = "$PSScriptRoot\..\.."
$env:SHEEN_HOME = "$root\home"
New-Item -ItemType Directory $env:SHEEN_HOME -Force | Out-Null
$sheen = (Resolve-Path "$root\sheen-fast\sheen.exe").Path
function screen { $script:p = Start-Process "$root\driver\IddSampleApp.exe" -PassThru -WindowStyle Minimized; Start-Sleep 8 }
function second { [S]::All() | Where-Object { -not ($_.flags -band 1) } | Select-Object -First 1 }
function own($n, $x, $y) {
  $env:APP_HOME = "$root\apphome-$n"; $env:APP_X = $x; $env:APP_Y = $y; $env:APP_TITLE = "try-$n"
  Start-Process "$PSScriptRoot\app\node_modules\electron\dist\electron.exe" -ArgumentList "$PSScriptRoot\app", '--no-sandbox'
}
[S]::Say('before')
screen
[S]::Say('second screen there')
$s = second
if (-not $s) { 'NO SECOND SCREEN'; Get-PnpDevice -Class Display | Format-List; exit 1 }
own 'before' ($s.mon.l + 60) ($s.mon.t + 60)
Start-Sleep 8
[S]::Say('own title bar maximised on the second screen, no Sheen yet')
Start-Process $sheen
Start-Sleep 10
[S]::Say('Sheen started')
own 'after' ($s.mon.l + 60) ($s.mon.t + 60)
own 'main' 60 60
Start-Sleep 8
[S]::Say('two more, one on each screen')

Stop-Process -Id $p.Id; Start-Sleep 5
[S]::Say('second screen pulled')
screen; Start-Sleep 5
[S]::Say('second screen back')
Stop-Process -Id $p.Id; Start-Sleep -Milliseconds 150; screen
[S]::Say('second screen gone and back in a moment')

$d = (second).dev
"scale: $([S]::Scale($d, 1))"; Start-Sleep 6
[S]::Say('second screen scaled up')
"scale: $([S]::Scale($d, 0))"; Start-Sleep 6
"move: $([S]::Move($d, -(second).mon.r + (second).mon.l, -300, 0, 0))"; Start-Sleep 6
[S]::Say('second screen left and higher')

Stop-Process -Name explorer -Force; Start-Sleep 12
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer; Start-Sleep 10 }
[S]::Say('Explorer started again')
Get-Process sheen | Stop-Process -Force; Start-Sleep 6
[S]::Say('Sheen killed')
Start-Process $sheen; Start-Sleep 10
[S]::Say('Sheen again')
Start-Process $sheen '--quit' -Wait; Start-Process $sheen; Start-Sleep 10
[S]::Say('Sheen ended and at once started')
Get-ChildItem $env:SHEEN_HOME -Recurse -Include *.txt,*.toml | ForEach-Object { $_.FullName; Get-Content $_ -TotalCount 60 }
