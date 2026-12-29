// Run after npm run build:android-frontend. Uses the compiled mobile web
// shell with an in-memory native bridge, no device permissions or real files.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.JUSTMD_TEST_BROWSER || undefined,
});
try {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/*", async route => {
    const url = new URL(route.request().url());
    if (url.origin !== "http://reader.test") return route.abort();
    const path = url.pathname === "/" ? "/index.html" : url.pathname;
    if (!/^\/(index\.html|assets\/[-\w]+\.(js|css))$/.test(path)) return route.abort();
    const type = path.endsWith("js") ? "application/javascript" : path.endsWith("css") ? "text/css" : "text/html";
    await route.fulfill({ body: await readFile(new URL("../dist-android" + path, import.meta.url)), contentType: type + ";charset=utf-8" });
  });
  await page.addInitScript(() => {
    const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
    window.released = [];
    window.positions = {};
    let picker = 0;
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      async invoke(cmd, args = {}) {
        if (cmd === "reading_positions") return [];
        if (cmd === "plugin:event|listen") return 1;
        if (cmd === "receive_attachment") return null;
        if (cmd === "store_reading_position") {
          window.positions[args.key] = args.position;
          return;
        }
        if (cmd === "release_attachment") {
          window.released.push(args.session);
          return;
        }
        if (cmd === "pick_attachment") {
          const session = ++picker;
          if (session === 2) return {
            session, name: "纯文本.txt", format: "text", count: 2, id: "b",
            content: "篇".repeat(4095) + "🌊",
          };
          if (session === 5) return {
            session, name: "高频查找.txt", format: "text", count: 2, id: "many",
            content: "中".repeat(32767) + "🌊",
          };
          return {
            session, name: "记录.md", format: "markdown", count: 3, id: session === 1 ? "old" : "new",
            content: '<h1 id="s">记录</h1><a href="#end">尾章</a><script>throw new Error("unsafe")</script>',
          };
        }
        if (cmd === "attachment_chunk") {
          if (args.session === 1) { await wait(800); return "<p>过期正文</p>"; }
          if (args.session === 2) return "海岸\n结束";
          if (args.session === 5) return "观测" + "q".repeat(200000) + "(a?+*)";
          return args.index === 1 ? "<p>观测<em>点</em>一</p>".repeat(100) :
            '<h2 id="end">最终位置</h2><table><tr><td>结果</td></tr></table>';
        }
        throw new Error("Unexpected command " + cmd);
      },
    };
  });
  await page.goto("http://reader.test/");
  const open = () => page.locator("#open-file").click();
  const back = () => page.locator("#back").click();
  const ready = () => page.locator('#document:not([aria-busy])').waitFor();
  const count = expected => page.waitForFunction(value =>
    document.getElementById("match-count").textContent === value, expected);
  const search = async (query, expected) => {
    await page.fill("#search", query);
    await count(expected);
  };
  const selected = () => page.evaluate(() => [...CSS.highlights.get("justmd-current")][0].cloneContents().textContent);
  await open();
  await page.locator("#document h1").waitFor();
  await back();
  await open();
  await ready();
  assert.equal(await page.locator("#document").textContent(), "篇".repeat(4095) + "🌊海岸\n结束");
  await back();
  await open();
  await ready();
  await page.waitForFunction(() => window.released.includes(3));
  assert.equal(await page.locator("#document script").count(), 0);
  assert.equal(await page.locator(".table-scroll table").count(), 1);
  await page.locator("#find").click();
  await search("观测点一", "1 / 100");
  assert.equal(await selected(), "观测点一");
  await search("一观测", "无结果");
  await page.locator("#search").press("Escape");
  await page.locator("#outline").click();
  await page.locator("#outline-list button").last().click();
  await page.waitForFunction(() => document.querySelector("#progress-value").textContent === "100%");
  await back();
  await open();
  await ready();
  await page.waitForFunction(() => document.querySelector("#reading-scroll").scrollTop > 0);
  await page.waitForTimeout(850);
  assert(!((await page.locator("#document").textContent()).includes("过期正文")));
  await back();
  await open();
  await ready();
  await page.locator("#find").click();
  await search("中🌊观测", "1 / 1");
  assert.equal(await selected(), "中🌊观测");
  await search("QQQ", "1 / 66666");
  await search("q", "1 / 200000");
  assert(await page.evaluate(() => CSS.highlights.get("justmd-matches").size <= 256));
  await page.locator("#match-prev").click();
  await count("200000 / 200000");
  assert.equal(await selected(), "q");
  await page.locator("#match-next").click();
  await count("1 / 200000");
  await search("(a?+*)", "1 / 1");
  assert.equal(await selected(), "(a?+*)");
  await page.evaluate(() => {
    const input = document.getElementById("search");
    for (const word of ["q", "🌊"]) {
      input.value = word;
      input.dispatchEvent(new Event("input"));
    }
  });
  await page.waitForFunction(() => [...CSS.highlights.get("justmd-current")][0]?.toString() === "🌊");
  await back();
  assert.equal(await page.evaluate(() => CSS.highlights.get("justmd-matches").size), 0);
  assert.deepEqual(await page.evaluate(() => window.released), [1, 2, 3, 4, 5]);
  assert.deepEqual(errors, []);
  console.log("Shared mobile shell passed: split TXT, Markdown, 200000 hits, cancellation, outline, resume and release");
} finally {
  await browser.close();
}
