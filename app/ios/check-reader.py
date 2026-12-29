"""Offline transport test. Playwright imitates WK messages, not an iOS device."""

from pathlib import Path
import os
from playwright.sync_api import expect, sync_playwright

reader = Path(__file__).resolve().parent / "build" / "reader"
with sync_playwright() as runtime:
    browser = runtime.chromium.launch(executable_path=os.getenv("CHROMIUM_PATH"))
    page = browser.new_page(viewport={"width": 390, "height": 844}, has_touch=True)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(5000)
    page.goto((reader / "reader.html").as_uri())
    page.evaluate("""() => {
        window.saved = new Map();
        window.released = [];
        window.nextFile = null;
        window.webkit = {messageHandlers: {justmd: {postMessage: async ({command, args}) => {
            switch (command) {
                case 'reading_positions': return [...saved.entries()];
                case 'receive_attachment': return window.nextFile;
                case 'store_reading_position': saved.set(args.key, args.position); return;
                case 'pick_attachment': return {
                    id: 'first', name: 'sample.md', format: 'markdown', session: 3, count: 2,
                    content: '<h1 id="start">Heading</h1><p>Query</p>' + '<p>body</p>'.repeat(120)
                };
                case 'attachment_chunk':
                    if (args.session !== 3 || args.index !== 1) throw Error('wrong chunk');
                    return '<h2 id="end">End</h2><p>Query</p><iframe src="about:blank"></iframe>';
                case 'release_attachment': released.push(args.session); return;
                default: throw Error('unexpected message '+command);
            }
        }}}};
    }""")
    page.evaluate((reader / "reader.js").read_text(encoding="utf8"))
    page.locator("#open-file").click()
    page.locator("#document h2").wait_for()
    assert page.evaluate("released.includes(3)")
    assert page.locator("#document iframe").count() == 0
    page.locator("#find").click()
    page.locator("#search").fill("Query")
    assert page.locator("#match-count").inner_text() == "1 / 2"
    page.locator("#match-next").click()
    assert page.locator("#match-count").inner_text() == "2 / 2"
    page.locator("#find").click()
    page.locator("#appearance").click()
    page.locator("#font-larger").click()
    page.locator('input[value="dark"]').check()
    assert page.locator("html").get_attribute("data-theme") == "dark"
    page.locator("#sheet button[aria-label]").first.click()
    page.locator("#outline").click()
    page.locator("#outline-list button").last.click()
    expect(page.locator("#progress-value")).to_have_text("100%")
    page.locator("#back").click()
    assert page.evaluate("saved.get('sample.md:first')?.ratio > .95")
    page.locator("#open-file").click()
    expect(page.locator("#progress-value")).to_have_text("100%")
    assert page.evaluate("released.length === 2 && document.querySelector('#reading-scroll').scrollTop > 0")
    page.evaluate("""() => {
        window.nextFile = {
            id:'second', name:'sample.md', format:'markdown', content:'<p>Different</p>'.repeat(70),
            session:0, count:1
        };
        window.dispatchEvent(new Event('attachment-opened'));
    }""")
    expect(page.locator("#document p").first).to_have_text("Different")
    assert page.locator("#reading-scroll").evaluate("e => e.scrollTop") == 0
    page.evaluate("""() => {
        window.nextFile = {
            id:'text', name:'sample.txt', format:'text', content:'<h1>Literal</h1>',
            session:0, count:1
        };
        window.dispatchEvent(new Event('attachment-opened'));
    }""")
    page.locator("#document[data-format=text]").wait_for()
    assert page.locator("#outline").is_hidden()
    assert page.locator("#document").text_content() == "<h1>Literal</h1>"
    page.reload()
    page.evaluate("""() => {
        window.justmdShared = true;
        window.webkit = {messageHandlers: {justmd: {postMessage: async ({command}) => {
            switch (command) {
                case 'reading_positions': return [];
                case 'receive_attachment': return {
                    id:'shared', name:'共享.md', format:'markdown', session:0, count:1,
                    content:'<p>共享<em>附件</em></p>'
                };
                case 'store_reading_position': return;
                default: throw Error('unexpected share command '+command);
            }
        }}}};
    }""")
    page.evaluate((reader / "reader.js").read_text(encoding="utf8"))
    expect(page.locator("#document p")).to_have_text("共享附件")
    assert page.locator("#back").is_hidden() and page.locator("#open-file").is_hidden()
    page.locator("#find").click()
    page.locator("#search").fill("共享附件")
    expect(page.locator("#match-count")).to_have_text("1 / 1")
    assert not errors, errors
    print("iOS reader and share transport mocks passed (Chromium, 390 x 844)")
    browser.close()
