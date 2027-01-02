# An ordinary person without administrator rights, and a disk that counts as built in.
param($As='user')
. "$PSScriptRoot\use.ps1" -As $As
say ([D]::Facts('W')); press 'inside' 'W'
