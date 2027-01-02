# Disks that exist only on this machine for as long as it runs.
New-Item -ItemType Directory C:\t -Force | Out-Null
"create vdisk file=C:\t\d.vhdx maximum=300 type=expandable","select vdisk file=C:\t\d.vhdx","attach vdisk","create partition primary size=120","format fs=ntfs label=Throwaway quick","assign letter=V","create partition primary","assign letter=R","create vdisk file=C:\t\p.vhdx maximum=20000 type=expandable","select vdisk file=C:\t\p.vhdx","attach vdisk" | Set-Content C:\t\dp.txt
diskpart /s C:\t\dp.txt
icacls V:\ /grant Everyone:F | Out-Null; icacls C:\t /grant Everyone:F /T | Out-Null
# One that Windows takes for built in.
$d=Get-PhysicalDisk | ? CanPool; $d | % { Write-Host "can pool: $($_.FriendlyName) $($_.Size)" }
if($d){ New-StoragePool -FriendlyName P -StorageSubSystemFriendlyName '*' -PhysicalDisks $d | Out-Null; New-VirtualDisk -StoragePoolFriendlyName P -FriendlyName Inside -ResiliencySettingName Simple -ProvisioningType Thin -Size 2GB | Out-Null; $n=(Get-VirtualDisk Inside | Get-Disk); $n | Initialize-Disk -PartitionStyle GPT; $n | New-Partition -UseMaximumSize -DriveLetter W | Format-Volume -FileSystem NTFS -NewFileSystemLabel Inside | Out-Null; icacls W:\ /grant Everyone:F | Out-Null }
Get-Volume | ft | Out-String | Write-Host
