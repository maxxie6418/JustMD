"""Build an isolated, timed desktop copy without changing the desktop project."""
from pathlib import Path
import argparse
import shutil
import os
import subprocess


app = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("--trial", action="store_true", help="Build the manual trial without timing hooks")
parser.add_argument("--optimized", action="store_true", help="Time the trial optimizations")
args = parser.parse_args()
out = args.directory.resolve()
out.mkdir(parents=True, exist_ok=False)
def link(src, dst):
    if os.name == "nt":
        subprocess.run(["cmd", "/d", "/c", "mklink", "/J", dst, src], check=True)
    else:
        dst.symlink_to(src)

link(app.parent / "docs", out / "docs")
out = out / "app"
out.mkdir()
for name in ['src', 'src-tauri', 'crates', 'public', 'scripts']:
    shutil.copytree(app / name, out / name, ignore=shutil.ignore_patterns('gen', 'target'))
for name in ['Cargo.toml', 'Cargo.lock', 'package.json', 'index.html', 'vite.config.mjs', 'tsconfig.json']:
    shutil.copy(app / name, out)
link(app / 'node_modules', out / 'node_modules')

def replace(file, old, new):
    path = out / file
    source = path.read_text(encoding="utf8")
    assert source.count(old) == 1, old
    path.write_text(source.replace(old, new), encoding="utf8")

replace('src-tauri/tauri.conf.json', 'app.justmd.desktop', 'app.justmd.instantprobe')
if args.trial or args.optimized:
    # The first chunk already came with the document. Don't wait for IntersectionObserver.
    replace('src/editor/preview/preview.ts',
            'this.canvas.scrollTop = 0;', 'this.canvas.scrollTop = 0;\n      if (layout?.chunks.length) await this.viewport?.ensure(0);')
    replace('src/styles/workbench.css',
            'from { opacity: .65; translate: 0 3px; }', 'from { opacity: .95; }')
    replace('src/styles/workbench.css', 'document-enter 165ms', 'document-enter 85ms')
    with (out / 'src/styles/workbench.css').open('a') as css:
        css.write('\n@media (prefers-reduced-motion: reduce) { #document-sheet[data-entering] { animation: none } }\n')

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
if not args.trial:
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
if args.optimized or args.trial:
    # Start IPC before binding the workbench, respecting the tab preference.
    replace('src/main.ts', 'type EditMode =', """let initialSelection = localStorage.getItem("justmd.documentOpenMode") === "tabs"
  ? undefined : openInitialDrop();
void initialSelection?.catch(() => {}); // runAction reports the error when awaited
type EditMode =""")
    replace('src/main.ts', 'const result = await openInitialDrop();',
            'const pending = initialSelection; initialSelection = undefined; const result = await (pending ?? openInitialDrop());')
    if not args.trial:
        replace('src/main.ts', '  void invoke("probe", {stage: "request"});', '')
        replace('src/main.ts', 'let initialSelection =', 'void invoke("probe", {stage: "request"});\nlet initialSelection =')
if os.name == "nt":
    variant = "fast" if args.optimized or args.trial else "base"
    replace("src-tauri/tauri.conf.json", "app.justmd.instantprobe", "app.justmd.winlab." + variant)
    if not args.trial:
        main = "src-tauri/src/main.rs"
        replace(main, 'eprintln!("PROBE {stage}");', """
    use std::io::Write;
    if let Some(path) = std::env::var_os("JUSTMD_TRACE") {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros();
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(path) {
            let _ = writeln!(f, "{stage} {now}");
        }
    }""")
        replace(main, 'eprintln!("PROBE main");', 'probe("main".into());')
        replace(main, 'eprintln!("PROBE setup"); _app.show()?; _app.get_window("main").unwrap().set_focus()?;', 'probe("setup".into());')
        replace("src/main.ts", "  waitForLayout();", "  if (result?.document?.name?.startsWith('probe-')) waitForLayout();")
        replace("src/main.ts", "  requestAnimationFrame(() => requestAnimationFrame(ready));",
                "  if (result?.document?.name?.startsWith('probe-')) requestAnimationFrame(() => requestAnimationFrame(ready));")
subprocess.run(['npm.cmd' if os.name == 'nt' else 'npm','run','build:frontend'], cwd=out, check=True)
subprocess.run(['cargo','build','--release','--offline','--locked','-p','justmd',
                '--features','tauri/custom-protocol','--bin','justmd'], cwd=out, check=True)
