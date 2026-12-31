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
function still($n){ Start-Sleep 10; Write-Host "START    ten seconds later: $((Get-Process sleep,sheen -ea 0 | % { "$($_.Id)" }) -join ' ') running, bar: $(([W]::Tops($null) | ? { [W]::Title($_) -like 'Sheen*' -or [W]::Class($_) -like 'Sheen*' } | % { [W]::Class($_) }) -join ' ')"; shot $n }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
function press($names){ foreach($w in [W]::Tops('')){ try { $e=[Windows.Automation.AutomationElement]::FromHandle($w); foreach($n in $names){ $c=New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty),$n; $b=$e.FindFirst('Descendants',$c); if($b){ Write-Host "START     found '$n' in $([W]::Class($w)) '$([W]::Title($w))' pattern $($b.GetSupportedPatterns().ProgrammaticName -join ',')"; try { $b.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() } catch { $r=$b.Current.BoundingRectangle; [W]::Spot([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) }; return $true } } } catch {} }; $false }
function mark { "START     mark: "+((Get-Content C:\t\app\sheen.exe -Stream Zone.Identifier -ea 0) -join ' | ')+"  streams: "+((Get-Item C:\t\app\sheen.exe -Stream *).Stream -join ',') }
New-Item $run -Force -ea 0 | Out-Null
New-Item HKLM:\SOFTWARE\Policies\Microsoft\Windows\System -Force -ea 0 | Out-Null
Set-ItemProperty HKLM:\SOFTWARE\Policies\Microsoft\Windows\System EnableSmartScreen 1 -Type DWord
Set-ItemProperty HKLM:\SOFTWARE\Policies\Microsoft\Windows\System ShellSmartScreenLevel Warn
Set-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer SmartScreenEnabled Warn
Write-Host "START smartscreen.exe there: $(Test-Path C:\Windows\System32\smartscreen.exe)"
Copy-Item $Exe C:\t\app\sheen.exe -Force
Set-ItemProperty $run Sheen '"C:\t\app\sheen.exe"'
Set-Content C:\t\app\sheen.exe -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://github.com/Wan0play/sheen/releases`r`nHostUrl=https://github.com/Wan0play/sheen/releases/download/v2.7.2/sheen.exe"
Start-Process explorer C:\t\app\sheen.exe; Start-Sleep 10; shot 'byhand'
Write-Host "START by hand, first: $((Get-Process sleep,sheen -ea 0).Count) processes"
[W]::Tops('') | % { Write-Host "START     window $([W]::Say($_))" }
[void](press @('More info')); Start-Sleep 2; [void](press @('Run anyway','Run')); Start-Sleep 6; shot 'runanyway'
Write-Host "START by hand, after Run anyway: $((Get-Process sheen -ea 0).Count) processes"; mark
signin 'after Run anyway'; shot 'signin'
[W]::Tops('#32770') | % { Write-Host "START     dialog $([W]::Say($_))" }
[void](press @('Cancel',"Don't run"))
Get-Process sheen -ea 0 | Stop-Process -Force; Start-Sleep 2
signin 'second sign-in'; mark
