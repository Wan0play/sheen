# What becomes of the ending, the folder and the kind of file, in the ways an answer can be given?
Add-Type -Path "$PSScriptRoot\lib.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware(); mkdir C:\t\out,C:\t\other -Force | Out-Null
$electron=(Get-ChildItem C:\t\el\node_modules\electron\dist\electron.exe -ea 0).FullName
$all='All files (*.*)|*.*'; $two='Text (*.txt)|*.txt|Markdown (*.md)|*.md|All files (*.*)|*.*'
function try1($how,$name,$filter,$what,$do,$dir='C:\t\out'){
  $log="C:\t\log.txt"; Remove-Item $log -ea 0
  if($how -eq 'forms'){ $p=Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile","-STA","-ExecutionPolicy","Bypass","-File","$PSScriptRoot\saver.ps1","-Name","`"$name`"","-Dir",$dir,"-Filter","`"$filter`"","-Log",$log }
  else { $env:SAVER=("$filter",$name,$dir,$log) -join '|'; $p=Start-Process $electron -PassThru -ArgumentList "$PSScriptRoot\el" }
  $d=[W]::WaitFor('#32770',15000); [W]::Hide($d); Start-Sleep -Milliseconds 900
  $before="$([W]::Field($d)) @ $([W]::Addr($d))"
  & $do $d
  $t=Get-Date; while(-not (Test-Path $log) -and ((Get-Date)-$t).TotalSeconds -lt 3){ Start-Sleep -Milliseconds 50 }
  Start-Sleep -Milliseconds 200
  $r= if(Test-Path $log){ Get-Content $log } else { "still open: $(([W]::Tops('#32770')|%{[W]::Title($_)}) -join ', ') field=$([W]::Field($d)) @ $([W]::Addr($d))" }
  Write-Host ("RESULT {0,-8} {1,-18} {2,-34} [{3}] {4}" -f $how,$name,$what,$before,$r)
  Stop-Process $p -Force -ea 0; Get-Process electron -ea 0 | Stop-Process -Force -ea 0; Start-Sleep -Milliseconds 300; Get-ChildItem C:\t\out,C:\t\other -File | Remove-Item -ea 0
}
foreach($k in 'endok','all','keys','focus keys','open keys enter'){
  try1 forms 'report.txt' $two "kind by $k" { param($d) [W]::KindWay($d,1,$k); Start-Sleep -Milliseconds 300; Write-Host "   field after: $([W]::Field($d))"; [W]::Ok($d) }
  try1 forms 'report.txt' $two "kind by $k, typed" { param($d) [W]::KindWay($d,1,$k); Start-Sleep -Milliseconds 300; [W]::Put($d,'C:\t\other\new.md'); [W]::Ok($d) }
}
