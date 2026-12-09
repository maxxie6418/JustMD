import { spawnSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("../", import.meta.url));
const project = join(app, "src-tauri", "gen", "android");
const cli = join(app, "node_modules", "@tauri-apps", "cli", "tauri.js");
const mode = process.argv[2] ?? "aarch64";
if (mode !== "aarch64" && mode !== "x86_64") {
  throw new Error("Android target must be aarch64 or x86_64.");
}
const buildEnvironment = { ...process.env, CARGO_PROFILE_DEV_DEBUG: "0" };
if (process.platform === "win32") {
  // Gradle can compile Kotlin from the workspace and the Cargo registry on different drives.
  buildEnvironment["ORG_GRADLE_PROJECT_kotlin.incremental"] = "false";
}

function tauri(args) {
  const result = spawnSync(process.execPath, [cli, ...args], {
    cwd: app,
    stdio: "inherit",
    env: buildEnvironment,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

if (!existsSync(join(project, "settings.gradle"))) {
  tauri(["android", "init", "--ci", "--skip-targets-install"]);
}
const icons = join(project, "justmd-icons");
tauri(["icon", join(app, "..", "docs", "brand", "justmd-logo.svg"), "--output", icons]);
cpSync(join(icons, "android"), join(project, "app", "src", "main", "res"), { recursive: true });
copyFileSync(
  join(app, "android", "MainActivity.kt"),
  join(project, "app", "src", "main", "java", "app", "justmd", "reader", "MainActivity.kt"),
);
tauri(["android", "build", "--ci", "--debug", "--apk", "--split-per-abi", "--target", mode]);

const root = join(project, "app", "build", "outputs", "apk");
const flavor = mode === "aarch64" ? "arm64" : "x86_64";
const candidates = readdirSync(root, { withFileTypes: true, recursive: true })
  .filter(entry => entry.isFile() && entry.name.endsWith(".apk") && entry.parentPath.split(/[\\/]/).includes(flavor))
  .filter(entry => entry.parentPath.split(/[\\/]/).includes("debug"));
if (candidates.length !== 1) throw new Error("Could not identify the Android APK for " + flavor + ".");

const { version } = JSON.parse(readFileSync(join(app, "src-tauri", "tauri.android.conf.json"), "utf8"));
const release = join(app, "..", "release");
mkdirSync(release, { recursive: true });
const abi = mode === "aarch64" ? "arm64-v8a" : "x86_64";
const output = join(release, "JustMD_" + version + "_" + abi + "-debug.apk");
copyFileSync(join(candidates[0].parentPath, candidates[0].name), output);
console.log(output);
