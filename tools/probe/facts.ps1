param($As='admin')
$ErrorActionPreference='Continue'
$T="C:\t"; 
function say($m){ Write-Host "$As| $m" }
Add-Type -Path "$PSScriptRoot\lib.cs","$PSScriptRoot\drive.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing
[W]::Aware()
function shot($n){ $f="C:\t\$As-$n.jpg"; [W]::Shot($f); $b=[Convert]::ToBase64String([IO.File]::ReadAllBytes($f)); Write-Host "PICTURE $As-$n $b" }
say "admin=$(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')) LUA=$((gp HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System).EnableLUA) consent=$((gp HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System).ConsentPromptBehaviorAdmin)"
foreach($l in (Get-PSDrive -PSProvider FileSystem).Name + 'R' | sort -Unique){ if($l.Length -eq 1){ say ([D]::Facts($l)) } }
$sh=New-Object -ComObject Shell.Application
foreach($l in 'C','V','R','S'){ $i=$sh.Namespace(17).Items() | ? Path -eq "${l}:\"; say "verbs $l '$($i.Name)': $(($i.Verbs() | % Name) -join ' | ')" }
if($As -eq 'admin'){
  Get-StartApps | ? { $_.Name -match 'PC|Computer|Explorer' -or $_.AppID -match 'Computer|Explorer' } | % { say "startapp '$($_.Name)' = $($_.AppID)" }
  Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs","$env:ProgramData\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter *.lnk | ? Name -match 'computer|explorer|PC' | % { say "lnk $($_.FullName)" }
  function wins($t){ Start-Sleep 5; foreach($w in $sh.Windows()){ $p=try{$w.Document.Folder.Self.Path}catch{"?$_"}; say "$t hwnd=$($w.HWND) url='$($w.LocationURL)' name='$($w.LocationName)' path='$p' busy=$($w.Busy) state=$($w.ReadyState)" }; $sh.Windows() | % { $_.Quit() }; Start-Sleep 1 }
  Start-Process explorer.exe 'shell:MyComputerFolder'; wins 'mycomputer'
  Start-Process explorer.exe; wins 'plain'
  Start-Process explorer.exe 'shell:AppsFolder\Microsoft.Windows.Computer'; wins 'app computer'
  Start-Process explorer.exe 'shell:RecycleBinFolder'; wins 'bin'
}
function try1($l,$owner,$press,$name,$opt=1){
  say "=== $name : format window for $l owner=$owner"
  [D]::Open($l,$owner,$opt); Start-Sleep 4
  $d=[W]::Tops('#32770'); $d | % { say "window $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }
  if($owner){ say "owner enabled=$([W]::IsWindowEnabled([D]::F.Handle))" }
  say "consent running=$([bool](Get-Process consent -ea 0)) result so far=$([D]::R)"
  shot $name
  if($press -and $l -in 'V','R' -and $d.Count){
    $f=$d | ? { [W]::Title($_) -match 'Format' } | select -First 1
    [void][W]::PostMessage($f,0x111,[IntPtr]1,[W]::GetDlgItem($f,1)); Start-Sleep 3
    [W]::Tops('#32770') | % { say "after Start: $([W]::Say($_))"; if($_ -ne $f){ Write-Host ([W]::Tree($_)) } }
    say "consent running=$([bool](Get-Process consent -ea 0))"; shot "$name-start"
    $q=[W]::Tops('#32770') | ? { $_ -ne $f } | select -First 1
    if($q){ [void][W]::PostMessage($q,0x111,[IntPtr]1,[W]::GetDlgItem($q,1)); Start-Sleep 6
      [W]::Tops('#32770') | % { say "after OK: $([W]::Say($_))"; if($_ -ne $f){ Write-Host ([W]::Tree($_)) } }
      say "consent running=$([bool](Get-Process consent -ea 0))"; shot "$name-ok"
      [W]::Tops('#32770') | ? { $_ -ne $f } | % { [void][W]::PostMessage($_,0x111,[IntPtr]1,[IntPtr]0); [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) } ; Start-Sleep 1 }
  }
  [W]::Tops('#32770') | % { [void][W]::PostMessage($_,0x10,[IntPtr]0,[IntPtr]0); [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) }; Start-Sleep 2
  say "result=$([D]::R) left=$([W]::Tops('#32770').Count)"; say ([D]::Facts($l))
  Get-Process consent -ea 0 | Stop-Process -Force -ea 0
}
try1 'C' $true $false 'system'
try1 'S' $true $false 'subst'
try1 'V' $false $false 'noowner'
"hello" | Set-Content V:\hello.txt -ea 0; say "file there: $(Test-Path V:\hello.txt)"
try1 'V' $true $true 'volume'
say "file there after: $(Test-Path V:\hello.txt)"
try1 'R' $true $true 'raw'
