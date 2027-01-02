# Runs as somebody who signed in the usual way: an administrator whose rights are only used after a question.
param($Part)
$ErrorActionPreference='Continue'; $As="medium$Part"
function say($m){ Write-Output "$As| $m" }
Add-Type -Path "$PSScriptRoot\lib.cs","$PSScriptRoot\drive.cs","$PSScriptRoot\use.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing,System
[W]::Aware()
function shot($n){ $f="C:\t\$As-$n.jpg"; [W]::Shot($f); [IO.File]::WriteAllText("C:\t\$As-$n.b64","PICTURE $As-$n "+[Convert]::ToBase64String([IO.File]::ReadAllBytes($f))) }
say "level=$((whoami /groups | Select-String 'Mandatory Label') -replace '\s+',' ') admin=$(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators'))"
function press($l,$name){
  $before=([D]::Facts($l)); [D]::Open($l,$true,1); Start-Sleep 3
  say "$name opened: consent=$([bool](Get-Process consent -ea 0)) result=$([D]::R)"; [W]::Tops('#32770') | % { say "  $([W]::Say($_))" }; shot "$name-1"
  $f=[W]::Tops('#32770') | ? { [W]::Title($_) -match '^Format' } | select -First 1
  if($f){ [void][W]::PostMessage($f,0x111,[IntPtr]1,[W]::GetDlgItem($f,1)); Start-Sleep 1
    $q=[W]::Tops('#32770') | ? { $_ -ne $f -and [W]::Title($_) -match '^Format' } | select -First 1
    if($q){ [void][W]::PostMessage($q,0x111,[IntPtr]1,[W]::GetDlgItem($q,1)) }; Start-Sleep 4
    say "$name started: consent=$([bool](Get-Process consent -ea 0))"; [W]::Tops('#32770') | % { say "  $([W]::Say($_))" }; shot "$name-2" }
  say "before $($before.Substring(0,75))"; say "after  $(([D]::Facts($l)).Substring(0,75))"
  for($i=0;$i -lt 4;$i++){ [W]::Tops('#32770') | % { [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) }; Start-Sleep -Milliseconds 300 }
}
press 'W' 'inside'; press 'V' 'plugged'
'done' | Set-Content "C:\t\$As.done"
