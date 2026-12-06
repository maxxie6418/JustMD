import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { copyFile, mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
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
const portableName = `${productName}_${version}_x64-portable.exe`;
const buildDir = join(targetDir, "x86_64-pc-windows-msvc", "release");
const bundleDir = join(buildDir, "bundle", "nsis");
const includePortable = process.argv.includes("--portable");
const includeUpdater = process.argv.includes("--updater");

await mkdir(releaseDir, { recursive: true });
if (includePortable) {
  await collectArtifact(portableName, (destination) => copyFile(join(buildDir, `${productName}.exe`), destination));
} else {
  await collectArtifact(fileName, (destination) => copyFile(join(bundleDir, fileName), destination));
}

if (includeUpdater) {
  const signatureName = `${fileName}.sig`;
  const signature = (await readFile(join(bundleDir, signatureName), "utf8")).trim();
  if (!signature) throw new Error("安装包签名为空。");
  const { plugins: { updater } } = JSON.parse(await readFile(join(appDir, "src-tauri", "tauri.release.conf.json"), "utf8"));
  const url = new URL(`../../download/v${version}/${encodeURIComponent(fileName)}`, updater.endpoints[0]);
  const manifest = {
    version,
    portable_url: new URL(`../../download/v${version}/${encodeURIComponent(portableName)}`, updater.endpoints[0]).href,
    platforms: { "windows-x86_64": { signature, url: url.href } },
  };
  await collectArtifact(signatureName, (destination) => copyFile(join(bundleDir, signatureName), destination));
  await collectArtifact("latest.json", (destination) => writeFile(destination, `${JSON.stringify(manifest, null, 2)}\n`));
}

async function collectArtifact(name, write) {
  const destination = join(releaseDir, name);
  const temporaryFile = join(releaseDir, `.${name}.${randomUUID()}.tmp`);
  try {
    await write(temporaryFile);
    await rename(temporaryFile, destination);
  } finally {
    await rm(temporaryFile, { force: true });
  }
  console.log(`已归集 ${destination}`);
}
