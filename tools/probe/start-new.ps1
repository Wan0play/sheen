# Sign in again, as far as Explorer is concerned: it runs what stands under Run once in every session.
param($Exe)
Add-Type -Path "$PSScriptRoot\lib.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware()
$run='HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$env:SHEEN_HOME=$null
$dir="$env:LOCALAPPDATA\Sheen"; mkdir $dir,C:\t\app,C:\t\moved -Force | Out-Null
"[general]`nwelcomed = true`nupdates = false`ninstall_updates = false`n" | Set-Content $dir\config.toml
function signin($what){
  Get-Process sheen -ea 0 | Stop-Process -Force; Start-Sleep 2
  Get-ChildItem HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo -ea 0 | % { Write-Host "   session $($_.PSChildName): $((Get-ChildItem $_.PSPath).PSChildName -join ',')"; Remove-Item "$($_.PSPath)\RunStuffHasBeenRun" -Recurse -Force -ea 0 }
  Get-Process explorer -ea 0 | Stop-Process -Force; Start-Sleep 2
  if(-not (Get-Process explorer -ea 0)){ Start-Process explorer }
  $t=Get-Date; while(-not (Get-Process sheen -ea 0) -and ((Get-Date)-$t).TotalSeconds -lt 15){ Start-Sleep -Milliseconds 300 }
  $p=Get-Process sheen -ea 0 | select -First 1
  Write-Host ("START {0}: {1} after {2:n0}s; entry={3}" -f $what,$(if($p){"started $($p.Path) $($p.FileVersion)"}else{'NOT started'}),((Get-Date)-$t).TotalSeconds,(Get-ItemProperty $run -ea 0).Sheen)
  [W]::Tops($null) | ? { [W]::Class($_) -eq '#32770' } | % { Write-Host "   dialog: $([W]::Say($_))" }
}
function shot($n){ [W]::Shot("$env:RUNNER_TEMP\$n.jpg"); Write-Host "PICTURE $n $([Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:RUNNER_TEMP\$n.jpg")))" }
function entry { "entry=$((Get-ItemProperty $run -ea 0).Sheen)" }
New-Item $run -Force -ea 0 | Out-Null
Copy-Item $Exe C:\t\app\sheen.exe -Force
Write-Host "START $(entry) before"
Start-Process C:\t\app\sheen.exe; Start-Sleep 23; shot 'offer'
Write-Host "START $(entry) while it asks"
[W]::Spot(660,737); Start-Sleep 2; shot 'clicked'
Write-Host "START $(entry) after the click"
signin 'after the click'
Get-Process sheen -ea 0 | Stop-Process -Force; Start-Sleep 1
Move-Item C:\t\app\sheen.exe C:\t\moved\sheen.exe -Force
Start-Process C:\t\moved\sheen.exe; Start-Sleep 6; Write-Host "START $(entry) after a move, opened once by hand"
signin 'after the move'
Set-Content C:\t\moved\sheen.exe -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nHostUrl=https://github.com/`r`nAppZoneId=4"
signin 'marked as a download, and let through by SmartScreen'
