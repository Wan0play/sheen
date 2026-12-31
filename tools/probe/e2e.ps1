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
function case($title,$name,$filter,$dir='C:\t\out'){
  Write-Host "=== $title"
  $log="C:\t\log.txt"; Remove-Item $log -ea 0
  $p=Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile","-STA","-ExecutionPolicy","Bypass","-File","$PSScriptRoot\saver.ps1","-Name","`"$name`"","-Dir",$dir,"-Filter","`"$filter`"","-Log",$log
  $a=[W]::WaitFor('SheenAsk',20000)
  if($a -eq [IntPtr]::Zero){ Write-Host "NO SHEEN WINDOW"; [W]::Tops('#32770') | % { Write-Host "  $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }; shot "none"; Stop-Process $p -Force -ea 0; return }
  Start-Sleep 2; Write-Host "  asking: $([W]::Say($a))"
  [W]::Tops('#32770') | % { Write-Host "  before: $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }
  shot ($title -replace '\W','')
  [W]::Click($a,62,24)
  $t=Get-Date; $last=''
  while(((Get-Date)-$t).TotalSeconds -lt 9 -and -not $p.HasExited){
    $s=(([W]::Tops('#32770')+[W]::Tops('SheenAsk')) | % { [W]::Say($_) }) -join ' | '
    if($s -ne $last){ Write-Host ("  {0:n1}s {1}" -f ((Get-Date)-$t).TotalSeconds,$s); $last=$s }
    Start-Sleep -Milliseconds 60 }
  [W]::Tops('#32770') | % { Write-Host "  LEFT: $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }
  if(-not $p.HasExited){ shot ("after"+($title -replace '\W','')) }
  if(Test-Path $log){ Write-Host "  SAVED: $(Get-Content $log)" } else { Write-Host "  NOT SAVED" }
  Get-ChildItem C:\t\out,C:\t\other -File | % { Write-Host "  file $($_.FullName) $($_.Length)" }
  Stop-Process $p -Force -ea 0; Start-Sleep 1
}
$txt='Text (*.txt)|*.txt|All files (*.*)|*.*'
case 'suggested name' 'report.txt' $txt
case 'all files' 'notes.md' 'All files (*.*)|*.*'
case 'markdown' 'plan.md' 'Markdown (*.md)|*.md'
'old' | Set-Content C:\t\out\there.txt
case 'overwrite' 'there.txt' $txt
case 'no filter' 'data.json' ''
Get-Content C:\t\home\crash.txt -ea 0
