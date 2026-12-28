# Instala el paquete en este Windows, abre Kompas, hace una captura y lo desinstala.
# Uso, como administrador: tienda\probar.ps1 -Paquete Kompas.msix -Captura captura.png
# Es para la máquina de pruebas de GitHub: da por bueno un certificado hecho en el momento.
param([string]$Paquete = "Kompas.msix", [string]$Captura = "captura.png")
$ErrorActionPreference = "Stop"
$sdk = (Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1).DirectoryName
[xml]$datos = Get-Content "$PSScriptRoot\AppxManifest.xml"
$nombre = $datos.Package.Identity.Name

$firmado = Join-Path ([IO.Path]::GetTempPath()) "firmado.msix"
Copy-Item $Paquete $firmado -Force
$certificado = New-SelfSignedCertificate -Type Custom -Subject $datos.Package.Identity.Publisher -KeyUsage DigitalSignature `
    -CertStoreLocation Cert:\CurrentUser\My -TextExtension "2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}"
$publico = Join-Path ([IO.Path]::GetTempPath()) "prueba.cer"
Export-Certificate -Cert $certificado -FilePath $publico | Out-Null
Import-Certificate -FilePath $publico -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
& "$sdk\signtool.exe" sign /fd SHA256 /sha1 $certificado.Thumbprint $firmado
if ($LASTEXITCODE) { throw "No se ha podido firmar" }

Add-AppxPackage $firmado
$instalado = Get-AppxPackage $nombre
Write-Host "Instalado: $($instalado.PackageFullName)"
Start-Process "shell:AppsFolder\$($instalado.PackageFamilyName)!Kompas"
Start-Sleep 15
$proceso = Get-Process kompas -ErrorAction Ignore

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$pantalla = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$imagen = New-Object Drawing.Bitmap $pantalla.Width, $pantalla.Height
[Drawing.Graphics]::FromImage($imagen).CopyFromScreen(0, 0, 0, 0, $imagen.Size)
$imagen.Save((Join-Path (Get-Location) $Captura))

if (-not $proceso) { throw "Kompas se ha cerrado al abrirlo" }
Write-Host "Abierto: $($proceso.MainWindowTitle), $([int]($proceso.WorkingSet64 / 1MB)) MB"
$proceso.CloseMainWindow() | Out-Null
if (-not $proceso.WaitForExit(10000)) { throw "Kompas no se cierra" }
Write-Host "Cerrado con código $($proceso.ExitCode)"
Remove-AppxPackage $instalado.PackageFullName
