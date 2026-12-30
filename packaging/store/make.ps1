# Packs a built sheen.exe the way the Microsoft Store takes it. Signs nothing: the Store does that itself.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Version,
      [string]$Name = 'Wan0play.Sheen', [string]$Publisher = 'CN=Sheen test, not for release')
$ErrorActionPreference = 'Stop'
$dir = Join-Path ([IO.Path]::GetTempPath()) "sheen-store-$PID-$Version"
New-Item -ItemType Directory "$dir\assets" -Force | Out-Null
Copy-Item $Exe "$dir\sheen.exe"
Copy-Item "$PSScriptRoot\assets\*" "$dir\assets"
$m = [IO.File]::ReadAllText("$PSScriptRoot\AppxManifest.xml")
$m = $m.Replace('"NAME"', "`"$Name`"").Replace('"PUBLISHER"', "`"$Publisher`"").Replace('"VERSION"', "`"$Version`"")
[IO.File]::WriteAllText("$dir\AppxManifest.xml", $m)
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
& $tool.FullName pack /o /d $dir /p $Out | Select-Object -Last 2
if ($LASTEXITCODE) { throw 'makeappx' }
