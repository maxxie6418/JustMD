// Standalone fixture runner. No command-line paths or production profile access.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.argv.length !== 2) throw new Error("This rehearsal accepts no inputs.");
const app = fileURLToPath(new URL("../", import.meta.url));
const scratch = mkdtempSync(join(tmpdir(), "justmd-rehearsal-build-"));
const path = (...parts) => JSON.stringify(join(app, ...parts).replaceAll("\\", "/"));
try {
  // Reuse the locked dependency versions without installing a migration command
  // in the application or adding a binary to its workspace.
  copyFileSync(join(app, "Cargo.lock"), join(scratch, "Cargo.lock"));
  writeFileSync(join(scratch, "Cargo.toml"), [
    "[workspace]",
    "[package]",
    'name = "rehearse-migration"',
    'version = "0.0.0"',
    'edition = "2024"',
    "publish = false",
    "[[bin]]",
    'name = "rehearse-migration"',
    "path = " + path("scripts", "rehearse-migration.rs"),
    "[dependencies]",
    "justmd-native = { path = " + path("native") + " }",
    "justmd-core = { path = " + path("crates", "justmd-core") + " }",
    'serde = { version = "1", features = ["derive"] }',
    'serde_json = "1"',
    'blake3 = "1"',
    'tempfile = "3"',
  ].join("\n"));
  const run = spawnSync("cargo", ["run", "--offline", "--quiet", "--manifest-path",
    join(scratch, "Cargo.toml"), "--target-dir", join(scratch, "target")],
    { cwd: app, stdio: "inherit", windowsHide: true });
  if (run.error) throw run.error;
  process.exitCode = run.status ?? 1;
} finally {
  rmSync(scratch, { recursive: true, force: true, maxRetries: 3 });
}
