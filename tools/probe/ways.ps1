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
  Stop-Process $p -Force -ea 0; Get-Process electron -ea 0 | Stop-Process -Force -ea 0; Start-Sleep -Milliseconds 300; Remove-Item C:\t\out\*.*,C:\t\other\*.* -ea 0
}
$ok={ param($d) [W]::Ok($d) }
$full={ param($d) [W]::Put($d,'C:\t\other\'+[W]::Field($d)); [W]::Ok($d) }
$walk={ param($d) $f=[W]::Field($d); [W]::Put($d,'C:\t\other'); [W]::Ok($d); foreach($i in 1..40){ Start-Sleep -Milliseconds 50; if([W]::Field($d) -ne 'C:\t\other'){ break } }; Write-Host "   walked after $($i*50) ms: '$([W]::Field($d))' @ $([W]::Addr($d))"; [W]::Ok($d) }
$new={ param($d) [W]::Put($d,'C:\t\other\renamed'); [W]::Ok($d) }
$kind={ param($d) [W]::Kind($d,1); Start-Sleep -Milliseconds 200; Write-Host "   after kind: '$([W]::Field($d))'"; [W]::Put($d,'C:\t\other\renamed'); [W]::Ok($d) }
$kindok={ param($d) [W]::Kind($d,1); Start-Sleep -Milliseconds 200; [W]::Ok($d) }
foreach($x in @(@('forms','a.v2.json',$all),@('forms','report.txt',$two),@('electron','a.v2.json','dialog'),@('electron','plan.md','filters'),@('electron','down.md','download'))){
  foreach($y in @(@('ok only',$ok),@('full path, name as shown',$full),@('walk to the folder, then ok',$walk),@('full path, new name',$new))){ try1 $x[0] $x[1] $x[2] $y[0] $y[1] } }
try1 forms 'report.txt' $two 'other kind, new name' $kind
try1 forms 'report.txt' $two 'other kind' $kindok
try1 forms '' $two 'no name suggested, new name' $new
try1 forms '' $two 'no name suggested, as 2.7.2 does' { param($d) [void][W]::Way($d,'settext','C:\t\other\renamed.txt') }
try1 electron 'my file.md' 'dialog' 'starts in This PC, as 2.7.2 does' { param($d) [void][W]::Way($d,'settext','C:\t\other\renamed.txt') } '::{20D04FE0-3AEA-1069-A2D8-08002B30309D}'
