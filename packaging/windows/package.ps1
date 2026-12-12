<#
.SYNOPSIS
  Build and package pdf-translate for Windows.

.DESCRIPTION
  Produces, in $env:DIST (default: <repo>\dist):
    pdf-translate-<version>-windows-<arch>.msi            per-user or per-machine installer (WiX v5)
    pdf-translate-<version>-windows-<arch>-portable.zip   pdf-translate.exe + ort\ + portable.txt

  The exe links the C runtime statically (+crt-static), so neither artifact needs the
  Visual C++ redistributable. The ONNX Runtime and CUDA DLLs that
  tools\fetch-ort-windows.ps1 puts under ort\ are bundled into ort\ next to the exe —
  the app finds them there (prepare_runtime in src/llm.rs also searches the
  executable's folder). The vibe: cloud models need no runtime at all.

  Needs: Rust with the MSVC toolchain and target, PowerShell 5.1+, WiX v5
  (dotnet tool install --global wix --version 5.0.2) for the MSI, and the network
  the first time (to fetch the ONNX Runtime DLLs).

.EXAMPLE
  pwsh packaging\windows\package.ps1

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1 -SkipBuild
#>
param(
  [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64',
  [switch] $SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$HERE = $PSScriptRoot

# The version lives in one place: [package] version in the root Cargo.toml.
$Version = $null
$inPkg = $false
foreach ($line in Get-Content (Join-Path $Root 'Cargo.toml')) {
  if ($line -match '^\s*\[') { $inPkg = ($line.Trim() -eq '[package]'); continue }
  if ($inPkg -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
}
if (-not $Version) { throw 'could not read [package] version from Cargo.toml' }
# MSI ProductVersion is numeric (major.minor.build); pre-release tags are dropped there.
$MsiVersion = ($Version -split '-')[0]

$Target = switch ($Arch) { 'x64' { 'x86_64-pc-windows-msvc' } 'arm64' { 'aarch64-pc-windows-msvc' } }
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
$Work = Join-Path $TargetDir 'windows-package'
$Stage = Join-Path $Work 'root'
Remove-Item -Recurse -Force $Work -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Dist, $Stage | Out-Null

Write-Output "==> pdf-translate $Version for Windows $Arch ($Target)"

if (-not $SkipBuild) {
  # Static CRT, scoped to the target so host build scripts and proc-macros are unaffected.
  $flagVar = 'CARGO_TARGET_' + ($Target.ToUpper() -replace '-', '_') + '_RUSTFLAGS'
  [Environment]::SetEnvironmentVariable($flagVar, '-C target-feature=+crt-static', 'Process')
  & cargo build --release --locked --target $Target
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
}
$Exe = Join-Path $TargetDir "$Target\release\pdf-translate.exe"
if (-not (Test-Path $Exe)) { throw "exe not found: $Exe (use -SkipBuild only with an existing build)" }

# PE header check: machine (COFF header) must match -Arch, subsystem must be Windows GUI (2),
# so double-clicking never opens a console window next to the app.
function Get-PeHeader([string] $Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  $pe = [BitConverter]::ToInt32($bytes, 0x3C)
  return @{ Machine = [BitConverter]::ToUInt16($bytes, $pe + 4); Subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C) }
}
$Machine = switch ($Arch) { 'x64' { 0x8664 } 'arm64' { 0xAA64 } }
$h = Get-PeHeader $Exe
if ($h.Machine -ne $Machine) { throw "pdf-translate.exe is for machine 0x$('{0:X}' -f $h.Machine), expected 0x$('{0:X}' -f $Machine)" }
if ($h.Subsystem -ne 2) { throw "pdf-translate.exe is not a GUI-subsystem binary (subsystem $($h.Subsystem))" }

Copy-Item $Exe (Join-Path $Stage 'pdf-translate.exe')

# ---- ONNX Runtime DLLs into ort\ next to the exe ---------------------------------------------
$OrtLib = Get-ChildItem (Join-Path $Root 'ort') -Recurse -Filter 'onnxruntime.dll' -ErrorAction SilentlyContinue |
  Select-Object -First 1 | ForEach-Object { $_.DirectoryName }
if (-not $OrtLib) {
  Write-Output '==> ort\ not populated, running tools\fetch-ort-windows.ps1'
  & powershell -ExecutionPolicy Bypass -File (Join-Path $Root 'tools\fetch-ort-windows.ps1')
  if ($LASTEXITCODE -ne 0) { throw 'fetch-ort-windows.ps1 failed' }
  $OrtLib = Get-ChildItem (Join-Path $Root 'ort') -Recurse -Filter 'onnxruntime.dll' -ErrorAction SilentlyContinue |
    Select-Object -First 1 | ForEach-Object { $_.DirectoryName }
}
if (-not $OrtLib) { throw 'no onnxruntime.dll under ort\ after fetch' }
$OrtStage = Join-Path $Stage 'ort'
New-Item -ItemType Directory -Force -Path $OrtStage | Out-Null
$dlls = Get-ChildItem $OrtLib -Filter '*.dll'
foreach ($dll in $dlls) { Copy-Item $dll.FullName $OrtStage }
Write-Output "==> staged $($dlls.Count) runtime DLLs from $OrtLib"

# ---- WiX fragment for the ort\ DLLs (WiX has no wildcards) -----------------------------------
$OrtWxs = Join-Path $Work 'ort.wxs'
$frag = @"
<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Fragment>
    <ComponentGroup Id="OrtFiles" Directory="OrtFolder">
"@
foreach ($dll in $dlls) {
  $id = 'OrtDll_' + ($dll.BaseName -replace '[^A-Za-z0-9_]', '_')
  $frag += "      <Component Id=\"$id\" Guid=`"*`"><File Id=\"$id\" Source=`"$($dll.FullName)`" KeyPath=`"yes`" /></Component>`n"
}
$frag += @"
    </ComponentGroup>
  </Fragment>
</Wix>
"@
Set-Content -Path $OrtWxs -Value $frag -Encoding UTF8

# ---- portable zip ------------------------------------------------------------------------------
$PortableDir = Join-Path $Work "pdf-translate-$Version-windows-$Arch"
New-Item -ItemType Directory -Force -Path $PortableDir | Out-Null
Copy-Item (Join-Path $Stage 'pdf-translate.exe') $PortableDir
Copy-Item -Recurse (Join-Path $Stage 'ort') (Join-Path $PortableDir 'ort')
Copy-Item (Join-Path $HERE 'portable.txt') $PortableDir
$Zip = Join-Path $Dist "pdf-translate-$Version-windows-$Arch-portable.zip"
Remove-Item $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $PortableDir '*') -DestinationPath $Zip
Write-Output "==> wrote $Zip"

# ---- MSI via WiX v5 -----------------------------------------------------------------------------
$wixListed = (& dotnet tool list --global) -match '^wix\s'
if (-not $wixListed) {
  & dotnet tool install --global wix --version 5.0.2
  if ($LASTEXITCODE -ne 0) { throw 'dotnet tool install wix failed' }
  $env:PATH += ";$env:USERPROFILE\.dotnet\tools"
}
$Msi = Join-Path $Dist "pdf-translate-$Version-windows-$Arch.msi"
$Icon = Join-Path $Root 'assets\app-icon\pdf-translate.ico'
& wix build (Join-Path $HERE 'pdf-translate.wxs') -arch $Arch `
  -d Version=$MsiVersion -d ExePath=$Exe -d IconPath=$Icon -d OrtFragment=$OrtWxs `
  -o $Msi
if ($LASTEXITCODE -ne 0) { throw "wix build failed with exit code $LASTEXITCODE" }
Write-Output "==> wrote $Msi"

Write-Output '==> done'
Get-ChildItem $Dist | Where-Object Name -match "pdf-translate-$Version-windows-$Arch" | Format-Table Name, Length -AutoSize | Out-String
