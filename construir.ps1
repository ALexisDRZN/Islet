# .\construir.ps1 [cargo args]   Por defecto compila la versión final y la deja en .\Islet.exe
# Los paquetes de Rust se guardan en Dependencias\cargo, no en el perfil del usuario.
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Argumentos)
$env:CARGO_HOME = 'D:\Proyectos\Dependencias\cargo'
if ($Argumentos) { cargo @Argumentos; exit $LASTEXITCODE }
Push-Location $PSScriptRoot
try { cargo build --release -p islet; if ($LASTEXITCODE -eq 0) { Copy-Item target\release\islet.exe Islet.exe -Force; 'Listo: Islet.exe' } } finally { Pop-Location }
exit $LASTEXITCODE
