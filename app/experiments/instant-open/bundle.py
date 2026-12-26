"""Wrap the two local release binaries without installing file associations."""
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys

target, native, tauri, sample = map(Path, sys.argv[1:])
target.mkdir(parents=True, exist_ok=False)
icon = Path(__file__).resolve().parents[2] / 'src-tauri/icons/icon.icns'
for name, executable, identifier in [
    ('JustMD Native', native, 'app.justmd.nativereader'),
    ('JustMD Tauri', tauri, 'app.justmd.instantprobe'),
]:
    bundle = target / (name + '.app')
    contents = bundle / 'Contents'
    (contents / 'MacOS').mkdir(parents=True)
    (contents / 'Resources').mkdir()
    shutil.copy2(icon, contents / 'Resources/icon.icns')
    shutil.copy2(executable, contents / 'MacOS' / executable.name)
    info = dict(CFBundleExecutable=executable.name, CFBundleIdentifier=identifier,
                CFBundleName=name, CFBundleDisplayName=name, CFBundlePackageType='APPL',
                CFBundleVersion='1', CFBundleShortVersionString='0.1',
                NSHighResolutionCapable=True, CFBundleIconFile='icon.icns')
    (contents / 'Info.plist').write_bytes(plistlib.dumps(info))
    subprocess.run(['codesign', '--force', '--sign', '-', bundle], check=True)
    subprocess.run(['codesign', '--verify', '--strict', bundle], check=True)
shutil.copy2(sample, target / 'JustMD Probe.md')
