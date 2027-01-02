param($Exe)
$ErrorActionPreference='Continue'
function say($m){ Write-Host "e2e| $m" }
Add-Type -Path "$PSScriptRoot\lib.cs","$PSScriptRoot\drive.cs","$PSScriptRoot\use.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing,System
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
[W]::Aware()
$pics=@(); function shot($n){ $f="C:\t\e2e-$n.jpg"; [W]::Shot($f); $script:pics+="PICTURE e2e-$n "+[Convert]::ToBase64String([IO.File]::ReadAllBytes($f)) }
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]::Descendants
function all($h){ $A::FromHandle($h).FindAll($T,[Windows.Automation.Condition]::TrueCondition) }
function find($h,$name,$ms=4000){ $end=(Get-Date).AddMilliseconds($ms); do { $x=all $h | ? { $_.Current.Name -like "$name*" } | select -Last 1; if($x){ return $x }; Start-Sleep -Milliseconds 120 } while((Get-Date) -lt $end); say "NOT FOUND '$name' among: $((all $h | % { $_.Current.Name }) -join ' / ')" }
function spot($x){ $r=$x.Current.BoundingRectangle; @([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) }
Add-Type 'using System; using System.Runtime.InteropServices; public static class M { [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] static extern void mouse_event(uint f,int x,int y,uint d,IntPtr e); public static void At(int x,int y,bool right){ SetCursorPos(x,y); System.Threading.Thread.Sleep(200); mouse_event(right?8u:2u,0,0,0,IntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(right?16u:4u,0,0,0,IntPtr.Zero); System.Threading.Thread.Sleep(250); } }'
function click($h,$name,[switch]$right){ $x=find $h $name; if($x){ [void][W]::SetForegroundWindow($h); Start-Sleep -Milliseconds 150; $p=spot $x; [M]::At($p[0],$p[1],[bool]$right) } }
function files(){ [W]::Tops('SheenFiles') }
$env:SHEEN_HOME="C:\t\home"; mkdir C:\t\home -Force | Out-Null
"[general]`nwelcomed = true`nupdates = false`ninstall_updates = false`nmft_search = true`n" | Set-Content C:\t\home\config.toml
Start-Process $Exe -WorkingDirectory C:\t; Start-Sleep 7
say "before: $((files).Count) windows of Files, explorer windows: $([W]::Tops('CabinetWClass').Count)"
# The ways in.
Start-Process explorer.exe 'shell:MyComputerFolder'; Start-Sleep 4
files | % { say "This PC of Windows gave: $([W]::Say($_))" }; say "explorer windows: $([W]::Tops('CabinetWClass').Count)"
$pc=(files)[0]; shot 'thispc'
say "named: $((all $pc | % { $_.Current.Name }) -join ' / ')"
# A disk that is plugged in while the window is open.
"select vdisk file=C:\t\q.vhdx","attach vdisk" | Set-Content C:\t\a.txt; diskpart /s C:\t\a.txt | Out-Null
say "plugged in: $([bool](find $pc 'Plugged' 6000))"
# Two more windows, in folders of V:. One of them minimised.
mkdir V:\sub -Force | Out-Null; 'hello' | Set-Content V:\hello.txt
Start-Process $Exe -ArgumentList '--files','V:\' -WorkingDirectory V:\; Start-Sleep 2; $w1=(files | ? { $_ -ne $pc })[0]
Start-Process $Exe -ArgumentList '--files','V:\sub' -WorkingDirectory V:\; Start-Sleep 2; $w2=(files | ? { $_ -ne $pc -and $_ -ne $w1 })[0]
say "others: $([W]::Title($w1)) , $([W]::Title($w2))"; [void][W]::PostMessage($w2,0x112,[IntPtr]0xF020,[IntPtr]0)
# Without letting go: what Windows says when a window of ours is there.
function format($l,$go){
  click $pc 'Throwaway' -right; shot "menu$go"; click $pc 'Format'; Start-Sleep 1; shot "card$go"
  say "card: $((all $pc | % { $_.Current.Name } | select -Last 3) -join ' / ')"
  click $pc 'Open the format window'; Start-Sleep 3
  $f=[W]::Tops('#32770') | ? { [W]::Title($_) -match '^Format' } | select -First 1; say "window: $([W]::Say($f)), ours enabled: $([W]::IsWindowEnabled($pc))"; shot "windows$go"
  say "others now: $([W]::Title($w1)) , $([W]::Title($w2))"
  [void][W]::PostMessage($f,0x111,[IntPtr]1,[W]::GetDlgItem($f,1)); Start-Sleep 1
  $q=[W]::Tops('#32770') | ? { $_ -ne $f } | select -First 1; [void][W]::PostMessage($q,0x111,[IntPtr]1,[W]::GetDlgItem($q,1)); Start-Sleep 5
  shot "end$go"; [W]::Tops('#32770') | ? { $_ -ne $f } | % { say "said: $([W]::Say($_))"; Write-Host ([W]::Tree($_)) }
  for($i=0;$i -lt 5 -and [W]::Tops('#32770').Count;$i++){ [W]::Tops('#32770') | % { [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) }; Start-Sleep -Milliseconds 400 }
}
say ([D]::Facts('V')); format 'V' 1; say ([D]::Facts('V')); say "file left: $(Test-Path V:\hello.txt)"
Start-Sleep 1; say "ours enabled again: $([W]::IsWindowEnabled($pc))"
# The page file.
say "page file made: $([U]::Page('R:\pagefile.sys')) $([U]::Pages())"
click $pc 'Raw' -right; click $pc 'Format'; Start-Sleep 1; shot 'page'; say "page card: $((all $pc | % { $_.Current.Name } | select -Last 3) -join ' / ')"; click $pc 'Close'
# The disk with Windows.
click $pc 'Windows (C:)' -right; click $pc 'Format'; Start-Sleep 1; shot 'system'; click $pc 'Close'
# Somebody is in the way.
$p=Start-Process cmd -PassThru -WorkingDirectory V:\ -WindowStyle Hidden -ArgumentList '/k'; Start-Sleep 1
click $pc 'Throwaway' -right; click $pc 'Format'; Start-Sleep 1; shot 'inuse'; click $pc 'Cancel'; Stop-Process $p -Force
# Another disk takes the letter while the card is open.
click $pc 'Plugged' -right; click $pc 'Format'; Start-Sleep 1
"select vdisk file=C:\t\q.vhdx","detach vdisk","select vdisk file=C:\t\z.vhdx","attach vdisk" | Set-Content C:\t\a.txt; diskpart /s C:\t\a.txt | Out-Null; Start-Sleep 2
say ([D]::Facts('Q')); click $pc 'Open the format window'; Start-Sleep 2; shot 'other'; say "windows of Windows: $([W]::Tops('#32770').Count)"; say ([D]::Facts('Q'))
say "crash: $(Get-Content C:\t\home\crash.txt -ea 0)"
# At rest.
Start-Sleep 3; $a=(Get-Process sheen | % { $_.TotalProcessorTime.TotalMilliseconds } | measure -Sum).Sum; Start-Sleep 5; $b=(Get-Process sheen | % { $_.TotalProcessorTime.TotalMilliseconds } | measure -Sum).Sum; say "processor time of all in 5 s: $($b-$a) ms"
& $Exe --quit; $pics | % { Write-Host $_ }
