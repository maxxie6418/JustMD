// Validate the actual Unicode payload without replacing the user's clipboard.
#include <cassert>
#include <string>
#define UNICODE
#define NOMINMAX
#include <windows.h>
static std::wstring copied;
static BOOL openMock(HWND) { return TRUE; }
static BOOL okMock() { return TRUE; }
static HANDLE setMock(UINT type, HANDLE mem) {
  assert(type == CF_UNICODETEXT);
  copied.assign(static_cast<const wchar_t *>(GlobalLock(mem)));
  GlobalUnlock(mem);
  return nullptr; // leave ownership with the caller
}
#define OpenClipboard openMock
#define EmptyClipboard okMock
#define SetClipboardData setMock
#define CloseClipboard okMock
#include "Reader.cpp"

int wmain(int argc, wchar_t **argv) {
  assert(argc == 2);
  full = true;
  auto test = CreateWindow(L"STATIC", L"Lab", 0, 0, 0, 1, 1, HWND_MESSAGE,
                           nullptr, nullptr, nullptr);
  assert(test);
  openDoc(test, argv[1]);
  DestroyWindow(test);
  assert(doc.count() > 100);
  check(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED,
                            __uuidof(IDWriteFactory),
                            (IUnknown **)dw.GetAddressOf()));
  check(dw->CreateTextFormat(
      L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL,
      DWRITE_FONT_STRETCH_NORMAL, 15, L"zh-CN", &format));
  width = 664;
  leftMargin = 168;
  scale = 1;
  float y = 40;
  for (int i = 0; i < 4; ++i) {
    auto r = layout(i);
    r.y = y;
    y += r.h;
    rows.push_back(r);
  }
  anchor = hit(165, 45);
  caret = hit(825, int(rows[2].y + 5));
  copyText(nullptr);
  assert(copied == L"JustMD Probe\n视口测试 · 中文与 English "
                   L"🧭\n轻量阅读，强调文本、斜体与 inline code。");
  std::swap(anchor, caret);
  auto expected = copied;
  copied.clear();
  copyText(nullptr);
  assert(copied == expected);
  puts("PASS: mixed UTF-16 selection, both directions, mocked "
       "CF_UNICODETEXT");
#ifdef WINLAB_C3
  auto plain = std::wstring(argv[1]);
  plain.replace(plain.rfind(L"mixed.md"), 8, L"1m.md");
  auto host = CreateWindow(L"STATIC", L"Lab", 0, 0, 0, 1, 1, HWND_MESSAGE,
                           nullptr, nullptr, nullptr);
  assert(host);
  openDoc(host, plain.c_str());
  assert(indexing);
  int boundary = doc.count();
  for (int i = 0; i < 500 && indexing; i++) {
    Sleep(10);
    proc(host, WM_APP + 2, 0, 0);
  }
  assert(!indexing && doc.count() > boundary + 10);
  anchor = pos(boundary - 1, 1);
  caret = pos(boundary + 3, 4);
  copyText(nullptr);
  auto selected = copied;
  anchor = 0;
  caret = pos(doc.count());
  copyText(nullptr);
  auto all = copied;
  pending = Doc{};
  assert(load_doc(plain.c_str(), plain.size(), false, append, changed));
  assert(pending.text == all);
  auto from = pending.starts.at(boundary - 1) + 1;
  assert(selected ==
         all.substr(from, pending.starts.at(boundary + 3) + 4 - from));
  DestroyWindow(host);
  puts("PASS: C3 selection spanning prefix and indexed rows, full copy equals "
       "C2");
#endif
}
