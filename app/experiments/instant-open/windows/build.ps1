param([switch]$TestSelection,[switch]$C3,[switch]$Staged)
$ErrorActionPreference="Stop"
$out=[IO.Path]::GetFullPath("$PSScriptRoot\..\..\..\target\winlab")
if($Staged -and !$C3){throw "Staged builds require -C3"}
$features=@()
if($C3){$features=@("--features","c3")}
cargo build @features --manifest-path "$PSScriptRoot\Cargo.toml" --release --offline --locked --target-dir "$out\native"
if($LASTEXITCODE){throw "Rust build failed"}
$vs=& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Push-Location $out
try {
    $source="Reader.cpp"
    $binary="C1.exe"
    $subsystem="windows"
    $define=""
    if($C3){$binary="C3.exe";$define="/DWINLAB_C3"}
    if($Staged){$binary="native\C3.exe"}
    if($TestSelection) {
        $source="test_selection.cpp"
        $binary="native\selection.exe"
        $subsystem="console"
    }
    & cmd.exe /d /c "call `"$vs\VC\Auxiliary\Build\vcvars64.bat`" && cl $define /nologo /utf-8 /std:c++20 /O2 /MD /EHsc `"$PSScriptRoot\$source`" native\release\win_reader.lib /Fe:$binary /link /subsystem:$subsystem user32.lib shell32.lib advapi32.lib userenv.lib ws2_32.lib bcrypt.lib ntdll.lib ole32.lib d2d1.lib dwrite.lib comdlg32.lib"
    if($LASTEXITCODE){throw "Native build failed"}
    if ($TestSelection) {
        if (!(Test-Path "$out\samples\probe-mixed.md")) { throw "Run exercise.py first" }
        & "$out\$binary" "$out\samples\probe-mixed.md"
        if ($LASTEXITCODE) { throw "Selection test failed" }
    } elseif (!$C3) {
        Copy-Item C1.exe C2.exe
    }
} finally { Pop-Location }
