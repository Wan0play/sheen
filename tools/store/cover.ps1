Add-Type -Path "$PSScriptRoot\See.cs" -ReferencedAssemblies System.Drawing, System.Windows.Forms
[void][S]::SetProcessDPIAware()
$f = New-Object Quiet; $f.BackgroundImage = [Drawing.Image]::FromFile("$PSScriptRoot\wall.jpg"); $f.BackgroundImageLayout = 'Stretch'
[Windows.Forms.Application]::Run($f)
