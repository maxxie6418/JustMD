import { createHash, randomUUID } from "node:crypto";
import { readFile, rename, rm, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { inflateRawSync } from "node:zlib";

const downloadRoot = "https://hyperos.mi.com/font-download/";

// These ranges address the deflate payloads of Xiaomi's Original Regular WOFF2 entries.
// The hashes pin the exact upstream font bytes bundled into the application.
const fonts = [
  {
    file: "misans-sc.woff2",
    archive: "MiSans.zip",
    start: 137872776,
    end: 142732658,
    sha256: "d704c1a932c0bd7e8a071d276cd81c0ed0c9fecfa26ac234f4bed0559fe1cb2d",
  },
  {
    file: "misans-latin.woff2",
    archive: "MiSans_Latin.zip",
    start: 1923329,
    end: 1984483,
    sha256: "fc17182f3f2b941cef6ca1317cb50d556532fdff46d8c540234543947b9fa0e5",
  },
];

const digest = (contents) => createHash("sha256").update(contents).digest("hex");

async function prepareFont(folder, font) {
  const destination = resolve(folder, font.file);
  const cached = await readFile(destination).catch((error) => {
    if (error.code !== "ENOENT") throw error;
  });
  if (cached && digest(cached) === font.sha256) return;

  const range = `${font.start}-${font.end}`;
  const response = await fetch(downloadRoot + font.archive, {
    headers: { Range: `bytes=${range}`, "Accept-Encoding": "identity" },
    signal: AbortSignal.timeout(45_000),
  });
  if (response.status !== 206 || !response.headers.get("content-range")?.startsWith(`bytes ${range}/`)) {
    await response.body?.cancel();
    throw new Error(`Xiaomi did not return the expected archive range for ${font.file} (HTTP ${response.status}).`);
  }
  const contents = inflateRawSync(Buffer.from(await response.arrayBuffer()), { maxOutputLength: 8 * 1024 * 1024 });
  if (digest(contents) !== font.sha256) throw new Error(`The Xiaomi archive no longer matches ${font.file}.`);

  const staged = resolve(folder, "../..", `.misans-${randomUUID()}.tmp`);
  try {
    await writeFile(staged, contents, { flag: "wx" });
    await rename(staged, destination);
  } finally {
    await rm(staged, { force: true });
  }
}

export async function prepareMiSans(folder) {
  await Promise.all(fonts.map((font) => prepareFont(folder, font)));
}
