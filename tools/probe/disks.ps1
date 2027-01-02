# Disks that exist only on this machine for as long as it runs.
param([switch]$Inside)
New-Item -ItemType Directory C:\t -Force | Out-Null
function vhd($f,$size){ "create vdisk file=C:\t\$f.vhdx maximum=$size type=expandable","select vdisk file=C:\t\$f.vhdx","attach vdisk" }
(vhd d 400)+"create partition primary size=120","format fs=ntfs label=Throwaway quick","assign letter=V","create partition primary","format fs=ntfs label=Raw quick","assign letter=R"+(vhd q 100)+"create partition primary","format fs=ntfs label=Plugged quick","assign letter=Q","detach vdisk"+(vhd z 100)+"create partition primary","format fs=ntfs label=Other quick","assign letter=Q","detach vdisk" | Set-Content C:\t\dp.txt
diskpart /s C:\t\dp.txt | Select-String 'error|denied' 
if($Inside){ "create vdisk file=C:\t\p.vhdx maximum=20000 type=expandable","select vdisk file=C:\t\p.vhdx","attach vdisk" | Set-Content C:\t\dp2.txt; diskpart /s C:\t\dp2.txt | Out-Null
# One that Windows takes for built in. Only the file just made may be used for it.
$d=Get-PhysicalDisk | ? { $_.CanPool -and $_.BusType -eq 'File Backed Virtual' }
if($d){ New-StoragePool -FriendlyName P -StorageSubSystemFriendlyName '*' -PhysicalDisks $d | Out-Null; New-VirtualDisk -StoragePoolFriendlyName P -FriendlyName Inside -ResiliencySettingName Simple -ProvisioningType Thin -Size 2GB | Out-Null; $n=(Get-VirtualDisk Inside | Get-Disk); $n | Initialize-Disk -PartitionStyle GPT; $n | New-Partition -UseMaximumSize -DriveLetter W | Format-Volume -FileSystem NTFS -NewFileSystemLabel Inside | Out-Null } }
Get-Volume | ft | Out-String | Write-Host; exit 0
