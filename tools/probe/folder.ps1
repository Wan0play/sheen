param($Dir,$Log)
Add-Type -AssemblyName System.Windows.Forms
$f=New-Object Windows.Forms.Form; $f.Text='A program'
$f.Add_Shown({ $f.Activate(); $d=New-Object Windows.Forms.FolderBrowserDialog; $d.InitialDirectory=$Dir; $r=$d.ShowDialog($f); "result=$r file=$($d.SelectedPath) " | Set-Content $Log; $f.Close() })
[void]$f.ShowDialog()
