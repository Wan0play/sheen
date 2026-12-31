Add-Type -Path "$PSScriptRoot\lib.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware(); mkdir C:\t\out\sub,C:\t\other\in -Force | Out-Null
$say=@{ 'settext'={param($d,$t)[void][W]::Way($d,'settext',$t)}; 'replace'={param($d,$t)[W]::Put($d,$t);[W]::Ok($d)}; 'replace, a moment, ok'={param($d,$t)[W]::Put($d,$t);Start-Sleep -Milliseconds 500;[W]::Ok($d)}; 'replace with \'={param($d,$t)[W]::Put($d,"$t\");[W]::Ok($d)}; 'chars'={param($d,$t)[void][W]::Way($d,'chars',$t)}; 'quotes'={param($d,$t)[W]::Put($d,"`"$t`"");[W]::Ok($d)}; 'ok twice'={param($d,$t)[W]::Put($d,$t);[W]::Ok($d);Start-Sleep -Milliseconds 700; Write-Host "FOLDER    between: '$([W]::Field($d))' @ $([W]::Addr($d))"; [W]::Ok($d)} }
foreach($want in 'C:\t\other','C:\t\out\sub','C:\t\out'){ foreach($k in $say.Keys){
  $log='C:\t\log.txt'; Remove-Item $log -ea 0
  $p=Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-STA','-File',"$PSScriptRoot\folder.ps1",'-Dir','C:\t\out','-Log',$log
  $t=Get-Date; $d=[IntPtr]::Zero; while($d -eq [IntPtr]::Zero -and ((Get-Date)-$t).TotalSeconds -lt 12){ $d=[W]::Tops('#32770') | ? { [W]::Title($_) -ne 'System Properties' } | select -First 1; if(-not $d){$d=[IntPtr]::Zero}; Start-Sleep -Milliseconds 50 }
  [W]::Hide($d); Start-Sleep -Milliseconds 700
  & $say[$k] $d $want
  $t=Get-Date; while(-not (Test-Path $log) -and ((Get-Date)-$t).TotalSeconds -lt 2.5){ Start-Sleep -Milliseconds 50 }
  Start-Sleep -Milliseconds 150
  $r= if(Test-Path $log){ Get-Content $log } else { "still open: $(([W]::Tops('#32770')|%{[W]::Title($_)}) -join ', ') field='$([W]::Field($d))' @ $([W]::Addr($d))" }
  Write-Host ("FOLDER {0,-14} {1,-22} {2} {3}" -f $want,$k,$(if($r -like "*file=$want *"){'RIGHT'}else{'WRONG'}),$r)
  Stop-Process $p -Force -ea 0; Start-Sleep -Milliseconds 200
} }
