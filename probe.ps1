foreach($r in 'HKCU:','HKLM:'){ foreach($k in 'userNotificationListener','userNotificationListener\NonPackaged'){ $p="$r\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\$k"; if(!(Test-Path $p)){New-Item $p -Force >$null}; Set-ItemProperty $p Value Allow } }
[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null
[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]>$null
$n=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe')
function Toast($i,$tag){ $x=New-Object Windows.Data.Xml.Dom.XmlDocument; $x.LoadXml("<toast><visual><binding template='ToastGeneric'><text>Title $i</text><text>$('Some words that a message may well have in it. ' * 5) $i</text></binding></visual></toast>"); $t=[Windows.UI.Notifications.ToastNotification]::new($x); if($tag){$t.Tag=$tag}; $n.Show($t) }
function Snap { $h=@{}; Get-CimInstance Win32_Process | % { $h["$($_.Name) $($_.ProcessId)"]=[int64]$_.WriteTransferCount }; $h }
$h=Join-Path $env:RUNNER_TEMP home; mkdir $h >$null; $env:SHEEN_HOME=$h
$log=[System.Collections.ArrayList]::Synchronized((New-Object System.Collections.ArrayList))
$w=New-Object IO.FileSystemWatcher $h; $w.IncludeSubdirectories=$true
foreach($e in 'Changed','Created','Renamed'){ Register-ObjectEvent $w $e -MessageData $log -Action { $Event.MessageData.Add("$($Event.SourceEventArgs.ChangeType) $($Event.SourceEventArgs.Name)") >$null } >$null }
$w.EnableRaisingEvents=$true
function Spell($name,$secs,$gap,$tag){
  $log.Clear(); $a=Snap; $d=(Get-Counter '\PhysicalDisk(_Total)\Disk Write Bytes/sec' -ErrorAction SilentlyContinue).CounterSamples.CookedValue
  $w0=(Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter "Name='_Total'").DiskWriteBytesPersec
  $m0=(Get-CimInstance Win32_PerfRawData_PerfOS_Memory).PagesOutputPersec
  $s=[Diagnostics.Stopwatch]::StartNew(); $i=0
  while($s.Elapsed.TotalSeconds -lt $secs){ if($gap){ $i++; Toast $i $tag; Start-Sleep -Milliseconds $gap } else { Start-Sleep -Milliseconds 500 } }
  $b=Snap; $w1=(Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter "Name='_Total'").DiskWriteBytesPersec; $m1=(Get-CimInstance Win32_PerfRawData_PerfOS_Memory).PagesOutputPersec
  $top=($b.Keys | % { [pscustomobject]@{n=$_;d=($b[$_]-[int64]$a[$_])} } | sort d -desc | select -first 6 | % { "$($_.n)=$([math]::Round($_.d/1KB))KB" }) -join ', '
  "RESULT $name ($secs s, $i toasts): disk $([math]::Round(($w1-$w0)/1MB,1)) MB, paged out $(($m1-$m0)*4) KB; $top"
  $f=($log.ToArray() | group | sort Count -desc | select -first 8 | % { "$($_.Name) x$($_.Count)" }) -join ', '
  "RESULT   sheen itself: $(($b.Keys | ? { $_ -like 'sheen*' } | % { "$([math]::Round(($b[$_]-[int64]$a[$_])/1KB))KB" }) -join ' + ')"
  "RESULT   files: $f"
}
$now=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$items=1..200 | % { @{id=900000+$_;app='Chat';title="Somebody $_";body=('Some words that a message may well have in it. ' * 5);at_unix=$now-$_*60} }
[IO.File]::WriteAllText("$h\notify_history.json", (@{items=$items} | ConvertTo-Json -Depth 4))
Spell 'without Sheen' 20 0
$p=Start-Process sheen\sheen.exe -PassThru; Start-Sleep 12
"RESULT running $(!$p.HasExited) $((Get-Item sheen\sheen.exe).VersionInfo.FileVersion)"
Spell 'Sheen idle' 30 0
Spell 'Sheen, toasts' 70 1300
Spell 'Sheen idle after' 25 0
$c=[regex]::Matches([IO.File]::ReadAllText("$h\notify_history.json"),'"title": "Title (\d+)"').Count
"RESULT in the list: $c of the toasts"
Get-ChildItem $h -Recurse -File | % { "RESULT size $($_.Name) $($_.Length)" }
Get-Process sheen -ErrorAction SilentlyContinue | Stop-Process -Force
