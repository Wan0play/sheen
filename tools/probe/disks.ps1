# Disks that exist only on this machine for as long as it runs.
New-Item -ItemType Directory C:\t -Force | Out-Null
"create vdisk file=C:\t\d.vhdx maximum=300 type=expandable","select vdisk file=C:\t\d.vhdx","attach vdisk","create partition primary size=120","format fs=ntfs label=Throwaway quick","assign letter=V","create partition primary","assign letter=R" | Set-Content C:\t\dp.txt
diskpart /s C:\t\dp.txt
subst S: C:\t
icacls V:\ /grant Everyone:F | Out-Null; icacls C:\t /grant Everyone:F /T | Out-Null
