# Asks Microsoft Defender what it thinks of a file, as it would on the PC of somebody who downloads it.
# For the machines of GitHub, which are thrown away afterwards: it changes the settings of Defender.
# Ends with 1 when Defender names a threat. A Defender that does not work here is a warning, not a verdict.
param([Parameter(Mandatory)][string]$File)
$ErrorActionPreference = 'Continue'
$file = (Resolve-Path $File).Path
$mp = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe"

function Set-Scanner {
    # These machines leave whole drives out of the scan. Files are looked up in the cloud, but none is sent there.
    $p = Get-MpPreference -ErrorAction SilentlyContinue
    if ($p.ExclusionPath) { Remove-MpPreference -ExclusionPath $p.ExclusionPath -ErrorAction SilentlyContinue }
    Set-MpPreference -SubmitSamplesConsent 2 -MAPSReporting Advanced -CloudBlockLevel High -ErrorAction SilentlyContinue
}
function Test-File([string]$f) {
    $said = & $mp -Scan -ScanType 3 -File $f -DisableRemediation | Out-String
    Write-Host $said
    if ($said -match 'found no threats') { 'clean' } elseif ($said -match 'Threat\s+:') { 'threat' } else { 'silent' }
}

if (-not (Test-Path $mp)) { Write-Host '::warning::Defender is not on this machine, so the file was not scanned.'; exit 0 }
Start-Service WinDefend -ErrorAction SilentlyContinue
Set-Scanner
Update-MpSignature -ErrorAction SilentlyContinue
# It restarts itself after an update.
foreach ($i in 1..24) {
    Start-Sleep 5
    if ((Get-MpComputerStatus -ErrorAction SilentlyContinue).AMServiceEnabled) { break }
    Start-Service WinDefend -ErrorAction SilentlyContinue
}
Set-Scanner
Get-MpComputerStatus -ErrorAction SilentlyContinue | Format-List AntivirusSignatureVersion, AntivirusSignatureLastUpdated, AMEngineVersion | Out-Host

# The harmless text that every scanner knows has to be found, or a clean answer means nothing.
$control = Join-Path $env:RUNNER_TEMP 'control.txt'
[IO.File]::WriteAllText($control, 'X5O!P%@AP[4\PZX54(P^)7CC)7}$EICAR' + '-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*')
$works = (Test-File $control) -eq 'threat'
Remove-Item $control -ErrorAction SilentlyContinue
if (-not $works) { Write-Host '::warning::Defender does not work on this machine today, so the file was not scanned.'; exit 0 }

switch (Test-File $file) {
    'clean' { Write-Host "Defender found no threats in $file"; exit 0 }
    'threat' { Write-Host "::error::Defender calls $file a threat. The name is above. See docs/RELEASE_SIGNING.md."; exit 1 }
    default { Write-Host '::warning::Defender gave no answer about the file.'; exit 0 }
}
