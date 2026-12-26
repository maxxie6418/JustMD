"""Build an isolated, timed macOS copy without changing the desktop project."""
from pathlib import Path
import argparse
import shutil
import subprocess


app = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("--trial", action="store_true", help="Build the manual trial without timing hooks")
args = parser.parse_args()
out = args.directory.resolve()
out.mkdir(parents=True, exist_ok=False)
(out / "docs").symlink_to(app.parent / "docs")
out = out / "app"
out.mkdir()
for name in ['src', 'src-tauri', 'crates', 'public', 'scripts']:
    shutil.copytree(app / name, out / name, ignore=shutil.ignore_patterns('gen', 'target'))
for name in ['Cargo.toml', 'Cargo.lock', 'package.json', 'index.html', 'vite.config.mjs', 'tsconfig.json']:
    shutil.copy(app / name, out)
(out / 'node_modules').symlink_to(app / 'node_modules')

def replace(file, old, new):
    path = out / file
    source = path.read_text()
    assert source.count(old) == 1, old
    path.write_text(source.replace(old, new))

replace('src-tauri/tauri.conf.json', 'app.justmd.desktop', 'app.justmd.instantprobe')
if args.trial:
    # Suppress intermediate UI only while resolving a startup file.
    replace('index.html', '<div id="welcome" class="welcome">',
            '<div id="welcome" class="welcome" hidden>')
    replace('src/main.ts', 'const openButton =', 'let starting = true;\nconst openButton =')
    replace('src/main.ts', 'requestAnimationFrame(() => { if (current === info)',
            'if (!starting) requestAnimationFrame(() => { if (current === info)')
    replace('src/main.ts', 'if (result) await activateDocument(result);\n}).then(() => {',
            """if (result) await activateDocument(result);
}).finally(() => {
  starting = false;
  if (!activeDocumentId()) element("welcome").hidden = false;
}).then(() => {""")
else:
    replace('src-tauri/src/main.rs', 'fn main() {', '''
#[tauri::command]
fn probe(stage: String) {
    eprintln!("PROBE {stage}");
}
fn main() {
    eprintln!("PROBE main");''')
    replace('src-tauri/src/main.rs', 'commands::document_core_status,', 'probe, commands::document_core_status,')
    replace('src-tauri/src/main.rs', '.setup(|_app| {', '.setup(|_app| { eprintln!("PROBE setup"); _app.show()?; _app.get_window("main").unwrap().set_focus()?;')
    replace('src/main.ts', 'const result = await openInitialDrop();', '''
  void invoke("probe", {stage: "request"});
  const result = await openInitialDrop();
  void invoke("probe", {stage: "response"});''')
    replace('src/main.ts', 'if (result) await activateDocument(result);', '''
  if (result?.document?.name === "probe-direct.md") {
    const style = document.createElement("style");
    style.textContent = "#document-sheet[data-entering] { animation: none !important }";
    document.head.append(style);
  }
  if (result) await activateDocument(result);
  const waitForLayout = () => {
    const heading = previewElement.querySelector("h1");
    if (heading?.textContent?.includes("JustMD Probe") && heading.getBoundingClientRect().height &&
        canvas.scrollHeight > canvas.clientHeight) {
      void invoke("probe", {stage: "layout"});
    } else setTimeout(waitForLayout, 5);
  };
  waitForLayout();
  setTimeout(() => {
    if (document.hidden) void invoke("probe", {stage: "hidden"});
  }, 800);
  const sheet = element("document-sheet");
  const ready = () => {
    const h = previewElement.querySelector("h1");
    if (!h?.textContent?.includes("JustMD Probe") || !h.getBoundingClientRect().height ||
        canvas.scrollHeight <= canvas.clientHeight || document.hidden) return requestAnimationFrame(ready);
    void invoke("probe", {stage: "frame"});
    Promise.all(sheet.getAnimations().map(a => a.finished)).then(() =>
      requestAnimationFrame(() => void invoke("probe", {stage: "settled"})));
  };
  requestAnimationFrame(() => requestAnimationFrame(ready));''')
subprocess.run(['npm','run','build:frontend'], cwd=out, check=True)
subprocess.run(['cargo','build','--release','--offline','--locked','-p','justmd',
                '--features','tauri/custom-protocol','--bin','justmd'], cwd=out, check=True)
