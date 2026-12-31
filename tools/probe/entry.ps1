param($Exe)
$k='HKCU\Software\Microsoft\Windows\CurrentVersion\Run'
reg add $k /v Sheen /d '"C:\x\sheen.exe"' /f | Out-Null
Write-Host "ENTRY before: $(reg query $k)"
$p=Start-Process $Exe -ArgumentList '--elevated','on','--no-relaunch' -PassThru; [void]$p.WaitForExit(8000); Write-Host "ENTRY exited=$($p.HasExited) code=$($p.ExitCode)"
Write-Host "ENTRY after: $(reg query $k)"; Write-Host "ENTRY task: $((Get-ScheduledTask Sheen -ea 0).Actions[0].Execute)"
Start-Sleep 3; Write-Host "ENTRY later: $(reg query $k)"
Get-Process sheen -ea 0 | % { Write-Host "ENTRY left $($_.Id) $($_.MainWindowTitle)" }
$p=Start-Process $Exe -ArgumentList '--elevated','off','--no-relaunch' -PassThru; [void]$p.WaitForExit(8000); Write-Host "ENTRY off: exited=$($p.HasExited) code=$($p.ExitCode) task: $((Get-ScheduledTask Sheen -ea 0).Actions[0].Execute)"
