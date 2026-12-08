$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$DesktopDir = $PSScriptRoot
$OutDir = Join-Path $RepoRoot "dist\AutoCropper"

Push-Location $DesktopDir
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "models") | Out-Null

Copy-Item (Join-Path $DesktopDir "target\release\AutoCropper.exe") (Join-Path $OutDir "AutoCropper.exe") -Force

$wv2 = Get-ChildItem -Path (Join-Path $DesktopDir "target\release\build") -Filter "WebView2Loader.dll" -Recurse |
    Where-Object { $_.FullName -like "*\x64\*" } | Select-Object -First 1
if ($wv2) {
    Copy-Item $wv2.FullName (Join-Path $OutDir "WebView2Loader.dll") -Force
}

$oriModel = Join-Path $RepoRoot "models\orientation_v2.onnx"
if (Test-Path $oriModel) {
    Copy-Item $oriModel (Join-Path $OutDir "models\orientation_v2.onnx") -Force
}

$obbModel = Join-Path $RepoRoot "models\photo_obb.onnx"
if (Test-Path $obbModel) {
    Copy-Item $obbModel (Join-Path $OutDir "models\photo_obb.onnx") -Force
}

$ortDll = python -c "import onnxruntime, os; print(os.path.join(os.path.dirname(onnxruntime.__file__), 'capi', 'onnxruntime.dll'))" 2>$null
if ($ortDll -and (Test-Path $ortDll.Trim())) {
    Copy-Item $ortDll.Trim() (Join-Path $OutDir "onnxruntime.dll") -Force
}

Write-Host "Build ready: $OutDir\AutoCropper.exe"
