param($Exe)
$ErrorActionPreference='Continue'
Add-Type -Path "$PSScriptRoot\lib.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware()
function shot($n){ [W]::Shot("$env:RUNNER_TEMP\$n.jpg"); $b=[Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:RUNNER_TEMP\$n.jpg")); Write-Host "PICTURE $n $b" }
$env:SHEEN_HOME="C:\t\home"; mkdir C:\t\home,C:\t\out,C:\t\other -Force | Out-Null
"[general]`nwelcomed = true`nupdates = false`ninstall_updates = false`n" | Set-Content C:\t\home\config.toml
Get-CimInstance Win32_OperatingSystem | % { Write-Host "$($_.Caption) $($_.Version)" }
Start-Process $Exe; Start-Sleep 8
[W]::Tops($null) | % { Write-Host "  top: $([W]::Say($_))" }

function begin($how,$name,$dir,$filter,$log){
  if($how -eq 'forms'){ return Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile","-STA","-ExecutionPolicy","Bypass","-File","$PSScriptRoot\saver.ps1","-Name","`"$name`"","-Dir",$dir,"-Filter","`"$filter`"","-Log",$log }
  if($how -like 'electron-*'){ $env:SAVER=($how.Substring(9),$name,$dir,$log) -join '|'; return Start-Process $electron -PassThru -ArgumentList "$PSScriptRoot\el" }
  $exe=@{edge="${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe";chrome="$env:ProgramFiles\Google\Chrome\Application\chrome.exe"}[$how]
  $u="C:\t\$how-profile"; mkdir "$u\Default" -Force | Out-Null
  (@{download=@{prompt_for_download=$true;default_directory=$dir;directory_upgrade=$true}} | ConvertTo-Json) | Set-Content "$u\Default\Preferences"
  return Start-Process $exe -PassThru -ArgumentList "--user-data-dir=$u","--no-first-run","--no-default-browser-check","--window-size=900,600","--window-position=20,20","`"file:///$($PSScriptRoot -replace '\\','/')/dl.html#$name`""
}
function case($title,$name,$filter,$dir='C:\t\out',$how='forms',$then=''){
  Write-Host "=== $title"
  $log="C:\t\log.txt"; Remove-Item $log -ea 0
  $p=begin $how $name $dir $filter $log
  $a=[W]::WaitFor('SheenAsk',15000)
  if($a -eq [IntPtr]::Zero){ Write-Host "NO SHEEN WINDOW"; [W]::Tops('#32770') | % { Write-Host "  $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }; shot ("none"+($title -replace '\W','')); Stop-Process $p -Force -ea 0; Get-Process msedge,chrome,electron -ea 0 | Stop-Process -Force -ea 0; return }
  Start-Sleep -Milliseconds 1500; Write-Host "  asking: $([W]::Say($a))"
  [W]::Tops('#32770') | % { Write-Host "  before: $([W]::Say($_))"; if($how -ne 'forms'){ Write-Host ([W]::Tree($_)) } }
  if($then -eq 'sub'){ [W]::At($a,330,200,2); Start-Sleep 1 }
  if($then -eq 'name'){ [W]::Click($a,700,24); Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('^a'); [System.Windows.Forms.SendKeys]::SendWait('renamed'); Start-Sleep -Milliseconds 500 }
  shot ($title -replace '\W','')
  [W]::Click($a,62,24)
  $t=Get-Date; $last=''; $yes=$false
  while(((Get-Date)-$t).TotalSeconds -lt 7 -and -not (Test-Path $log)){
    $d=[W]::Tops('#32770')
    $s=(($d+[W]::Tops('SheenAsk')) | % { [W]::Say($_) }) -join ' | '
    if($s -ne $last){ Write-Host ("  {0:n1}s {1}" -f ((Get-Date)-$t).TotalSeconds,$s); $last=$s }
    if($then -eq 'yes' -and -not $yes){ foreach($x in $d){ if([W]::Title($x) -like 'Confirm*'){ $yes=$true; Start-Sleep 1; [System.Windows.Forms.SendKeys]::SendWait('%y') } } }
    if($d.Count -eq 0 -and ((Get-Date)-$t).TotalSeconds -gt 2){ break }
    Start-Sleep -Milliseconds 60 }
  Start-Sleep -Milliseconds 700
  [W]::Tops('#32770') | % { Write-Host "  LEFT: $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }
  if([W]::Tops('#32770').Count){ shot ("after"+($title -replace '\W','')) }
  if(Test-Path $log){ Write-Host "  SAVED: $(Get-Content $log)" }
  Get-ChildItem C:\t\out -File -Recurse | % { Write-Host "  file $($_.FullName) $($_.Length)" }
  Stop-Process $p -Force -ea 0; Get-Process msedge,chrome,electron -ea 0 | Stop-Process -Force -ea 0; Start-Sleep 1
}
mkdir C:\t\out\sub -Force | Out-Null
$electron=(Get-ChildItem C:\t\el\node_modules\electron\dist\electron.exe -ea 0).FullName
$txt='Text (*.txt)|*.txt|All files (*.*)|*.*'
case 'warm up' 'warm.txt' $txt
case 'forms, another folder' 'report.txt' $txt -then sub
case 'forms, another name' 'report2.txt' $txt -then name
case 'forms, This PC' 'pc.txt' $txt '::{20D04FE0-3AEA-1069-A2D8-08002B30309D}'
Remove-Item C:\t\out\renamed* -ea 0
case 'electron, another folder' 'a.v2.json' -how electron-dialog -then sub
case 'electron filters, another name' 'filt.md' -how electron-filters -then name
case 'electron download, same' 'down.md' -how electron-download
case 'chrome, same' 'chrome.md' -how chrome
'old' | Set-Content C:\t\out\over.md
case 'electron overwrite' 'over.md' -how electron-dialog -then yes
Get-Content C:\t\home\crash.txt -ea 0
Get-ChildItem $env:USERPROFILE\Downloads -File | % { Write-Host "  downloads: $($_.Name)" }
