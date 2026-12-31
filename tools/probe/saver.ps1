param($Name,$Dir,$Filter,$Log)
Add-Type -AssemblyName System.Windows.Forms
$f=New-Object Windows.Forms.Form; $f.Text='A program'; $f.Width=500; $f.Height=300; $f.StartPosition='CenterScreen'
$f.Add_Shown({ $f.Activate(); $d=New-Object Windows.Forms.SaveFileDialog; $d.FileName=$Name; $d.InitialDirectory=$Dir; $d.Filter=$Filter
 $r=$d.ShowDialog($f); "result=$r file=$($d.FileName) kind=$($d.FilterIndex)" | Set-Content $Log; if($r -eq 'OK'){ 'new content' | Set-Content $d.FileName }; $f.Close() })
[void]$f.ShowDialog()
