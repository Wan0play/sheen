param($Exe)
$ErrorActionPreference='Continue'
function say($m){ Write-Host "e2e| $m" }
Add-Type -Path "$PSScriptRoot\lib.cs","$PSScriptRoot\drive.cs","$PSScriptRoot\use.cs","$PSScriptRoot\handles.cs" -ReferencedAssemblies System.Windows.Forms,System.Drawing,System
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
[W]::Aware()
$pics=@(); function shot($n){ $f="C:\t\e2e-$n.jpg"; [W]::Shot($f); $script:pics+="PICTURE e2e-$n "+[Convert]::ToBase64String([IO.File]::ReadAllBytes($f)) }
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]::Descendants
function all($h){ $A::FromHandle($h).FindAll($T,[Windows.Automation.Condition]::TrueCondition) }
function find($h,$name,$ms=4000){ $end=(Get-Date).AddMilliseconds($ms); do { $x=all $h | ? { $_.Current.Name -like "$name*" } | select -Last 1; if($x){ return $x }; Start-Sleep -Milliseconds 120 } while((Get-Date) -lt $end); say "NOT FOUND '$name' among: $((all $h | % { $_.Current.Name }) -join ' / ')" }
function spot($x){ $r=$x.Current.BoundingRectangle; @([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) }
Add-Type 'using System; using System.Runtime.InteropServices; public static class M { [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] static extern void mouse_event(uint f,int x,int y,uint d,IntPtr e); public static void At(int x,int y,bool right){ SetCursorPos(x,y); System.Threading.Thread.Sleep(200); mouse_event(right?8u:2u,0,0,0,IntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(right?16u:4u,0,0,0,IntPtr.Zero); System.Threading.Thread.Sleep(250); } }'
function click($h,$name,[switch]$right){ $x=find $h $name; if($x){ [W]::Key(0x12); [void][W]::SetForegroundWindow($h); if([W]::GetForegroundWindow() -ne $h){ [void][W]::PostMessage($h,0x112,[IntPtr]0xF020,[IntPtr]0); Start-Sleep -Milliseconds 400; [void][W]::PostMessage($h,0x112,[IntPtr]0xF120,[IntPtr]0); Start-Sleep -Milliseconds 700; $x=find $h $name }; Start-Sleep -Milliseconds 150; $p=spot $x; [M]::At($p[0],$p[1],[bool]$right) } }
function files(){ [W]::Tops('SheenFiles') }
function who($when){ say "handles on V: $when"; [H]::List('V') | % { say "   $_" } }
who 'before Sheen'
# Beside the program: what Explorer starts for us knows nothing of our variables.
mkdir C:\t\app\data -Force | Out-Null; Copy-Item $Exe C:\t\app\sheen.exe; $Exe="C:\t\app\sheen.exe"
"[general]`nwelcomed = true`nupdates = false`ninstall_updates = false`nmft_search = true`n" | Set-Content C:\t\app\data\config.toml
# The first start of Windows 11 covers everything with its questions.
$k='HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE'; New-Item $k -Force | Out-Null; Set-ItemProperty $k DisablePrivacyExperience 1 -Type DWord
function front(){ $x=[W]::GetForegroundWindow(); $p=0; $y=Get-Process | ? { $_.MainWindowHandle -eq $x }; "front: $([W]::Say($x)) $($y.Name)" }
say (front); Get-Process | ? { $_.Name -match 'WWAHost|OOBE|CloudExperience' } | % { say "in the way: $($_.Name) $($_.Id)"; Stop-Process $_ -Force -ea 0 }; Start-Sleep 2; say (front)
Start-Process $Exe -WorkingDirectory C:\t; Start-Sleep 7
say "before: $((files).Count) windows of Files, explorer windows: $([W]::Tops('CabinetWClass').Count)"
# The ways in.
$at=Get-Date; Start-Process explorer.exe 'shell:MyComputerFolder'; while(-not (files) -and ((Get-Date)-$at).TotalSeconds -lt 20){ Start-Sleep -Milliseconds 100 }; say "came after $(((Get-Date)-$at).TotalSeconds) s"; Start-Sleep 2
files | % { say "This PC of Windows gave: $([W]::Say($_))" }; say "explorer windows: $([W]::Tops('CabinetWClass').Count)"
shot 'thispc'; $pc=(files)[0]; if(-not $pc){ say 'NO WINDOW, opening one'; Start-Process $Exe -ArgumentList '--files','pc' -WorkingDirectory C:\t; Start-Sleep 3; $pc=(files)[0] }; if(-not $pc){ $pics | % { Write-Host $_ }; exit 1 }
say "named: $((all $pc | % { $_.Current.Name }) -join ' / ')"
# A disk that is plugged in while the window is open.
"select vdisk file=C:\t\q.vhdx","attach vdisk" | Set-Content C:\t\a.txt; diskpart /s C:\t\a.txt | Out-Null
say "plugged in: $([bool](find $pc 'Plugged' 6000))"
# Two more windows, in folders of V:. One of them minimised.
mkdir V:\sub -Force | Out-Null; 'hello' | Set-Content V:\hello.txt
Start-Process $Exe -ArgumentList '--files','V:\' -WorkingDirectory V:\; Start-Sleep 2; $w1=(files | ? { $_ -ne $pc })[0]
Start-Process $Exe -ArgumentList '--files','V:\sub' -WorkingDirectory V:\; Start-Sleep 2; $w2=(files | ? { $_ -ne $pc -and $_ -ne $w1 })[0]
say "others: $([W]::Title($w1)) , $([W]::Title($w2))"; [void][W]::PostMessage($w2,0x112,[IntPtr]0xF020,[IntPtr]0)
who 'with Sheen and two windows in V:'
function asks(){ [W]::Tops('#32770') | ? { [W]::Title($_) -match '^Format' } }
function format($l,$go){
  click $pc 'Throwaway' -right; shot "menu$go"; click $pc 'Format'; Start-Sleep 1; shot "card$go"
  say "card: $((all $pc | % { $_.Current.Name } | select -Last 3) -join ' / ')"
  click $pc 'Open the format window'; Start-Sleep 2
  $f=asks | ? { [W]::Title($_) -match '^Format' } | select -First 1; say "window: $([W]::Say($f)), ours enabled: $([W]::IsWindowEnabled($pc))"; shot "windows$go"
  say "others now: $([W]::Title($w1)) , $([W]::Title($w2))"; who "with the format window open, $go"
  [void][W]::PostMessage($f,0x111,[IntPtr]1,[W]::GetDlgItem($f,1)); Start-Sleep 1
  $q=asks | ? { $_ -ne $f } | select -First 1; [void][W]::PostMessage($q,0x111,[IntPtr]1,[W]::GetDlgItem($q,1)); Start-Sleep 4
  shot "end$go"; $used=$false
  asks | ? { $_ -ne $f } | % { say "said: $([W]::Say($_))"; $t=(find $_ 'This drive is in use' 300); if($t){ $script:inuse=$true; say "IN USE at $go"; who 'when in use'; [void][W]::PostMessage($_,0x466,[IntPtr]7,[IntPtr]0) } else { [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) } }
  Start-Sleep 1; for($i=0;$i -lt 6 -and (asks).Count;$i++){ asks | % { say "  closing $([W]::Say($_))"; [void][W]::PostMessage($_,0x466,[IntPtr]2,[IntPtr]0); [void][W]::PostMessage($_,0x111,[IntPtr]2,[IntPtr]0) }; Start-Sleep 1 }
  say "file left after ${go}: $(Test-Path V:\hello.txt)"
}
say ([D]::Facts('V')); format 'V' 1; say ([D]::Facts('V')); if($inuse){ $inuse=$false; say 'again with the other windows closed'; $w1,$w2 | % { [void][W]::PostMessage($_,0x10,[IntPtr]0,[IntPtr]0) }; Start-Sleep 2; format 'V' 2 }
if($inuse){ $inuse=$false; say 'again without the bar'; & $Exe --quit; Start-Sleep 4; say "left: $((Get-Process sheen -ea 0).Count), window $([W]::IsWindow($pc))"; format 'V' 3; Start-Process $Exe -WorkingDirectory C:\t; Start-Sleep 5 }
Start-Sleep 1; say "ours enabled again: $([W]::IsWindowEnabled($pc))"
# The page file: where this machine has its own, as on a PC with a second disk. Only looked at, never formatted.
say "pages: $([U]::Pages())"; $d=if([U]::Pages() -match 'D:\\pagefile'){'(D:)'}else{$null}
if($d){ $x=all $pc | ? { $_.Current.Name -like "*$d*" } | select -Last 1; $n=$x.Current.Name; click $pc $n -right; click $pc 'Format'; Start-Sleep 1; shot 'page'; say "page card: $((all $pc | % { $_.Current.Name } | select -Last 6) -join ' / ')"; click $pc 'Close' }
# The disk with Windows.
click $pc 'Windows (C:)' -right; click $pc 'Format'; Start-Sleep 1; shot 'system'; click $pc 'Close'
# Somebody is in the way.
$p=Start-Process cmd -PassThru -WorkingDirectory V:\ -WindowStyle Hidden -ArgumentList '/k'; Start-Sleep 1
click $pc 'Throwaway' -right; click $pc 'Format'; Start-Sleep 1; shot 'inuse'; click $pc 'Cancel'; Stop-Process $p -Force
# Another disk takes the letter while the card is open.
click $pc 'Plugged' -right; click $pc 'Format'; Start-Sleep 1
"select vdisk file=C:\t\q.vhdx","detach vdisk","select vdisk file=C:\t\z.vhdx","attach vdisk" | Set-Content C:\t\a.txt; diskpart /s C:\t\a.txt | Out-Null; Start-Sleep 2
say ([D]::Facts('Q')); click $pc 'Open the format window'; Start-Sleep 2; shot 'other'; say "windows of Windows: $([W]::Tops('#32770').Count)"; say ([D]::Facts('Q'))
say "crash: $(Get-Content C:\t\app\data\crash.txt -ea 0)"
# At rest.
Start-Sleep 10; $a=@{}; Get-Process sheen | % { $a[$_.Id]=$_.TotalProcessorTime.TotalMilliseconds }; Start-Sleep 5
Get-Process sheen | % { say "at rest, 5 s of $($_.Id) '$($_.MainWindowTitle)': $($_.TotalProcessorTime.TotalMilliseconds-$a[$_.Id]) ms" }; say "bar: $((Get-Process sheen | sort StartTime | select -First 1).Id)"
& $Exe --quit; $pics | % { Write-Host $_ }
