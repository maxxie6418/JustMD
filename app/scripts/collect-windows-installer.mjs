import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { copyFile, mkdir, readFile, rename, rm } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const appDir = fileURLToPath(new URL("../", import.meta.url));
const releaseDir = fileURLToPath(new URL("../../release/", import.meta.url));
const { version } = JSON.parse(await readFile(join(appDir, "package.json"), "utf8"));
const { productName } = JSON.parse(await readFile(join(appDir, "src-tauri", "tauri.conf.json"), "utf8"));
const metadata = execFileSync("cargo", ["metadata", "--offline", "--no-deps", "--format-version", "1"], {
  cwd: appDir,
  encoding: "utf8",
});
const { target_directory: targetDir } = JSON.parse(metadata);

const fileName = `${productName}_${version}_x64-setup.exe`;
const source = join(targetDir, "x86_64-pc-windows-msvc", "release", "bundle", "nsis", fileName);
const destination = join(releaseDir, fileName);
const temporaryFile = join(releaseDir, `.${fileName}.${randomUUID()}.tmp`);

await mkdir(releaseDir, { recursive: true });
try {
  await copyFile(source, temporaryFile);
  await rename(temporaryFile, destination);
} finally {
  await rm(temporaryFile, { force: true });
}

console.log(`安装包已归集至 ${destination}`);
