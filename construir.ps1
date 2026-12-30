# .\construir.ps1 [cargo args]   Por defecto compila la versión final y la deja en .\Islet.exe
# Si existe Dependencias\cargo, los paquetes de Rust se guardan ahí y no en el perfil del usuario.
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Argumentos)
$paquetes = 'D:\Proyectos\Dependencias\cargo'
if (Test-Path $paquetes) { $env:CARGO_HOME = $paquetes }
if ($Argumentos) { cargo @Argumentos; exit $LASTEXITCODE }
Push-Location $PSScriptRoot
try { cargo build --release -p islet; if ($LASTEXITCODE -eq 0) { Copy-Item target\release\islet.exe Islet.exe -Force; 'Listo: Islet.exe' } } finally { Pop-Location }
exit $LASTEXITCODE
