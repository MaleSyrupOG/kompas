# Crea el paquete para la Microsoft Store.
# Uso: tienda\paquete.ps1 [-Exe target\release\kompas.exe] [-Salida Kompas.msix]
# Necesita el SDK de Windows. No hace falta firmarlo: lo firma Microsoft al publicarlo.
param([string]$Exe = "target\release\kompas.exe", [string]$Salida = "Kompas.msix")
$ErrorActionPreference = "Stop"
$raiz = Split-Path $PSScriptRoot
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
$sdk = $sdk.DirectoryName

$carpeta = Join-Path ([IO.Path]::GetTempPath()) "kompas-msix"
Remove-Item $carpeta -Recurse -Force -ErrorAction Ignore
New-Item $carpeta -ItemType Directory | Out-Null
Copy-Item $Exe "$carpeta\kompas.exe"
Copy-Item "$raiz\LICENCIAS-TERCEROS.txt", "$PSScriptRoot\AppxManifest.xml" $carpeta
Copy-Item "$PSScriptRoot\Assets" $carpeta -Recurse

# El índice que dice qué imagen toca en cada tamaño.
$config = "$carpeta.xml"
& "$sdk\makepri.exe" createconfig /cf $config /dq en-US /o | Out-Null
# Todo en un solo índice, en lugar de repartirlo en paquetes por tamaño e idioma.
[xml]$ajustes = Get-Content $config
$reparto = $ajustes.resources.SelectSingleNode("packaging")
if ($reparto) { $ajustes.resources.RemoveChild($reparto) | Out-Null; $ajustes.Save($config) }
& "$sdk\makepri.exe" new /pr $carpeta /cf $config /mn "$carpeta\AppxManifest.xml" /of "$carpeta\resources.pri" /o | Out-Null
if ($LASTEXITCODE) { throw "makepri ha fallado" }
& "$sdk\makeappx.exe" pack /d $carpeta /p $Salida /o
if ($LASTEXITCODE) { throw "makeappx ha fallado" }
