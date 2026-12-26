#define UNICODE
#define NOMINMAX
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <d2d1.h>
#include <dwrite.h>
#include <shellapi.h>
#include <string>
#include <vector>
#include <windows.h>
#include <windowsx.h>
#include <wrl/client.h>
using Microsoft::WRL::ComPtr;
using namespace std;
extern "C" bool load_doc(const wchar_t *, size_t, bool,
                         void (*)(const char *, size_t, unsigned), void (*)());
static atomic<HWND> window;
static bool full;
void mark(const char *stage) {
  wchar_t path[1024];
  auto n = GetEnvironmentVariable(L"JUSTMD_TRACE", path, 1024);
  if (!n || n >= 1024)
    return;
  FILETIME t;
  GetSystemTimePreciseAsFileTime(&t);
  ULARGE_INTEGER u;
  u.LowPart = t.dwLowDateTime;
  u.HighPart = t.dwHighDateTime;
  if (auto f = _wfopen(path, L"ab")) {
    fprintf(f, "%s %llu\n", stage, u.QuadPart / 10 - 11644473600000000ULL);
    fclose(f);
  }
}
void check(HRESULT r) {
  if (FAILED(r))
    throw r;
}
struct Span {
  unsigned start, count, style;
};
struct Doc {
  wstring text;
  vector<Span> spans;
  vector<unsigned> starts{0};
  int extraRows = 0;
  int count() const { return int(starts.size()) - 1 + extraRows; }
} doc, pending;
void append(const char *s, size_t n, unsigned flags) {
  if (!n)
    return;
  auto &t = pending.text;
  unsigned a = unsigned(t.size());
  t.resize(a + n);
  int len = MultiByteToWideChar(CP_UTF8, 0, s, int(n), t.data() + a, int(n));
  t.resize(a + len);
  if (flags)
    pending.spans.push_back({a, unsigned(len), flags});
  for (unsigned i = a; i < t.size(); i++)
    if (t[i] == '\n')
      pending.starts.push_back(i + 1);
}
#ifdef WINLAB_C3
extern "C" unsigned start_lab(const wchar_t *, size_t,
                              void (*)(const char *, size_t, unsigned),
                              void (*)(), void (*)());
