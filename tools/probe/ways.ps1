# Which way of typing a path into the Save dialog of Windows does it take notice of?
param($Hidden)
Add-Type -Path "$PSScriptRoot\lib.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware(); mkdir C:\t\out,C:\t\other -Force | Out-Null
Get-CimInstance Win32_OperatingSystem | % { Write-Host "$($_.Caption) $($_.Version)" }
'x' | Set-Content C:\t\other\picked.txt
foreach($kind in 'saver','opener'){ foreach($way in 'settext','settext','replace','settext+change','settext+update+change','settext+killfocus','settext+modify','combo','chars','focus+settext'){
  $log="C:\t\log.txt"; Remove-Item $log -ea 0
  $want= if($kind -eq 'saver'){ "C:\t\other\$($way -replace '\W','')-new.txt" } else { 'C:\t\other\picked.txt' }; if($kind -eq 'saver'){ Remove-Item $want -ea 0 }
  $p=Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile","-STA","-ExecutionPolicy","Bypass","-File","$PSScriptRoot\$kind.ps1","-Name","report.txt","-Dir","C:\t\out","-Filter","`"Text (*.txt)|*.txt`"","-Log",$log
  $d=[W]::WaitFor('#32770',15000); [W]::Hide($d); Start-Sleep -Milliseconds 900
  $now=[W]::Way($d,$way,$want)
  $t=Get-Date; while(-not (Test-Path $log) -and ((Get-Date)-$t).TotalSeconds -lt 3){ Start-Sleep -Milliseconds 50 }
  Start-Sleep -Milliseconds 200
  $r= if(Test-Path $log){ Get-Content $log } else { 'still open: '+(([W]::Tops('#32770')|%{[W]::Title($_)}) -join ', ') }
  Write-Host ("{0,-7} {1,-22} {2} field='{3}' {4}" -f $kind,$way,$(if($r -like "*file=$want *"){'RIGHT'}else{'WRONG'}),$now,$r)
  Stop-Process $p -Force -ea 0; Start-Sleep -Milliseconds 300; Remove-Item C:\t\out\*.txt -ea 0
} }
