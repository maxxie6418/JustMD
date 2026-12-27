import { execFileSync } from "node:child_process";
import { copyFile, mkdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("../", import.meta.url));
const release = join(app, "..", "release");
const { version } = JSON.parse(await readFile(join(app, "package.json"), "utf8"));
const { productName } = JSON.parse(await readFile(join(app, "src-tauri/tauri.conf.json"), "utf8"));
const { target_directory } = JSON.parse(execFileSync("cargo", [
  "metadata", "--offline", "--no-deps", "--format-version", "1",
], { cwd: app, encoding: "utf8" }));
const bundle = join(target_directory, "release", "bundle");
const prefix = `${productName}_${version}_aarch64`;
const archive = join(bundle, "macos", `${productName}.app.tar.gz`);
execFileSync("lipo", ["-verify_arch", "arm64", join(bundle, "macos", `${productName}.app/Contents/MacOS/justmd`)]);
if (!(await readFile(archive + ".sig", "utf8")).trim()) throw new Error("Mac 更新包签名为空。");
await mkdir(release, { recursive: true });
await copyFile(join(bundle, "dmg", prefix + ".dmg"), join(release, prefix + ".dmg"));
await copyFile(archive, join(release, prefix + ".app.tar.gz"));
await copyFile(archive + ".sig", join(release, prefix + ".app.tar.gz.sig"));
