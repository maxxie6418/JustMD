# Requires a fresh app/target/winlab directory. Run from PowerShell 7.
$ErrorActionPreference = 'Stop'
$env:PYTHONUTF8 = '1'
$PSNativeCommandUseErrorActionPreference = $true
$out = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\..\target\winlab")
if (Test-Path -LiteralPath $out) { throw "Keep existing measurements. Use a fresh winlab directory." }
New-Item -ItemType Directory -Path $out | Out-Null
$previous = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = "$out\cargo"
    python -m pip install --target "$out\python" -r "$PSScriptRoot\requirements.txt"
    python "$PSScriptRoot\..\samples.py" "$out\samples"
    foreach ($v in 'A','B') {
        $options = @()
        if ($v -eq 'B') { $options += '--optimized' }
        python "$PSScriptRoot\..\build.py" "$out\$v" @options
        Copy-Item "$out\cargo\release\justmd.exe" "$out\$v.exe"
    }
    & "$PSScriptRoot\build.ps1"
} finally {
    $env:CARGO_TARGET_DIR = $previous
}