extern "C" size_t accept_lab();
extern "C" void lab_row(size_t, void (*)(const char *, size_t, unsigned));
bool indexing = false, jumpEnd = false, selectAll = false;
void indexReady() {
  if (auto w = window.load())
    PostMessage(w, WM_APP + 2, 0, 0);
}
#endif
// Keep a stable row/UTF-16 position even after an offscreen layout is evicted.
using Position = unsigned long long;
Position pos(int row, unsigned col = 0) { return (Position(row) << 32) | col; }
const Doc &rowSource(int &id) {
#ifdef WINLAB_C3
  if (size_t(id) + 1 >= doc.starts.size()) {
    pending = Doc{};
    lab_row(id, append);
    if (pending.starts.size() != 2)
      throw E_FAIL;
    id = 0;
    return pending;
  }
#endif
  return doc;
}
ComPtr<IDWriteFactory> dw;
ComPtr<IDWriteTextFormat> format;
ComPtr<ID2D1Factory> factory;
ComPtr<ID2D1HwndRenderTarget> target;
ComPtr<ID2D1SolidColorBrush> ink, shade;
struct Row {
  int id;
  unsigned len;
  float y, h;
  ComPtr<IDWriteTextLayout> layout;
};
vector<Row> rows;
float scale = 1, leftMargin, width, height, offset;
int first;
Position anchor, caret;
bool dragging, initial = true;
Row layout(int id) {
  for (auto &r : rows)
    if (r.id == id)
      return r;
  int local = id;
  auto &src = rowSource(local);
  auto a = src.starts[local], b = src.starts[local + 1] - 1;
  Row r{id, b - a, 0, 0, {}};
  check(dw->CreateTextLayout(src.text.data() + a, b - a, format.Get(), width,
                             1000000, &r.layout));
  auto it = lower_bound(
      src.spans.begin(), src.spans.end(), a,
      [](const Span &s, unsigned x) { return s.start + s.count <= x; });
  for (; it != src.spans.end() && it->start < b; it++) {
    unsigned start = max(a, it->start), f = it->style;
    DWRITE_TEXT_RANGE range{start - a, min(b, it->start + it->count) - start};
    if (f & 7)
      r.layout->SetFontSize((f & 7) == 1   ? 29.f
                            : (f & 7) == 2 ? 23.f
                                           : 18.f,
                            range);
    if (f & 15)
      r.layout->SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
    if (f & 16)
      r.layout->SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
    if (f & 32)
      r.layout->SetFontFamilyName(L"Consolas", range);
    if (f & 64)
      r.layout->SetFontStyle(DWRITE_FONT_STYLE_OBLIQUE, range);
    if (f & 128)
      r.layout->SetUnderline(TRUE, range);
  }
  DWRITE_TEXT_METRICS m;
  check(r.layout->GetMetrics(&m));
  r.h = m.height + 21;
  return r;
}
void arrange(HWND w) {
  if (!doc.count())
    return;
  first = clamp(first, 0, doc.count() - 1);
  while (offset < 0 && first > 0)
    offset += layout(--first).h;
  offset = max(0.f, offset);
  while (first + 1 < doc.count()) {
    auto h = layout(first).h;
    if (offset < h)
      break;
    offset -= h;
    first++;
  }
  float y = 40 - offset;
  vector<Row> next;
  for (int i = first; i < doc.count() && y < height + 440; i++) {
    auto r = layout(i);
    r.y = y;
    next.push_back(r);
    y += r.h;
  }
  if (y < height - 20) {
    float delta = height - 20 - y;
    while (first > 0 && offset < delta)
      offset += layout(--first).h;
    offset = max(0.f, offset - delta);
    next.clear();
    y = 40 - offset;
    for (int i = first; i < doc.count() && y < height + 440; i++) {
      auto r = layout(i);
      r.y = y;
      next.push_back(r);
      y += r.h;
    }
  }
  rows.swap(next);
  int visible = 0;
  for (auto &r : rows)
    if (r.y >= 0 && r.y + r.h <= height)
      visible++;
  SCROLLINFO si{sizeof(si),
                SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL,
                0,
                doc.count() - 1,
                unsigned(max(1, visible)),
                first};
  SetScrollInfo(w, SB_VERT, &si, TRUE);
}
void resize(HWND w) {
  RECT rc;
  GetClientRect(w, &rc);
  if (rc.right <= 0 || rc.bottom <= 0)
    return;
  scale = GetDpiForWindow(w) / 96.f;
  height = rc.bottom / scale;
  width = min(664.f, max(1.f, rc.right / scale - 64));
  leftMargin = (rc.right / scale - width) / 2;
  rows.clear();
  if (target) {
    target->SetDpi(scale * 96, scale * 96);
    target->Resize(D2D1::SizeU(rc.right, rc.bottom));
  }
  InvalidateRect(w, nullptr, FALSE);
}
void draw(HWND w) {
  if (!target) {
    RECT c;
    GetClientRect(w, &c);
    check(factory->CreateHwndRenderTarget(
        D2D1::RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                                     D2D1::PixelFormat(), 96 * scale,
                                     96 * scale),
        D2D1::HwndRenderTargetProperties(w, D2D1::SizeU(c.right, c.bottom)),
        &target));
    check(target->CreateSolidColorBrush(D2D1::ColorF(0x24272c), &ink));
    check(target->CreateSolidColorBrush(D2D1::ColorF(0xc8e4ff), &shade));
  }
  arrange(w);
  if (initial)
    mark("layout");
  target->BeginDraw();
  target->Clear(D2D1::ColorF(0xffffff));
  if (!doc.count()) {
    const wchar_t *msg = L"JustMD    /    Ctrl + O 打开 Markdown，或拖入文件";
    target->DrawText(msg, UINT32(wcslen(msg)), format.Get(),
                     D2D1::RectF(leftMargin, 60, leftMargin + width, height),
                     ink.Get());
  }
  for (auto &r : rows) {
    if (r.y >= height)
      break;
    Position a = pos(r.id), lo = max(a, min(anchor, caret)),
             hi = min(a + r.len, max(anchor, caret));
    if (hi > lo) {
      UINT32 n = 0;
      r.layout->HitTestTextRange(unsigned(lo - a), unsigned(hi - lo),
                                 leftMargin, r.y, nullptr, 0, &n);
      vector<DWRITE_HIT_TEST_METRICS> boxes(n);
      check(r.layout->HitTestTextRange(unsigned(lo - a), unsigned(hi - lo),
                                       leftMargin, r.y, boxes.data(), n, &n));
      for (auto &m : boxes)
        target->FillRectangle(
            D2D1::RectF(m.left, m.top, m.left + m.width, m.top + m.height),
            shade.Get());
    }
    target->DrawTextLayout(D2D1::Point2F(leftMargin, r.y), r.layout.Get(),
                           ink.Get(), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
  }
  auto hr = target->EndDraw();
  if (hr == D2DERR_RECREATE_TARGET) {
    ink.Reset();
    shade.Reset();
    target.Reset();
    InvalidateRect(w, nullptr, FALSE);
    return;
  }
  check(hr);
  if (initial) {
    mark("frame");
    initial = false;
  }
}
Position hit(int x, int y) {
  for (auto &r : rows)
    if (y / scale < r.y + r.h) {
      BOOL tail, inside;
      DWRITE_HIT_TEST_METRICS m{};
      r.layout->HitTestPoint(x / scale - leftMargin, y / scale - r.y, &tail,
                             &inside, &m);
      return pos(r.id, m.textPosition + (tail ? m.length : 0));
    }
  return rows.empty() ? 0 : pos(rows.back().id, rows.back().len);
}
void copyText(HWND w) {
  if (anchor == caret)
    return;
  Position lo = min(anchor, caret), hi = max(anchor, caret);
  wstring s;
  for (int i = int(lo >> 32); i < doc.count() && pos(i) < hi; ++i) {
    int local = i;
    auto &src = rowSource(local);
    unsigned begin = src.starts[local], len = src.starts[local + 1] - begin;
    unsigned left = unsigned(max(pos(i), lo) - pos(i)),
             right = unsigned(min(pos(i) + len, hi) - pos(i));
    if (right > left)
      s.append(src.text, begin + left, right - left);
  }
  size_t bytes = (s.size() + 1) * sizeof(wchar_t);
  auto mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
  if (!mem)
    return;
  auto ptr = GlobalLock(mem);
  if (!ptr) {
    GlobalFree(mem);
    return;
  }
  memcpy(ptr, s.c_str(), bytes);
  GlobalUnlock(mem);
  if (OpenClipboard(w)) {
    if (EmptyClipboard() && SetClipboardData(CF_UNICODETEXT, mem))
      mem = nullptr;
    CloseClipboard();
  }
  if (mem)
    GlobalFree(mem);
}
void changed() {
  if (auto w = window.load())
    PostMessage(w, WM_APP + 1, 0, 0);
}
void openDoc(HWND w, const wchar_t *path) {
  mark("request");
  pending = Doc{};
#ifdef WINLAB_C3
  auto status = start_lab(path, wcslen(path), append, changed, indexReady);
  if (!status) {
#else
  if (!load_doc(path, wcslen(path), full, append, changed)) {
#endif
    pending = Doc{};
    MessageBox(w, L"无法打开 Markdown 文件。", L"JustMD Lab", MB_OK);
    return;
  }
  if (!pending.text.empty() && pending.text.back() != '\n')
    append("\n", 1, 0);
  doc = move(pending);
  mark("response");
#ifdef WINLAB_C3
  jumpEnd = selectAll = false;
  indexing = status == 2;
  mark(indexing ? "segmented" : "fallback");
  if (!indexing)
    mark("ready");
#endif
  first = 0;
  offset = 0;
  anchor = caret = 0;
  rows.clear();
  initial = true;
  wstring title = wstring(path);
  title = title.substr(title.find_last_of(L"\\/") + 1);
#ifdef WINLAB_C3
  SetWindowText(w, (title + L" — JustMD C3").c_str());
#else
  SetWindowText(w,
                (title + (full ? L" — JustMD C2" : L" — JustMD C1")).c_str());
#endif
  InvalidateRect(w, nullptr, FALSE);
}
LRESULT CALLBACK proc(HWND w, UINT msg, WPARAM wp, LPARAM lp) {
  try {
    switch (msg) {
    case WM_SIZE:
      resize(w);
      return 0;
    case WM_DPICHANGED: {
      auto r = (RECT *)lp;
      SetWindowPos(w, nullptr, r->left, r->top, r->right - r->left,
                   r->bottom - r->top, SWP_NOZORDER);
      resize(w);
      return 0;
    }
    case WM_PAINT: {
      PAINTSTRUCT p;
      BeginPaint(w, &p);
      draw(w);
      EndPaint(w, &p);
      return 0;
    }
    case WM_MOUSEWHEEL:
      offset -= GET_WHEEL_DELTA_WPARAM(wp) * 96.f / WHEEL_DELTA;
      break;
    case WM_VSCROLL: {
      SCROLLINFO s{sizeof(s), SIF_TRACKPOS};
      GetScrollInfo(w, SB_VERT, &s);
      switch (LOWORD(wp)) {
      case SB_THUMBPOSITION:
      case SB_THUMBTRACK:
        first = s.nTrackPos;
        offset = 0;
        break;
      case SB_LINEUP:
        offset -= 32;
        break;
      case SB_LINEDOWN:
        offset += 32;
        break;
      case SB_PAGEUP:
        offset -= height * .9f;
        break;
      case SB_PAGEDOWN:
        offset += height * .9f;
        break;
      }
      break;
    }
    case WM_KEYDOWN:
#ifdef WINLAB_C3
      if (indexing && wp == VK_END) {
        jumpEnd = true;
        return 0;
      }
      if (wp == VK_HOME)
        jumpEnd = false;
#endif
      if (wp == VK_HOME) {
        first = 0;
        offset = 0;
      }
      if (wp == VK_END) {
        first = doc.count() - 1;
        offset = 0;
      }
      if (wp == VK_UP)
        offset -= 32;
      if (wp == VK_DOWN)
        offset += 32;
      if (wp == VK_NEXT)
        offset += height * .9f;
      if (wp == VK_PRIOR)
        offset -= height * .9f;
      if (GetKeyState(VK_CONTROL) < 0) {
        if (wp == 'A') {
          anchor = 0;
#ifdef WINLAB_C3
          if (indexing) {
            selectAll = true;
            return 0;
          }
#endif
          caret = pos(doc.count());
        }
        if (wp == 'C')
          copyText(w);
        if (wp == 'O') {
          wchar_t path[32768]{};
          OPENFILENAME of{sizeof(of)};
          of.hwndOwner = w;
          of.lpstrFile = path;
          of.nMaxFile = 32768;
          of.lpstrFilter = L"Markdown\0*.md;*.markdown\0";
          of.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
          if (GetOpenFileName(&of))
            openDoc(w, path);
        }
      }
      break;
    case WM_DROPFILES: {
      auto h = (HDROP)wp;
      wchar_t path[32768];
      if (DragQueryFile(h, 0, path, 32768))
        openDoc(w, path);
      DragFinish(h);
      return 0;
    }
    case WM_LBUTTONDOWN:
      dragging = true;
      SetCapture(w);
      anchor = caret = hit(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
      break;
    case WM_MOUSEMOVE:
      if (!dragging)
        return 0;
      caret = hit(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
      break;
    case WM_LBUTTONUP:
      dragging = false;
      ReleaseCapture();
      return 0;
    case WM_CAPTURECHANGED:
      dragging = false;
      return 0;
#ifdef WINLAB_C3
    case WM_APP + 2: {
      auto n = accept_lab();
      if (!n)
        return 0;
      doc.extraRows = max(0, int(n) - int(doc.starts.size()));
      indexing = false;
      if (jumpEnd) {
        first = doc.count() - 1;
        offset = 0;
      }
      if (selectAll) {
        anchor = 0;
        caret = pos(doc.count());
      }
      mark("ready");
      break;
    }
#endif
    case WM_APP + 1:
      SetWindowText(w, L"JustMD — 文件有变化，请重新打开");
      return 0;
    case WM_DESTROY:
      window = nullptr;
      PostQuitMessage(0);
      return 0;
    default:
      return DefWindowProc(w, msg, wp, lp);
    }
    InvalidateRect(w, nullptr, FALSE);
    return 0;
  } catch (HRESULT) {
    PostQuitMessage(2);
    return 0;
  }
}
int WINAPI wWinMain(HINSTANCE inst, HINSTANCE, LPWSTR, int) {
  mark("main");
  SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
  int argc;
  auto argv = CommandLineToArgvW(GetCommandLine(), &argc);
  full = wstring(argv[0]).ends_with(L"C2.exe") ||
         (argc > 2 && wstring(argv[2]) == L"--session");
  WNDCLASS wc{};
  wc.hInstance = inst;
  wc.lpszClassName = L"JustMDWinLab";
  wc.lpfnWndProc = proc;
  wc.hCursor = LoadCursor(nullptr, IDC_IBEAM);
  RegisterClass(&wc);
  try {
    check(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED,
                            factory.GetAddressOf()));
    check(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED,
                              __uuidof(IDWriteFactory),
                              (IUnknown **)dw.GetAddressOf()));
    check(dw->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_NORMAL,
                               DWRITE_FONT_STYLE_NORMAL,
                               DWRITE_FONT_STRETCH_NORMAL, 15, L"zh-CN",
                               &format));
    DWORD style = WS_OVERLAPPEDWINDOW | WS_VSCROLL;
    UINT dpi = GetDpiForSystem();
    RECT r{0, 0,
           MulDiv(1000, dpi, 96) + GetSystemMetricsForDpi(SM_CXVSCROLL, dpi),
           MulDiv(700, dpi, 96)};
    AdjustWindowRectExForDpi(&r, style, FALSE, 0, dpi);
    int dx = r.right - r.left, dy = r.bottom - r.top;
    HWND w = CreateWindow(wc.lpszClassName, L"JustMD Lab", style,
                          (GetSystemMetrics(SM_CXSCREEN) - dx) / 2,
                          (GetSystemMetrics(SM_CYSCREEN) - dy) / 2, dx, dy,
                          nullptr, nullptr, inst, nullptr);
    if (!w)
      return 1;
    window = w;
    DragAcceptFiles(w, TRUE);
    resize(w);
    mark("setup");
    if (argc > 1)
      openDoc(w, argv[1]);
    LocalFree(argv);
    ShowWindow(w, SW_SHOW);
    UpdateWindow(w);
    MSG msg{};
    while (GetMessage(&msg, nullptr, 0, 0) > 0) {
      TranslateMessage(&msg);
      DispatchMessage(&msg);
    }
    return int(msg.wParam);
  } catch (HRESULT) {
    return 2;
  }
}
