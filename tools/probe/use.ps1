param($As='admin')
$ErrorActionPreference='Continue'
function say($m){ Write-Host "$As| $m" }
Add-Type -Path "$PSScriptRoot\lib.cs","$PSScriptRoot\drive.cs","$PSScriptRoot\use.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing,System
[W]::Aware()
function shot($n){ $f="C:\t\$As-$n.jpg"; [W]::Shot($f); [IO.File]::WriteAllText("C:\t\$As-$n.b64","PICTURE $As-$n "+[Convert]::ToBase64String([IO.File]::ReadAllBytes($f))) }
function who($t){ say "who $t | volume: $([U]::Who('\\.\V:',0,0x80)) | root: $([U]::Who('V:\',0x02000000,0x80))" }
function press($name,$l='V'){
  say "=== $name"; [D]::Open($l,$true,1); Start-Sleep 2
  say "consent=$([bool](Get-Process consent -ea 0)) result=$([D]::R)"; shot $name
  $f=[W]::Tops('#32770') | ? { [W]::Title($_) -match '^Format' } | select -First 1
  if($f){ [void][W]::PostMessage($f,0x111,[IntPtr]1,[W]::GetDlgItem($f,1)); Start-Sleep 1
    $q=[W]::Tops('#32770') | ? { $_ -ne $f -and [W]::Title($_) -match '^Format' } | select -First 1
    if($q){ [void][W]::PostMessage($q,0x111,[IntPtr]1,[W]::GetDlgItem($q,1)) }; Start-Sleep 4
    [W]::Tops('#32770') | ? { $_ -ne $f } | % { say "after OK: $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }; shot "$name-ok" }
  [W]::Tops('#32770') | % { say "open: $([W]::Say($_))" }
  for($i=0;$i -lt 6 -and [W]::Tops('#32770').Count;$i++){ [W]::Tops('#32770') | % { [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0); [void][W]::PostMessage($_,0x10,[IntPtr]0,[IntPtr]0) }; Start-Sleep -Milliseconds 400 }
  say "result=$([D]::R) $([D]::Facts($l).Substring(0,70)) file=$(Test-Path ${l}:\hello.txt)"
  if($As -eq 'admin' -or $true){ 'hello' | Set-Content "${l}:\hello.txt" -ea 0 }
}
Start-Process cmd '/c start /min mmsys.cpl' -WindowStyle Hidden -ea 0
'hello' | Set-Content V:\hello.txt
who 'nothing'
$p=Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','$f=[IO.File]::Open("V:\hello.txt","Open","Read","None"); Start-Sleep 300'; Start-Sleep 3
who "file held by $($p.Id)"; press 'held-file'; Stop-Process $p; Start-Sleep 1
$p=Start-Process cmd -PassThru -WorkingDirectory V:\ -WindowStyle Hidden -ArgumentList '/k'; Start-Sleep 1
who "cwd held by $($p.Id)"; press 'held-cwd'; Stop-Process $p; Start-Sleep 1
if($As -eq 'admin'){
  $h=[U]::CreateFile('\\.\V:',0x80000000,7,[IntPtr]0,3,0,[IntPtr]0); who "volume handle held by $PID"; press 'held-volume'; [void][U]::CloseHandle($h)
  say "pages before: $([U]::Pages())"; say "made: $([U]::Page('V:\pagefile.sys'))"; say "pages after: $([U]::Pages())"; say "existing: $((gp 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management').ExistingPageFiles)"
  who 'page file'; press 'held-page'
  Get-PhysicalDisk | % { say "disk $($_.DeviceId) $($_.FriendlyName) bus=$($_.BusType) pool=$($_.CanPool) why=$($_.CannotPoolReason)" }
}
else { say "pages: $([U]::Pages())" }
