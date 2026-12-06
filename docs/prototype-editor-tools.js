/* Offline editor interactions for ui_design.html. */
const prototypeCodePlaceholder = '// 在这里输入代码';

function makePrototypeCodeBlock(source = prototypeCodePlaceholder) {
  let fenceLength = 3;
  for (const match of source.matchAll(/\x60+/g)) fenceLength = Math.max(fenceLength, match[0].length + 1);
  const fence = String.fromCharCode(96).repeat(fenceLength);
  return fence + 'js\n' + source + '\n' + fence;
}

const prototypeBlockFormats = { h1: '# ', h2: '## ', h3: '### ', quote: '> ', list: '- ', task: '- [ ] ' };

function formatPrototypeBlock(line, style) {
  const prefix = /^(\uFEFF?[\t ]*)(?:(#{1,6})[\t ]+|>[\t ]?|(?:[-*+]|\d+[.)])[\t ]+(?:\[([ xX])\][\t ]+)?)?/.exec(line);
  const marker = style === 'task' && prefix[3] && prefix[3] !== ' ' ? '- [x] ' : prototypeBlockFormats[style];
  return { text: prefix[1] + marker + line.slice(prefix[0].length), shift: prefix[1].length + marker.length - prefix[0].length };
}

const prototypeCodeGrammars = [
  {
    languages: ['js', 'javascript', 'jsx', 'ts', 'typescript', 'tsx', 'rust', 'rs', 'c', 'cpp', 'java', 'go'],
    comment: '//[^\\n]*|/\\*[\\s\\S]*?\\*/',
    words: 'as async await bool break case catch class const continue default else enum export extends false fn for from func function if impl import in interface let match mod mut new null number of package pub return self static str string struct super switch this throw trait true try type undefined use var void while yield'
  },
  {
    languages: ['py', 'python', 'bash', 'sh', 'shell', 'ps1', 'powershell', 'yaml', 'yml'],
    comment: '#[^\\n]*',
    words: 'and as async await break case class def do done elif else except export false fi finally for from if import in is lambda let match None null or raise return then true True False try while with yield'
  },
  { languages: ['json', 'jsonc'], comment: '//[^\\n]*|/\\*[\\s\\S]*?\\*/', words: 'true false null' },
  { languages: ['html', 'xml', 'markdown', 'md'], comment: '<!--[\\s\\S]*?-->', words: '' }
];

function highlightPrototypeCode(source, language, escape) {
  const grammar = prototypeCodeGrammars.find(entry => entry.languages.includes(language.toLowerCase()));
  if (!grammar) return escape(source);
  const strings = "\"(?:\\\\.|[^\"\\\\\\r\\n])*\"|'(?:\\\\.|[^'\\\\\\r\\n])*'|\x60(?:\\\\.|[^\x60\\\\])*\x60";
  const words = grammar.words ? '|(?<keyword>\\b(?:' + grammar.words.replaceAll(' ', '|') + ')\\b)' : '';
  const pattern = new RegExp('(?<comment>' + grammar.comment + ')|(?<string>' + strings +
    ')|(?<number>\\b(?:0[xX][\\da-fA-F]+|\\d+(?:\\.\\d+)?)\\b)' + words, 'g');
  let start = 0;
  const html = [];
  for (const match of source.matchAll(pattern)) {
    const token = Object.keys(match.groups).find(group => match.groups[group] !== undefined);
    html.push(escape(source.slice(start, match.index)), '<span class="prototype-syntax-' + token + '">', escape(match[0]), '</span>');
    start = match.index + match[0].length;
  }
  html.push(escape(source.slice(start)));
  return html.join('');
}


const prototypeImageTypes = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/bmp', 'image/avif'];
const prototypeImagePattern = /!\[((?:\\.|[^\]\\])*)\]\((\.\/[^\s()]+)\)/;

function prototypeImageMarkdown(alt, path) {
  return '![' + alt.replace(/[\\[\]]/g, '\\$&') + '](' + path + ')';
}

function readPrototypeImage(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

function prototypeImageReference(name) {
  return './' + encodeURIComponent(name).replace(/[()]/g, char => '%' + char.charCodeAt(0).toString(16));
}

function prototypeTableParts(line, obsidian) {
  if (!obsidian) return line.split('|');
  const parts = [];
  let start = 0;
  for (const match of line.matchAll(/!?\[\[(?:\\.|[^\]\\\r\n])+\]\]|\\.|[|]/g)) {
    if (match[0] !== '|') continue;
    parts.push(line.slice(start, match.index));
    start = match.index + 1;
  }
  parts.push(line.slice(start));
  return parts;
}

function prototypeQuoteLine(line) {
  return /^( {0,3}(?:>[\t ]?)+)(.*)$/.exec(line);
}

function renderPrototypeQuote(lines, index, inline, attributes) {
  let depth = 0;
  let last = index;
  const html = [];
  for (let current = index; current < lines.length; current++) {
    const match = prototypeQuoteLine(lines[current]);
    if (!match) break;
    last = current;
    const level = match[1].split('>').length - 1;
    while (level < depth) { html.push('</blockquote>'); depth--; }
    while (level > depth) { html.push('<blockquote class="prototype-md-quote">'); depth++; }
    if (match[2].trim()) html.push('<p' + attributes(current) + '>' + inline(match[2], current, match[1].length) + '</p>');
  }
  html.push('</blockquote>'.repeat(depth));
  return { html: html.join(''), last };
}

function renderPrototypeMarkdown(markdown, editable, escape, lineOffset = 0, images, obsidian, fragment = Boolean(obsidian?.fragment), depth = 0) {
  const lines = markdown.split(/\r\n|\n|\r/);
  const firstLine = !lineOffset && !fragment ? prototypeFrontmatter(markdown)?.nextLine ?? 0 : 0;
  const tick = String.fromCharCode(96);
  const fenceStart = /^ {0,3}([\x60]{3,}|~{3,})(.*)$/;
  const pattern = new RegExp(prototypeImagePattern.source + '|' + tick + '[^' + tick + ']+' + tick +
    '|' + prototypeInlineMath.source + '|' + prototypeFootnoteReference.source + '|' + prototypeReferenceLink.source +
    '|\\*\\*[^*]+\\*\\*|~~[^~]+~~|\\*[^*]+\\*' +
    (obsidian ? '|' + prototypeObsidianInlinePattern.source : ''), obsidian ? 'gu' : 'g');
  const inline = (text, row, column = 0, nesting = 0) => {
    let html = '';
    let end = 0;
    for (const match of text.matchAll(pattern)) {
      const [piece, alt, path] = match;
      html += escape(text.slice(end, match.index));
      end = match.index + piece.length;
      if (path) {
        const src = images?.get(path);
        html += src ? '<img class="prototype-md-image" src="' + escape(src) +
          '" alt="' + escape(alt.replace(/\\([\\[\]])/g, '$1')) +
          '" data-md-image="' + escape(path) + '" contenteditable="false">' : escape(piece);
      } else if (piece.startsWith('$')) {
        const range = editable && !fragment && row !== undefined ? [lineOffset + row, column + match.index, piece.length] : null;
        html += renderPrototypeMath(piece.slice(1, -1), piece, false, range, escape);
      } else if (piece.startsWith('[^')) {
        html += '<span data-footnote-source="' + escape(piece) + '">' + escape(piece) + '</span>';
      } else {
        const nested = value => nesting < 6 ? inline(value, undefined, 0, nesting + 1) : escape(value);
        const reference = prototypeReferenceParts.exec(piece);
        if (reference) {
          const key = prototypeReferenceKey(reference[2] || reference[1]);
          html += '<span data-reference-label="' + escape(key) + '" data-reference-source="' + escape(piece) + '">' +
            nested(prototypeReferenceUnescape(reference[1])) + '</span>';
          continue;
        }
        const extension = obsidian ? renderPrototypeObsidianInline(piece, nested, escape, obsidian, images) : null;
        if (extension !== null) {
          html += extension;
          continue;
        }
        if (piece.startsWith('![')) {
          html += escape(piece);
          continue;
        }
        const [tag, size] = piece.startsWith('**') ? ['strong', 2] : piece.startsWith('~~')
          ? ['s', 2] : piece.startsWith(tick) ? ['code', 1] : ['em', 1];
        const value = piece.slice(size, -size);
        const formatted = tag === 'code' || nesting >= 6
          ? escape(value) : inline(value, row, column + match.index + size, nesting + 1);
        html += '<' + tag + '>' + formatted + '</' + tag + '>';
      }
    }
    return html + escape(text.slice(end));
  };
  const cells = (line, tag, index) => {
    const parts = prototypeTableParts(line, obsidian);
    const first = parts[0].trim() ? 0 : 1;
    const end = parts.at(-1).trim() ? parts.length : parts.length - 1;
    return parts.slice(first, end).map((cell, offset) => '<' + tag +
      (fragment ? '' : ' data-md-line="' + (lineOffset + index) + '" data-md-cell="' + (first + offset) + '" ') + editable +
      '>' + inline(cell.trim(), index, parts.slice(0, first + offset).reduce((sum, part) => sum + part.length + 1, 0) +
        cell.length - cell.trimStart().length) + '</' + tag + '>').join('');
  };
  const attributes = row => fragment ? '' : ' data-md-line="' + (lineOffset + row) + '" ' + editable;
  const html = [];
  let heading = 0;
  for (let i = firstLine; i < lines.length; i++) {
    const line = lines[i].replace(/^\uFEFF/, '');
    if (!line.trim()) continue;
    const attr = attributes(i);
    const title = /^( {0,3}(#{1,6})[\t ]+)(.*)$/.exec(line);
    const list = /^([-*]|\d+\.)(?:\s+\[([ xX])\])?\s+(.*)$/.exec(line);
    const opening = fenceStart.exec(line);
    const extension = !opening && (renderPrototypeCallout(lines, i, inline, escape, images, obsidian, depth) ||
      (obsidian && renderPrototypeObsidianBlock(lines, i, inline, escape, images, obsidian)));
    const formula = !opening && !extension && renderPrototypeDisplayMath(lines, i, editable && !fragment, lineOffset, escape);
    const footnote = !fragment && !opening && !extension && !formula && prototypeReadFootnote(lines, i);
    const reference = !fragment && !opening && !extension && !formula && !footnote && prototypeReadReference(lines, i);
    if (extension) {
      i = extension.last;
      html.push(extension.html);
    } else if (opening) {
      const language = opening[2].trim().split(/\s+/, 1)[0] || 'text';
      const close = new RegExp('^ {0,3}' + (opening[1][0] === '~' ? '~' : '\\x60') + '{' + opening[1].length + ',}\\s*$');
      const first = i + 1;
      const content = [];
      while (++i < lines.length && !close.test(lines[i])) content.push(lines[i]);
      const codeAttributes = content.length && !fragment ? ' data-md-line="' + (first + lineOffset) +
        '" data-md-end="' + (i - 1 + lineOffset) + '" ' + editable : '';
      html.push('<div class="doc-figure prototype-md-code"><span>' + escape(language) + '</span><pre data-code-language="' +
        escape(language) + '"' + codeAttributes + '>' + highlightPrototypeCode(content.join('\n'), language, escape) + '</pre></div>');
    } else if (formula) {
      html.push(formula.html);
      i = formula.last;
    } else if (footnote) {
      const content = renderPrototypeMarkdown(footnote.body, '', escape, 0, images, obsidian, true, depth);
      html.push('<template data-footnote-definition="' + escape(footnote.label) + '">' + content + '</template>');
      i = footnote.last;
    } else if (reference) {
      html.push('<template data-reference-definition="' + escape(reference.key) + '" data-reference-href="' +
        escape(reference.href) + '" data-reference-title="' + escape(reference.title) + '"></template>');
      i = reference.last;
    } else if (!fragment && /^ {0,3}\[toc\][\t ]*$/i.test(line)) {
      html.push('<nav class="prototype-toc" aria-label="文内目录"></nav>');
    } else if (line.trim().startsWith('|') && /^\s*\|[\s|:-]+\|\s*$/.test(lines[i + 1] ?? '')) {
      const header = cells(line, 'th', i);
      const rows = [];
      i += 2;
      while (i < lines.length && lines[i].trim().startsWith('|')) {
        rows.push('<tr>' + cells(lines[i], 'td', i) + '</tr>');
        i++;
      }
      i--;
      html.push('<table class="prototype-md-table"><thead><tr>' + header + '</tr></thead><tbody>' + rows.join('') + '</tbody></table>');
    } else if (title) {
      const tag = 'h' + title[2].length;
      const id = fragment ? '' : ' id="h-local-' + (lineOffset ? lineOffset + '-' : '') + heading++ + '"';
      html.push('<' + tag + id + attr + '>' + inline(title[3], i, title[1].length) + '</' + tag + '>');
    } else if (list) {
      const marker = list[2] === undefined ? '<span aria-hidden="true">' + (/^\d/.test(list[1]) ? list[1] : '•') + '</span>'
        : '<input aria-label="待办事项" type="checkbox" data-md-task="' + (lineOffset + i) + '" ' +
          (editable ? '' : 'disabled ') + (list[2] !== ' ' ? 'checked' : '') + '>';
      html.push('<div class="prototype-md-list">' + marker + '<span' + attr + '>' +
        inline(list[3], i, line.length - list[3].length) + '</span></div>');
    } else if (prototypeQuoteLine(line)) {
      const quote = renderPrototypeQuote(lines, i, inline, attributes);
      i = quote.last;
      html.push(quote.html);
    } else if (/^\s*(?:-{3,}|\*{3,})\s*$/.test(line)) {
      html.push('<hr>');
    } else {
      const hidden = obsidian && /^\^[a-zA-Z0-9-]+$/.test(line.trim()) ? ' hidden' : '';
      html.push('<p' + attr + hidden + '>' + inline(line, i) + '</p>');
    }
  }
  return html.join('');
}

async function copyPrototypeText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const focus = document.activeElement;
    const selection = window.getSelection();
    const inputSelection = (focus instanceof HTMLTextAreaElement || focus instanceof HTMLInputElement) && focus.selectionStart !== null
      ? [focus.selectionStart, focus.selectionEnd, focus.selectionDirection] : null;
    const previous = selection?.rangeCount ? selection.getRangeAt(0).cloneRange() : null;
    const field = document.createElement('textarea');
    field.value = text;
    field.readOnly = true;
    field.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;opacity:0';
    document.body.append(field);
    try {
      field.select();
      return document.execCommand('copy');
    } catch {
      return false;
    } finally {
      field.remove();
      focus?.focus({ preventScroll: true });
      if (inputSelection && focus.isConnected) focus.setSelectionRange(...inputSelection);
      else if (previous?.startContainer.isConnected && previous.endContainer.isConnected) {
        selection.removeAllRanges();
        selection.addRange(previous);
      }
    }
  }
}

function createPrototypeEditorTools(app, ui, getDocument) {
  const byId = id => document.getElementById(id);
  const findBar = byId('document-find');
  const query = byId('document-find-input');
  const counter = byId('document-find-count');
  const previous = byId('document-find-prev');
  const next = byId('document-find-next');
  const findEntry = byId('act-find-document');
  const findTrigger = byId('btn-document-find');
  const editorMenu = byId('selection-style-menu');
  const insertMenu = byId('insert-menu');
  const imagePicker = byId('prototype-image-picker');
  const emojiPicker = byId('emoji-picker');
  const markerLayer = byId('source-find-marker');
  const roundedLayer = byId('rounded-text-selection');
  const forcedColors = matchMedia('(forced-colors: active)');
  const { sourceEditor: source, renderedView: rendered, canvasScroll: canvas } = ui;
  const tick = String.fromCharCode(96);

  const formats = [
    ['bold', 'B', '加粗', '**', 'bold'], ['italic', 'I', '斜体', '*', 'italic'],
    ['strike', 'S', '删除线', '~~', 'strikeThrough'], ['inline-code', '<>', '行内代码', tick, '']
  ];
  const blocks = [
    ['正文', 'text paragraph', '正文内容', '正文内容'],
    ['一级标题', 'h1 heading', '# 标题', '标题'],
    ['二级标题', 'h2 heading', '## 标题', '标题'],
    ['三级标题', 'h3 heading', '### 标题', '标题'],
    ['无序列表', 'list bullet', '- 列表项', '列表项'],
    ['有序列表', 'ordered list', '1. 列表项', '列表项'],
    ['待办事项', 'task todo', '- [ ] 待办事项', '待办事项'],
    ['引用', 'quote', '> 引用内容', '引用内容'],
    ['代码块', 'code', makePrototypeCodeBlock(), prototypeCodePlaceholder],
    ['表格', 'table', '| 列1 | 列2 |\n| --- | --- |\n| 内容 | 内容 |', '列1'],
    ['分割线', 'divider hr', '---', '']
  ];
  let context = getDocument();
  let matches = [];
  let activeMatch = -1;
  let findOrigin;
  let findSelection;
  let menuTarget;
  let pendingInsert;
  let pendingImage;
  let emojiTarget;
  const pendingMarks = new Map();
  let compositionTarget;
  let items = [];
  let activeItem = 0;
  let composing = false;
  let frame = 0;
  let countedSource;
  let total = 0;
  let selectedInlineCode = new Set();
  let roundedGeometry = '';

  const count = text => Array.from(text.replace(/\s+/gu, '')).length;
  const containingElement = node => node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
  function currentSelection() {
    if (getDocument().home) return null;
    if (getDocument().mode === 'source') {
      if (document.activeElement !== source && !editorMenu.contains(document.activeElement)) return null;
      const { selectionStart: start, selectionEnd: end } = source;
      return end > start ? { text: source.value.slice(start, end), start, end } : null;
    }
    const selection = window.getSelection();
    if (!selection?.rangeCount || selection.isCollapsed || !rendered.contains(selection.anchorNode) || !rendered.contains(selection.focusNode)) return null;
    const range = selection.getRangeAt(0).cloneRange();
    const host = containingElement(range.startContainer)?.closest('[contenteditable="true"]');
    const editable = host?.contains(range.endContainer) && !host.closest('table');
    return { text: selection.toString(), range, host: editable ? host : null };
  }

  function sourceRects(start, end) {
    const bounds = source.getBoundingClientRect();
    const style = getComputedStyle(source);
    const mirror = document.createElement('div');
    Object.assign(mirror.style, {
      position: 'fixed', visibility: 'hidden', pointerEvents: 'none',
      top: bounds.top + 'px', left: bounds.left + 'px', width: source.clientWidth + 'px',
      whiteSpace: 'pre-wrap', overflowWrap: 'break-word', font: style.font,
      lineHeight: style.lineHeight, letterSpacing: style.letterSpacing, tabSize: style.tabSize
    });
    const mark = document.createElement('span');
    mark.textContent = source.value.slice(start, end) || '\u200b';
    mirror.append(source.value.slice(0, start), mark, source.value.slice(end));
    app.append(mirror);
    const rects = [...mark.getClientRects()];
    mirror.remove();
    return rects;
  }

  function placeAt(popover, rect) {
    const windowBounds = app.getBoundingClientRect();
    const reading = canvas.getBoundingClientRect();
    if (!rect || rect.bottom < reading.top || rect.top > reading.bottom) {
      popover.hidden = true;
      return;
    }
    popover.hidden = false;
    const { width, height } = popover.getBoundingClientRect();
    const left = Math.max(windowBounds.left + 8, Math.min(rect.left, windowBounds.right - width - 8));
    const above = rect.top - height - 7;
    const below = rect.bottom + 7;
    const idealTop = below + height > windowBounds.bottom - 8 ? above : below;
    popover.style.left = left + 'px';
    popover.style.top = Math.max(reading.top + 5, Math.min(idealTop, windowBounds.bottom - height - 8)) + 'px';
  }

  function paintInlineSelection(range) {
    const selected = new Set();
    const hasRange = range && !range.collapsed && rendered.contains(range.commonAncestorContainer);
    rendered.classList.toggle('has-text-selection', Boolean(hasRange));
    if (hasRange) {
      const parent = containingElement(range.commonAncestorContainer);
      const enclosingCode = parent.closest('code');
      const candidates = enclosingCode ? [enclosingCode] : parent.querySelectorAll('code');
      for (const code of candidates) {
        if (code.closest('pre') || !range.intersectsNode(code)) continue;
        const walker = document.createTreeWalker(code, NodeFilter.SHOW_TEXT);
        const first = walker.firstChild();
        walker.currentNode = code;
        const last = walker.lastChild();
        if (first && last && range.comparePoint(first, 0) === 0 && range.comparePoint(last, last.length) === 0) {
          selected.add(code);
        }
      }
    }
    for (const code of selectedInlineCode) if (!selected.has(code)) code.classList.remove('is-selected-inline-code');
    for (const code of selected) if (!selectedInlineCode.has(code)) code.classList.add('is-selected-inline-code');
    selectedInlineCode = selected;
  }

  function renderedTextRects(range) {
    const root = range.commonAncestorContainer;
    const element = containingElement(root);
    const complex = 'table, pre, svg, .doc-figure, .doc-code-sample';
    if (element.closest(complex) || [...element.querySelectorAll(complex)].some(node => range.intersectsNode(node))) return [];
    if (root.nodeType === Node.TEXT_NODE) return [...range.getClientRects()];
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const slice = document.createRange();
    const rects = [];
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!node.length || !range.intersectsNode(node)) continue;
      slice.setStart(node, node === range.startContainer ? range.startOffset : 0);
      slice.setEnd(node, node === range.endContainer ? range.endOffset : node.length);
      rects.push(...slice.getClientRects());
    }
    return rects;
  }

  function mergeSelectionRects(rects) {
    const rows = [];
    const ordered = rects.filter(rect => rect.width >= .5 && rect.height >= 1)
      .sort((a, b) => a.top + a.bottom - b.top - b.bottom);
    for (const rect of ordered) {
      const center = (rect.top + rect.bottom) / 2;
      let row = rows.at(-1);
      if (!row || center - row.center > 5) {
        row = { center, rects: [] };
        rows.push(row);
      }
      row.rects.push(rect);
    }
    return rows.flatMap(row => {
      const pieces = [];
      for (const rect of row.rects.sort((left, right) => left.left - right.left)) {
        const previous = pieces.at(-1);
        if (previous && rect.left <= previous.right + 9) {
          previous.right = Math.max(previous.right, rect.right);
          previous.top = Math.min(previous.top, rect.top);
          previous.bottom = Math.max(previous.bottom, rect.bottom);
        } else {
          pieces.push({ left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom });
        }
      }
      return pieces;
    });
  }

  function paintRoundedSelection(selected, mode) {
    let pieces = [];
    if (selected && !forcedColors.matches && !composing) {
      const range = selected.range;
      if (range && !range.collapsed && rendered.contains(range.commonAncestorContainer)) {
        pieces = mergeSelectionRects(renderedTextRects(range));
      } else if (!range && mode === 'source') {
        pieces = mergeSelectionRects(sourceRects(selected.start, selected.end));
      }
    }
    ui.docContainer.classList.toggle('has-rounded-selection', pieces.length > 0);
    if (!pieces.length) {
      if (roundedGeometry) roundedLayer.replaceChildren();
      roundedGeometry = '';
      return;
    }
    const origin = roundedLayer.getBoundingClientRect();
    const positions = pieces.map(piece => [piece.left - origin.left, piece.top - origin.top - 1,
      piece.right - piece.left, piece.bottom - piece.top + 2]);
    const signature = JSON.stringify(positions);
    if (signature === roundedGeometry) return;
    roundedGeometry = signature;
    roundedLayer.replaceChildren(...positions.map(([left, top, width, height]) => {
      const mark = document.createElement('span');
      Object.assign(mark.style, { left: left + 'px', top: top + 'px', width: width + 'px', height: height + 'px' });
      return mark;
    }));
  }

  function updateSelection() {
    const state = getDocument();
    const selected = menuTarget ? menuTarget.selected : currentSelection();
    paintInlineSelection(selected?.range);
    paintRoundedSelection(selected, state.mode);
    if (countedSource !== state.markdown) {
      countedSource = state.markdown;
      total = count(countedSource);
    }
    const length = selected ? count(selected.text) : 0;
    ui.capsuleWords.textContent = length ? '选中 ' + length + ' 字' : total + ' 字';
    ui.capsuleReadTime.textContent = '约 ' + Math.max(1, Math.ceil(total / 350)) + ' 分钟';
  }

  function selectionRects(selected) {
    return selected.range ? [...selected.range.getClientRects()] : sourceRects(selected.start, selected.end);
  }

  function editorContext(point) {
    const doc = getDocument();
    if (composing || doc.home || !findBar.hidden) return null;
    const selection = currentSelection();
    const hitSelection = selection && (!point || selectionRects(selection).some(rect =>
      point.x >= rect.left - 2 && point.x <= rect.right + 2 && point.y >= rect.top - 2 && point.y <= rect.bottom + 2));
    const selected = hitSelection ? selection : null;
    const protectedControl = point?.element?.closest?.('button, input, select, summary, a, [contenteditable="false"]');
    const target = { id: doc.id, mode: doc.mode, selected };
    if (doc.mode === 'source') {
      if (source.hidden || (!point && document.activeElement !== source)) return null;
      const caret = point && !selected ? document.caretPositionFromPoint?.(point.x, point.y) : null;
      const offset = caret?.offsetNode === source ? caret.offset : source.selectionEnd;
      target.start = selected?.start ?? offset;
      target.end = selected?.end ?? offset;
      if (!source.readOnly) target.insertion = { start: target.start, end: target.end, original: source.value };
    } else if (doc.mode === 'instant') {
      let caret = selected || !point ? instantCaret() : null;
      if (point && !selected && !protectedControl) {
        const host = point.element?.closest?.('[contenteditable="true"]');
        if (host && rendered.contains(host)) {
          let range = document.caretRangeFromPoint?.(point.x, point.y);
          if (!range || !host.contains(range.startContainer)) {
            range = document.createRange();
            range.selectNodeContents(host);
            range.collapse(false);
          }
          caret = { host, range };
        }
      }
      if (caret) {
        const range = caret.range.cloneRange();
        if (!caret.host.contains(range.startContainer)) range.collapse(false);
        target.insertion = { host: caret.host, range, original: caret.host.textContent };
      }
    }
    const previewContext = doc.mode === 'preview' && !protectedControl && rendered.textContent.trim() &&
      (point || document.activeElement === canvas);
    return target.insertion || selected || previewContext ? target : null;
  }

  function restoreEditorContext(target) {
    if (target.mode === 'source') {
      source.focus({ preventScroll: true });
      source.setSelectionRange(target.start, target.end);
      return;
    }
    const range = target.selected?.range ?? target.insertion?.range;
    if (range?.startContainer.isConnected && range.endContainer.isConnected) {
      (target.selected?.host ?? target.insertion?.host ?? canvas).focus({ preventScroll: true });
      selectRange(range);
    }
  }

  function closeEditorMenu(restoreFocus = false) {
    const target = menuTarget;
    if (!target && editorMenu.hidden) return null;
    editorMenu.hidden = true;
    menuTarget = null;
    if (restoreFocus && target) restoreEditorContext(target);
    schedule();
    return target;
  }

  function canCutSelection(target) {
    if (!target?.selected?.text || !target.insertion) return false;
    if (target.mode === 'source') return !source.readOnly;
    const { host } = target.insertion;
    return host.contains(target.selected.range.startContainer) && host.contains(target.selected.range.endContainer);
  }

  function contextSelectAllRoot(target) {
    if (target.mode === 'preview') return rendered;
    if (target.mode === 'instant') return target.insertion?.host ?? rendered;
    return source;
  }

  function openEditorMenu(target, point) {
    const mode = target.mode;
    const formatHost = target.selected ? target.selected.host : target.insertion?.host;
    const canFormat = Boolean(target.insertion && (!target.selected || target.selected.text.trim()) &&
      (mode === 'source' || (formatHost && !formatHost.closest('pre, table'))));
    copyItem.disabled = !target.selected?.text;
    cutItem.hidden = mode === 'preview';
    cutItem.disabled = !canCutSelection(target);
    pasteItem.hidden = mode === 'preview';
    pasteItem.disabled = !target.insertion;
    selectAllLabel.data = mode === 'source' ? '全选' : target.insertion ? '全选当前块' : '全选正文';
    selectAllItem.disabled = mode === 'source' ? !source.value : !contextSelectAllRoot(target).textContent.trim();
    styleGroup.hidden = !canFormat;
    const anchor = point ? new DOMRect(point.x, point.y, 0, 0) : target.selected
      ? selectionRects(target.selected)[0] : mode === 'source' ? sourceRects(target.start, target.end)[0]
        : target.insertion ? target.insertion.range.getClientRects()[0] ?? target.insertion.host.getBoundingClientRect()
          : canvas.getBoundingClientRect();
    placeAt(editorMenu, anchor);
    if (editorMenu.hidden) return false;
    menuTarget = target;
    closeEmoji();
    closeInsert();
    editorMenu.querySelector('button:not(:disabled):not([hidden])')?.focus({ preventScroll: true });
    schedule();
    return true;
  }

  for (const editor of [source, rendered]) {
    editor.addEventListener('contextmenu', event => {
      if (event.shiftKey || event.defaultPrevented) return;
      const point = event.clientX || event.clientY
        ? { x: event.clientX, y: event.clientY, element: event.target } : null;
      const target = editorContext(point);
      if (target && openEditorMenu(target, point)) event.preventDefault();
    });
  }

  function writeSource(start, end, text, from, to = from) {
    source.focus({ preventScroll: true });
    source.setSelectionRange(start, end);
    if (!document.execCommand('insertText', false, text)) {
      source.setRangeText(text, start, end, 'end');
      source.dispatchEvent(new Event('input', { bubbles: true }));
    }
    source.setSelectionRange(start + from, start + to);
  }

  function selectRange(range) {
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
  }

  function sourceInlineSpan(marker, start, end) {
    const value = source.value;
    const first = start ? value.lastIndexOf('\n', start - 1) + 1 : 0;
    const last = value.indexOf('\n', end);
    const literal = escapePattern(marker);
    const edge = escapePattern(marker[0]);
    const pattern = new RegExp('(?<!' + edge + ')' + literal + '(?!' + edge + ')(.+?)(?<!' +
      edge + ')' + literal + '(?!' + edge + ')', 'g');
    for (const match of value.slice(first, last === -1 ? value.length : last).matchAll(pattern)) {
      const left = first + match.index;
      const right = left + match[0].length;
      if (left + marker.length <= start && end <= right - marker.length) return { left, right };
    }
    return null;
  }

  function applyInlineFormat(selected, marker, command) {
    if (!selected.range) {
      const { start, end, text } = selected;
      if (text.includes('\n')) {
        let cursor = start;
        const original = source.value;
        const parts = text.split('\n').map(line => {
          const blockStart = cursor === 0 || original[cursor - 1] === '\n';
          cursor += line.length + 1;
          const prefix = blockStart ? /^(\s*(?:#{1,6}|>|[-*+]|\d+[.)])[\t ]+(?:\[[ xX]\][\t ]+)?)/.exec(line)?.[0] ?? '' : '';
          const body = line.slice(prefix.length);
          const content = body.trim();
          return content ? prefix + body.replace(content, () => marker + content + marker) : line;
        });
        const markdown = parts.join('\n');
        writeSource(start, end, markdown, 0, markdown.length);
        return;
      }
      const span = sourceInlineSpan(marker, start, end);
      if (span) {
        const left = source.value.slice(span.left + marker.length, start);
        const right = source.value.slice(end, span.right - marker.length);
        const before = left ? marker + left + marker : '';
        const after = right ? marker + right + marker : '';
        writeSource(span.left, span.right, before + text + after, before.length, before.length + text.length);
      } else {
        writeSource(start, end, marker + text + marker, marker.length, marker.length + text.length);
      }
    } else if (selected.host?.isConnected && !selected.host.closest('pre')) {
      const owner = selected.host;
      const original = owner.textContent;
      const prefix = document.createRange();
      prefix.selectNodeContents(owner);
      prefix.setEnd(selected.range.startContainer, selected.range.startOffset);
      const offset = prefix.toString().length;
      owner.focus({ preventScroll: true });
      selectRange(selected.range);
      const code = containingElement(selected.range.startContainer)?.closest('code');
      const unwrap = command ? document.queryCommandState(command) : Boolean(code?.contains(selected.range.endContainer));
      if (command) document.execCommand(command);
      else if (unwrap) {
        const before = document.createRange();
        before.selectNodeContents(code);
        before.setEnd(selected.range.startContainer, selected.range.startOffset);
        const after = document.createRange();
        after.selectNodeContents(code);
        after.setStart(selected.range.endContainer, selected.range.endOffset);
        const head = code.cloneNode(false);
        const tail = code.cloneNode(false);
        head.append(before.cloneContents());
        tail.append(after.cloneContents());
        const plain = document.createTextNode(selected.text);
        code.replaceWith(...(head.textContent ? [head] : []), plain, ...(tail.textContent ? [tail] : []));
        const range = document.createRange();
        range.selectNodeContents(plain);
        selectRange(range);
      } else {
        const mark = document.createElement('code');
        mark.textContent = selected.text;
        document.execCommand('insertHTML', false, mark.outerHTML);
        const inserted = prototypeInsertedInlineCode(owner);
        if (inserted) {
          const result = document.createRange();
          result.selectNodeContents(inserted);
          selectRange(result);
        }
      }
      getDocument().saveInline(owner, original, offset, selected.text, marker, unwrap);
    }
    schedule();
  }

  function sourceLines(start, end) {
    const value = source.value;
    const first = start ? value.lastIndexOf('\n', start - 1) + 1 : 0;
    const lastBreak = value.indexOf('\n', end > start && value[end - 1] === '\n' ? end - 1 : end);
    return { first, last: lastBreak < 0 ? value.length : lastBreak };
  }

  function sourceProtectedRanges(value) {
    const lines = value.split('\n');
    const ranges = [];
    let offset = 0;
    const yaml = lines[0]?.replace(/^\uFEFF/, '') === '---' ? lines.indexOf('---', 1) : -1;
    for (let index = 0; index < lines.length; index++) {
      const first = offset;
      const line = lines[index];
      const fence = /^ {0,3}([\x60]{3,}|~{3,})/.exec(line);
      let last = index;
      if (index === 0 && yaml >= 0) last = yaml;
      else if (fence) {
        const closing = new RegExp('^ {0,3}' + fence[1][0] + '{' + fence[1].length + ',}\\s*$');
        while (++last < lines.length && !closing.test(lines[last])) {}
        last = Math.min(last, lines.length - 1);
      } else if (line.trim().startsWith('|') && /^\s*\|[\s|:-]+\|\s*$/.test(lines[index + 1] ?? '')) {
        last++;
        while (lines[last + 1]?.trim().startsWith('|')) last++;
      }
      for (let current = index; current <= last; current++) offset += lines[current].length + 1;
      if (last > index || fence) ranges.push({ start: first, end: offset - 1 });
      index = last;
    }
    return ranges;
  }

  function formatSourceBlocks(style) {
    const { selectionStart: start, selectionEnd: end, value } = source;
    const { first, last } = sourceLines(start, end);
    const withinSpecialBlock = sourceProtectedRanges(value).some(block => first <= block.end && block.start <= last);
    if (withinSpecialBlock) {
      getDocument().notify('请在代码块、表格或文档属性之外应用段落样式');
      return;
    }
    const lines = value.slice(first, last).split('\n');
    const mapped = lines.map(line => line.trim() || lines.length === 1 ? formatPrototypeBlock(line, style) : { text: line, shift: 0 });
    function project(position) {
      let offset = position - first;
      let result = 0;
      for (const [index, line] of lines.entries()) {
        if (offset <= line.length) return result + Math.max(0, offset + mapped[index].shift);
        offset -= line.length + 1;
        result += mapped[index].text.length + 1;
      }
      return result + offset;
    }
    writeSource(first, last, mapped.map(line => line.text).join('\n'), project(start), project(end));
  }

  function instantCaret() {
    const selection = window.getSelection();
    if (!selection?.rangeCount) return null;
    const range = selection.getRangeAt(0);
    const host = containingElement(range.endContainer)?.closest('[contenteditable="true"]');
    return host && rendered.contains(host) ? { range, host } : null;
  }

  function chooseImage(doc, caret) {
    pendingImage = { id: doc.id, mode: doc.mode, caret };
    if (doc.mode === 'source') {
      pendingImage.caret = { start: source.selectionStart, end: source.selectionEnd };
      pendingImage.source = source.value;
    }
    imagePicker.value = '';
    imagePicker.click();
  }

  imagePicker.addEventListener('change', async () => {
    const target = pendingImage;
    const file = imagePicker.files[0];
    if (!target || !file) return;
    const active = () => {
      const doc = getDocument();
      return pendingImage === target && !doc.home && doc.id === target.id && doc.mode === target.mode &&
        (doc.mode === 'source' ? source.value === target.source : !target.caret || target.caret.host.isConnected);
    };
    try {
      if (!prototypeImageTypes.includes(file.type)) throw new Error('请选择 PNG、JPG、GIF、WebP、BMP 或 AVIF 图片');
      const src = await readPrototypeImage(file);
      const image = new Image();
      image.src = src;
      await image.decode();
      if (!active()) return;
      const doc = getDocument();
      const name = file.name;
      const path = prototypeImageReference(name);
      if (!doc.addImage(path, src)) {
        doc.notify('已有同名图片，请换一个文件名');
        return;
      }
      const markdown = prototypeImageMarkdown(name.replace(/\.[^.]+$/, ''), path);
      insertDockBlock({ id: 'image', md: markdown }, doc, target.caret);
      schedule();
    } catch (error) {
      if (active()) getDocument().notify('无法添加这张图片', error.message);
    } finally {
      if (pendingImage === target) pendingImage = null;
    }
  });
  imagePicker.addEventListener('cancel', () => { pendingImage = null; });

  function insertDockBlock(action, doc, caret) {
    const code = action.id === 'code';
    const sample = action.id === 'table' ? '列1' : action.id === 'mermaid' ? 'flowchart LR' : '';
    if (doc.mode === 'source') {
      const { value } = source;
      const selectionStart = caret?.start ?? source.selectionStart;
      const selectionEnd = caret?.end ?? source.selectionEnd;
      const convert = code && selectionEnd > selectionStart;
      const bounds = sourceLines(selectionStart, selectionEnd);
      const protectedBlocks = sourceProtectedRanges(value);
      if (convert && protectedBlocks.some(block => selectionStart <= block.end && block.start < selectionEnd)) {
        doc.notify('请在代码块、表格或文档属性之外选择要转换的文字');
        return;
      }
      const enclosing = protectedBlocks.find(block => block.start <= bounds.last && block.end >= bounds.last);
      const start = convert ? selectionStart : enclosing?.end ?? bounds.last;
      const end = convert ? selectionEnd : start;
      const text = convert ? value.slice(start, end) : sample;
      const markdown = code ? makePrototypeCodeBlock(convert ? text : '') : action.md.trim();
      const before = value.slice(0, start);
      const after = value.slice(end);
      const prefix = !before || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n';
      const suffix = !after || after.startsWith('\n\n') ? '' : after.startsWith('\n') ? '\n' : '\n\n';
      const offset = prefix.length + (code ? markdown.indexOf('\n') + 1 : sample ? markdown.indexOf(sample) : markdown.length);
      writeSource(start, end, prefix + markdown + suffix, offset, offset + text.length);
      if (action.id === 'image') doc.rememberSourceImage(source.value.slice(0, start + prefix.length).split('\n').length - 1);
      return;
    }
    const selected = code && currentSelection();
    if (selected) {
      doc.formatInstant(selected.range, 'code', selected.text);
    } else {
      const table = action.id === 'image' && caret?.host.closest('table');
      const host = table ? [...table.querySelectorAll('[data-md-cell][contenteditable="true"]')].at(-1) : caret?.host;
      doc.insertInstant({ host, block: host, after: true }, code ? makePrototypeCodeBlock('') : action.md.trim(), sample);
    }
  }

  function toggleTypingFormat(id, marker, command, mode, caret) {
    if (mode === 'source') {
      if (source.readOnly) return;
      source.focus({ preventScroll: true });
      const span = sourceInlineSpan(marker, source.selectionStart, source.selectionEnd);
      const enabled = pendingMarks.get(id) ?? Boolean(span);
      if (span && enabled && source.selectionStart === span.right - marker.length && pendingMarks.size === 0) {
        source.setSelectionRange(span.right, span.right);
      } else {
        pendingMarks.set(id, !enabled);
      }
    } else if (caret && !caret.host.closest('pre')) {
      caret.host.focus({ preventScroll: true });
      selectRange(caret.range);
      if (command) document.execCommand(command);
      else {
        const code = containingElement(caret.range.startContainer)?.closest('code');
        if (pendingMarks.has(id)) pendingMarks.delete(id);
        else pendingMarks.set(id, !code);
      }
    }
  }

  const emojiSamples = {
    faces: [
      ['😀', '笑脸'], ['😊', '微笑'], ['😂', '笑哭'], ['🤣', '笑翻'],
      ['😉', '眨眼'], ['😍', '心动'], ['😎', '酷'], ['🤔', '思考'],
      ['😅', '尴尬笑'], ['😮', '惊讶'], ['😭', '大哭'], ['🥺', '委屈'],
      ['😡', '生气'], ['😴', '困了'], ['🤩', '星星眼'], ['🥳', '庆祝']
    ],
    gestures: [
      ['👍', '赞'], ['👎', '踩'], ['👏', '鼓掌'], ['🙌', '举双手'],
      ['🙏', '合十'], ['👋', '挥手'], ['👌', 'OK 手势'], ['✌️', '胜利手势'],
      ['🤝', '握手'], ['💪', '肌肉'], ['✊', '拳头'], ['🫶', '比心'],
      ['👀', '眼睛'], ['👈', '向左指'], ['👉', '向右指'], ['💁', '伸手示意']
    ],
    nature: [
      ['🐶', '狗'], ['🐱', '猫'], ['🐭', '老鼠'], ['🐰', '兔子'],
      ['🐼', '熊猫'], ['🦊', '狐狸'], ['🐻', '熊'], ['🦋', '蝴蝶'],
      ['🌱', '幼苗'], ['🌿', '香草'], ['🌻', '向日葵'], ['🌸', '樱花'],
      ['🌲', '常青树'], ['🍀', '四叶草'], ['☀️', '太阳'], ['🌙', '弯月']
    ],
    food: [
      ['☕', '咖啡'], ['🍵', '茶'], ['🥛', '牛奶'], ['🍺', '啤酒'],
      ['🍎', '苹果'], ['🍌', '香蕉'], ['🍓', '草莓'], ['🍉', '西瓜'],
      ['🍕', '披萨'], ['🍔', '汉堡'], ['🍟', '薯条'], ['🍜', '面条'],
      ['🍙', '饭团'], ['🍞', '面包'], ['🍰', '蛋糕'], ['🍦', '冰淇淋']
    ],
    activity: [
      ['🎉', '庆祝'], ['🎈', '气球'], ['🎁', '礼物'], ['🎵', '音乐'],
      ['🎮', '游戏'], ['🎨', '调色盘'], ['⚽', '足球'], ['🏆', '奖杯'],
      ['🚗', '汽车'], ['🚄', '高铁'], ['✈️', '飞机'], ['🚲', '自行车'],
      ['🗺️', '地图'], ['🏠', '房子'], ['🏖️', '海滩'], ['⛰️', '山']
    ],
    objects: [
      ['💡', '灯泡'], ['📌', '图钉'], ['📎', '回形针'], ['✏️', '铅笔'],
      ['📝', '备忘'], ['📚', '书籍'], ['📁', '文件夹'], ['📅', '日历'],
      ['💻', '笔记本电脑'], ['📱', '手机'], ['📷', '相机'], ['🔑', '钥匙'],
      ['🔒', '锁'], ['🔍', '放大镜'], ['⏰', '闹钟'], ['🧰', '工具箱']
    ],
    symbols: [
      ['❤️', '红心'], ['⭐', '星星'], ['✨', '闪亮'], ['🔥', '火焰'],
      ['✅', '勾选'], ['❌', '叉号'], ['⚠️', '警告'], ['ℹ️', '信息'],
      ['❗', '感叹号'], ['❓', '问号'], ['➕', '加号'], ['➖', '减号'],
      ['➡️', '向右'], ['⬅️', '向左'], ['🔄', '刷新'], ['♻️', '回收']
    ]
  };
  const emojiCategories = [
    { id: 'recent', label: '最近使用', icon: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Zm-9-5v5l3 2' },
    { id: 'faces', label: '表情', icon: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM8.5 9h.01m7 0h.01M8 13.5a5 5 0 0 0 8 0', items: emojiSamples.faces },
    { id: 'gestures', label: '人物手势', icon: 'M8 12V5a1.5 1.5 0 0 1 3 0v6m0 0V4a1.5 1.5 0 0 1 3 0v7m0 0V6a1.5 1.5 0 0 1 3 0v6m0 0V9a1.5 1.5 0 0 1 3 0v5a7 7 0 0 1-13 4l-3-4a1.5 1.5 0 0 1 2-2l2 2', items: emojiSamples.gestures },
    { id: 'nature', label: '动物自然', icon: 'M20 4c-10 0-15 5-15 10a5 5 0 0 0 5 5c5 0 10-5 10-15ZM4 20 14 10', items: emojiSamples.nature },
    { id: 'food', label: '食物饮品', icon: 'M4 9h13v5a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5V9Zm13 0h2a2 2 0 0 1 0 4h-2M8 3v3m4-3v3', items: emojiSamples.food },
    { id: 'activity', label: '活动出行', icon: 'M3 13l7-2 6-7a2 2 0 0 1 3 3l-7 6-2 7-2-4-5-3Z', items: emojiSamples.activity },
    { id: 'objects', label: '日常物品', icon: 'M8 7V5h8v2m-12 3h16v10H4V10Zm0 4h16m-9 0v2h2v-2', items: emojiSamples.objects },
    { id: 'symbols', label: '符号', icon: 'M4 5h6v6H4zM17 5l3 6h-6l3-6ZM4 17a3 3 0 1 0 6 0 3 3 0 0 0-6 0Zm11-2 4 4m0-4-4 4', items: emojiSamples.symbols }
  ];
  const emojiColumns = 8;
  const emojiRecentLimit = 24;
  const emojiRecentKey = 'justmd.prototypeRecentEmoji';
  const emojiByValue = new Map(emojiCategories.flatMap(category => category.items ?? []));
  const emojiHeading = byId('emoji-picker-title');
  const emojiGrid = byId('emoji-picker-grid');
  const emojiPanel = byId('emoji-picker-panel');
  const emojiTabList = byId('emoji-picker-tabs');
  let emojiButtons = [];
  let activeEmojiButton;
  let emojiCategory = 1;
  let recentEmoji = [];
  try {
    const saved = JSON.parse(localStorage.getItem(emojiRecentKey));
    if (Array.isArray(saved)) recentEmoji = [...new Set(saved.filter(value => typeof value === 'string' && value))].slice(0, emojiRecentLimit);
  } catch {}
  const emojiTabs = emojiCategories.map((category, index) => {
    const tab = document.createElement('button');
    tab.type = 'button';
    tab.id = 'emoji-category-' + category.id;
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-controls', 'emoji-picker-panel');
    tab.setAttribute('aria-label', category.label);
    tab.title = category.label;
    tab.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="' + category.icon + '"/></svg>';
    tab.onclick = () => selectEmojiCategory(index, 'tab');
    return tab;
  });
  emojiTabList.append(...emojiTabs);

  function selectEmojiCategory(index, focus) {
    emojiCategory = index;
    const category = emojiCategories[index];
    const choices = category.items ?? recentEmoji.map(value => [value, emojiByValue.get(value) ?? value]);
    emojiHeading.textContent = category.label;
    emojiPanel.setAttribute('aria-labelledby', emojiTabs[index].id);
    emojiTabs.forEach((tab, position) => {
      tab.setAttribute('aria-selected', String(position === index));
      tab.tabIndex = position === index ? 0 : -1;
    });
    emojiButtons = choices.map(([character, name], position) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.tabIndex = position ? -1 : 0;
      button.textContent = character;
      button.setAttribute('aria-label', name);
      button.dataset.tooltip = name;
      button.dataset.emojiCharacter = character;
      return button;
    });
    activeEmojiButton = emojiButtons[0];
    emojiGrid.replaceChildren(...emojiButtons);
    if (!emojiButtons.length) {
      const hint = document.createElement('p');
      hint.className = 'emoji-empty';
      hint.textContent = '还没有最近使用的 Emoji';
      emojiGrid.append(hint);
    }
    emojiPanel.scrollTop = 0;
    placeEmoji();
    if (focus === 'grid' && emojiButtons.length) focusEmoji(0);
    else if (focus) emojiTabs[index].focus({ preventScroll: true });
  }

  function rememberEmoji(character) {
    recentEmoji = [character, ...recentEmoji.filter(value => value !== character)].slice(0, emojiRecentLimit);
    try { localStorage.setItem(emojiRecentKey, JSON.stringify(recentEmoji)); } catch {}
  }


  function placeEmoji() {
    if (!emojiTarget) return;
    if (!emojiTarget.button.getClientRects().length) {
      closeEmoji();
      return;
    }
    const bounds = app.getBoundingClientRect();
    const anchor = emojiTarget.button.getBoundingClientRect();
    const { width, height } = emojiPicker.getBoundingClientRect();
    const left = Math.max(bounds.left + 8, Math.min((anchor.left + anchor.right - width) / 2, bounds.right - width - 8));
    const above = anchor.top - height - 7;
    const below = anchor.bottom + 7;
    const top = below + height <= bounds.bottom - 8 ? below : Math.max(bounds.top + 8, above);
    emojiPicker.style.left = left + 'px';
    emojiPicker.style.top = top + 'px';
  }

  function closeEmoji(restoreFocus = false) {
    if (!emojiTarget) return;
    const { button } = emojiTarget;
    emojiTarget = null;
    emojiPicker.hidden = true;
    button.setAttribute('aria-expanded', 'false');
    if (restoreFocus && button.getClientRects().length) button.focus({ preventScroll: true });
  }

  function focusEmoji(index) {
    const button = emojiButtons[index];
    if (!button) return;
    if (activeEmojiButton) activeEmojiButton.tabIndex = -1;
    activeEmojiButton = button;
    button.tabIndex = 0;
    button.focus();
  }

  function openEmoji(doc, caret, button) {
    if (emojiTarget?.button === button) {
      closeEmoji(true);
      return;
    }
    closeEmoji();
    closeEditorMenu();
    closeInsert();
    emojiTarget = { id: doc.id, mode: doc.mode, button };
    if (doc.mode === 'source') {
      emojiTarget.start = source.selectionStart;
      emojiTarget.end = source.selectionEnd;
    } else {
      const host = caret?.host ?? rendered.querySelector('[data-editor-empty]');
      if (!host) {
        closeEmoji();
        return;
      }
      const range = caret ? caret.range.cloneRange() : document.createRange();
      if (!caret) range.selectNodeContents(host);
      if (!caret || !host.contains(range.startContainer)) range.collapse(false);
      Object.assign(emojiTarget, { host, range });
    }
    button.setAttribute('aria-expanded', 'true');
    emojiPicker.hidden = false;
    selectEmojiCategory(recentEmoji.length ? 0 : 1, 'grid');
  }

  function insertEmoji(character) {
    const target = emojiTarget;
    const doc = getDocument();
    closeEmoji();
    if (!target || doc.id !== target.id || doc.mode !== target.mode || doc.home) return;
    if (doc.mode === 'source') {
      if (source.readOnly) return;
      writeSource(target.start, target.end, character, character.length);
      rememberEmoji(character);
    } else if (target.host.isConnected && target.range.startContainer.isConnected) {
      target.host.focus({ preventScroll: true });
      selectRange(target.range);
      if (document.execCommand('insertText', false, character)) rememberEmoji(character);
    }
    schedule();
  }

  emojiGrid.addEventListener('click', event => {
    const button = event.target.closest('button[data-emoji-character]');
    if (button) insertEmoji(button.dataset.emojiCharacter);
  });

  emojiPicker.addEventListener('keydown', event => {
    const emoji = emojiButtons.indexOf(document.activeElement);
    const tab = emojiTabs.indexOf(document.activeElement);
    if (event.key === 'Escape') closeEmoji(true);
    else if (tab >= 0) {
      const count = emojiTabs.length;
      if (event.key === 'ArrowLeft') selectEmojiCategory((emojiCategory + count - 1) % count, 'tab');
      else if (event.key === 'ArrowRight') selectEmojiCategory((emojiCategory + 1) % count, 'tab');
      else if (event.key === 'Home') selectEmojiCategory(0, 'tab');
      else if (event.key === 'End') selectEmojiCategory(count - 1, 'tab');
      else if ((event.key === 'ArrowUp' || event.key === 'ArrowDown') && emojiButtons.length) focusEmoji(0);
      else return;
    } else if (emoji >= 0) {
      const steps = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -emojiColumns, ArrowDown: emojiColumns };
      if (event.key === 'Home') focusEmoji(0);
      else if (event.key === 'End') focusEmoji(emojiButtons.length - 1);
      else if (Object.hasOwn(steps, event.key)) {
        focusEmoji((emoji + steps[event.key] + emojiButtons.length) % emojiButtons.length);
      } else return;
    } else return;
    event.preventDefault();
    event.stopPropagation();
  });

  emojiPicker.addEventListener('focusout', event => {
    if (event.relatedTarget && !emojiPicker.contains(event.relatedTarget)) closeEmoji();
  });

  function runToolbarAction(action, button) {
    const doc = getDocument();
    if (doc.home || doc.mode === 'preview' || composing) return;
    const caret = doc.mode === 'instant' ? instantCaret() : null;
    const format = formats.find(entry => entry[0] === action.id);
    if (format) {
      const [, , , marker, command] = format;
      const selected = doc.mode === 'source' && source.selectionEnd > source.selectionStart
        ? { start: source.selectionStart, end: source.selectionEnd, text: source.value.slice(source.selectionStart, source.selectionEnd) }
        : currentSelection();
      if (selected) {
        pendingMarks.clear();
        if (!selected.range || selected.host) applyInlineFormat(selected, marker, command);
        else doc.formatInlineAcross(selected.range, marker);
      } else toggleTypingFormat(action.id, marker, command, doc.mode, caret);
    } else {
      pendingMarks.clear();
      if (action.id in prototypeBlockFormats) {
        if (doc.mode === 'source') formatSourceBlocks(action.id);
        else doc.formatInstant(caret?.range, action.id);
      } else if (action.id === 'image') chooseImage(doc, caret);
      else if (action.id === 'emoji') openEmoji(doc, caret, button);
      else insertDockBlock(action, doc, caret);
    }
    schedule();
  }

  function updateToolbarState(mode) {
    for (const button of app.querySelectorAll('[data-inline-format]')) {
      const id = button.dataset.inlineFormat;
      const [, , , marker, command] = formats.find(entry => entry[0] === id);
      let active = pendingMarks.get(id);
      if (active === undefined && mode === 'source') {
        active = Boolean(sourceInlineSpan(marker, source.selectionStart, source.selectionEnd));
      } else if (active === undefined && mode === 'instant') {
        const caret = instantCaret();
        if (caret && !caret.host.closest('pre')) active = command ? document.queryCommandState(command)
          : Boolean(containingElement(caret.range.startContainer)?.closest('code')?.contains(caret.range.endContainer));
      }
      button.setAttribute('aria-pressed', String(Boolean(active)));
    }
  }

  function applyPendingSourceText(start, end, text) {
    let opening = '';
    let closing = '';
    let left = start;
    let right = end;
    for (const [id, , , marker] of formats) {
      if (!pendingMarks.has(id)) continue;
      const enabled = pendingMarks.get(id);
      const span = sourceInlineSpan(marker, start, end);
      if (enabled && !span) {
        opening += marker;
        closing = marker + closing;
      } else if (!enabled && span) {
        if (start === span.left + marker.length) left = span.left;
        else opening += marker;
        if (end === span.right - marker.length) right = span.right;
        else closing = marker + closing;
      }
    }
    pendingMarks.clear();
    writeSource(left, right, opening + text + closing, opening.length + text.length);
  }

  function prototypeInsertedInlineCode(host) {
    const caret = window.getSelection();
    const node = caret?.anchorNode;
    if (!node || !host.contains(node)) return null;
    const near = node.nodeType === Node.ELEMENT_NODE ? node.childNodes[caret.anchorOffset - 1]
      : caret.anchorOffset === 0 ? node.previousSibling : null;
    return containingElement(node)?.closest('code') ?? (near?.nodeName === 'CODE' ? near : null);
  }

  function applyPendingInstantCode(text, range, host) {
    const enabled = pendingMarks.get('inline-code');
    pendingMarks.clear();
    const enclosing = containingElement(range.startContainer)?.closest('code');
    if (!enabled && enclosing?.contains(range.endContainer)) {
      const before = document.createRange();
      const after = document.createRange();
      before.selectNodeContents(enclosing);
      after.selectNodeContents(enclosing);
      before.setEnd(range.startContainer, range.startOffset);
      after.setStart(range.endContainer, range.endOffset);
      const head = enclosing.cloneNode(false);
      const tail = enclosing.cloneNode(false);
      head.append(before.cloneContents());
      tail.append(after.cloneContents());
      const plain = document.createTextNode(text);
      enclosing.replaceWith(...(head.textContent ? [head] : []), plain, ...(tail.textContent ? [tail] : []));
      const end = document.createRange();
      end.setStart(plain, plain.length);
      end.collapse(true);
      selectRange(end);
      host.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text }));
      return;
    }
    if (!enabled) return;
    const code = document.createElement('code');
    code.textContent = text;
    selectRange(range);
    document.execCommand('insertHTML', false, code.outerHTML);
    const target = prototypeInsertedInlineCode(host);
    if (target) {
      const end = document.createRange();
      end.selectNodeContents(target);
      end.collapse(false);
      selectRange(end);
    }
  }

  function createContextItem(label, icon, action) {
    const button = document.createElement('button');
    button.type = 'button';
    button.tabIndex = -1;
    button.setAttribute('role', 'menuitem');
    const glyph = document.createElement('span');
    glyph.className = 'context-menu-glyph';
    glyph.setAttribute('aria-hidden', 'true');
    if (icon.startsWith('M')) {
      glyph.innerHTML = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="' + icon + '"/></svg>';
    } else glyph.textContent = icon;
    button.append(glyph, document.createTextNode(label));
    button.onclick = action;
    return button;
  }

  const cutItem = createContextItem('剪切', 'M8 8a3 3 0 1 0-6 0 3 3 0 0 0 6 0Zm0 8a3 3 0 1 0-6 0 3 3 0 0 0 6 0Zm-1-6 13 9M7 14 20 5', async () => {
    const target = closeEditorMenu(true);
    if (!canCutSelection(target)) return;
    pendingMarks.clear();
    const { selected, insertion } = target;
    if (!await copyPrototypeText(selected.text)) {
      getDocument().notify('无法剪切', '请使用剪切快捷键重试。');
      return;
    }
    if (!contextInsertionCurrent(target)) return;
    if (target.mode === 'source') {
      if (source.selectionStart !== selected.start || source.selectionEnd !== selected.end) return;
      document.execCommand('delete');
      if (source.value === insertion.original) {
        source.setRangeText('', selected.start, selected.end, 'start');
        source.dispatchEvent(new Event('input', { bubbles: true }));
      }
    } else {
      const selection = window.getSelection();
      if (!selection?.rangeCount || selection.getRangeAt(0).compareBoundaryPoints(Range.START_TO_START, selected.range) !== 0 ||
          selection.getRangeAt(0).compareBoundaryPoints(Range.END_TO_END, selected.range) !== 0) return;
      getDocument().cutInstant(insertion.host);
    }
    schedule();
  });

  const copyItem = createContextItem('复制', 'M8 8h12v12H8zM16 4H4v12', async () => {
    const target = closeEditorMenu(true);
    if (!target?.selected?.text) return;
    const success = await copyPrototypeText(target.selected.text);
    getDocument().notify(success ? '已复制' : '无法复制', success ? '' : '请使用复制快捷键重试。');
  });

  const pasteItem = createContextItem('粘贴', 'M8 5H5v15h14V5h-3M8 3h8v4H8z', async () => {
    const target = closeEditorMenu(true);
    if (!target?.insertion) return;
    pendingMarks.clear();
    let text;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      const modifier = /mac/i.test(navigator.userAgentData?.platform ?? navigator.platform) ? '⌘V' : 'Ctrl+V';
      getDocument().notify('浏览器未允许读取剪贴板', '请按 ' + modifier + ' 粘贴。');
      return;
    }
    if (!text) {
      getDocument().notify('剪贴板中没有可粘贴的文字');
      return;
    }
    if (!contextInsertionCurrent(target)) return;
    const insertion = target.insertion;
    text = text.replace(/\r\n?/g, '\n');
    if (target.mode === 'source') {
      writeSource(insertion.start, insertion.end, text, text.length);
    } else {
      selectRange(insertion.range);
      document.execCommand('insertText', false, text);
    }
    schedule();
  });

  function contextInsertionCurrent(target) {
    const doc = getDocument();
    if (doc.id !== target.id || doc.mode !== target.mode || doc.home || !editorMenu.hidden) return false;
    const insertion = target.insertion;
    if (doc.mode === 'source') return !source.readOnly && source.value === insertion.original && document.activeElement === source;
    return doc.mode === 'instant' && insertion.host.isConnected && insertion.host.textContent === insertion.original &&
      document.activeElement === insertion.host && insertion.range.startContainer.isConnected && insertion.range.endContainer.isConnected;
  }

  const selectAllItem = createContextItem('全选', 'M4 4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5m0-6V4m4 4h8v8H8z', () => {
    const target = closeEditorMenu();
    if (!target) return;
    if (target.mode === 'source') {
      source.focus({ preventScroll: true });
      source.select();
    } else {
      const root = contextSelectAllRoot(target);
      if (!root.isConnected) return;
      (root === rendered ? canvas : root).focus({ preventScroll: true });
      const range = document.createRange();
      range.selectNodeContents(root);
      selectRange(range);
    }
    schedule();
  });
  const selectAllLabel = selectAllItem.lastChild;

  const styleGroup = document.createElement('div');
  styleGroup.className = 'context-menu-styles';
  styleGroup.setAttribute('role', 'group');
  styleGroup.setAttribute('aria-label', '常用样式');
  const divider = document.createElement('div');
  divider.setAttribute('role', 'separator');
  styleGroup.append(divider);
  for (const [id, label, title, marker, command] of formats) {
    const item = createContextItem(title, label, () => {
      const target = closeEditorMenu(true);
      if (target?.selected) {
        pendingMarks.clear();
        applyInlineFormat(target.selected, marker, command);
      } else if (target?.insertion) {
        toggleTypingFormat(id, marker, command, target.mode, target.insertion);
        schedule();
      }
    });
    item.dataset.contextFormat = id;
    styleGroup.append(item);
  }
  editorMenu.append(cutItem, copyItem, pasteItem, selectAllItem, styleGroup);

  const escapePattern = text => text.replace(/[.*+?^$(){}|[\]\\]/g, '\\$&');
  function findRendered(pattern) {
    const walker = document.createTreeWalker(rendered, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const parent = node.parentElement;
        return node.length && !parent.closest('button, input, svg, .block-gutter, [hidden], .hidden, [data-editor-empty]:empty') && parent.getClientRects().length
          ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
      }
    });
    const groups = [];
    let group;
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const block = node.parentElement.closest('p, h1, h2, h3, li, label, td, th, pre, blockquote, div') ?? rendered;
      if (group?.block !== block) {
        group = { block, text: '', nodes: [] };
        groups.push(group);
      }
      group.nodes.push({ node, start: group.text.length });
      group.text += node.data;
    }
    return groups.flatMap(({ text, nodes }) => Array.from(text.matchAll(pattern), match => {
      const start = match.index;
      const end = start + match[0].length;
      const left = nodes.findLast(part => part.start <= start);
      const right = nodes.findLast(part => part.start < end);
      const range = document.createRange();
      range.setStart(left.node, start - left.start);
      range.setEnd(right.node, end - right.start);
      return range;
    }));
  }

  function highlightMatches() {
    if (!window.CSS?.highlights || !window.Highlight) return;
    CSS.highlights.delete('prototype-find');
    CSS.highlights.delete('prototype-find-active');
    if (activeMatch < 0 || getDocument().mode === 'source') return;
    const highlights = new Highlight();
    for (const range of matches) highlights.add(range);
    CSS.highlights.set('prototype-find', highlights);
    CSS.highlights.set('prototype-find-active', new Highlight(matches[activeMatch]));
  }

  function paintSourceMatch() {
    markerLayer.replaceChildren();
    if (findBar.hidden || activeMatch < 0 || getDocument().mode !== 'source') return;
    const { start, end } = matches[activeMatch];
    const bounds = canvas.getBoundingClientRect();
    for (const rect of sourceRects(start, end)) {
      const top = Math.max(rect.top, bounds.top);
      const bottom = Math.min(rect.bottom, bounds.bottom);
      if (bottom <= top) continue;
      const mark = document.createElement('div');
      Object.assign(mark.style, { left: rect.left + 'px', top: top + 'px', width: rect.width + 'px', height: bottom - top + 'px' });
      markerLayer.append(mark);
    }
  }

  function showMatch(move) {
    counter.textContent = matches.length ? (activeMatch + 1) + ' / ' + matches.length : query.value.trim() ? '无结果' : '';
    previous.disabled = next.disabled = !matches.length;
    highlightMatches();
    if (move && activeMatch >= 0) {
      const match = matches[activeMatch];
      const rect = getDocument().mode === 'source' ? sourceRects(match.start, match.end)[0] : match.getClientRects()[0];
      const bounds = canvas.getBoundingClientRect();
      if (rect && (rect.top < bounds.top + 54 || rect.bottom > bounds.bottom - 44)) {
        canvas.scrollTop += rect.top - bounds.top - bounds.height / 3;
      }
    }
    paintSourceMatch();
  }

  function updateFind(move = false) {
    if (findBar.hidden) return;
    const term = query.value.trim();
    if (!term) matches = [];
    else {
      const pattern = new RegExp(escapePattern(term), 'giu');
      matches = getDocument().mode === 'source'
        ? Array.from(source.value.matchAll(pattern), match => ({ start: match.index, end: match.index + match[0].length }))
        : findRendered(pattern);
    }
    activeMatch = matches.length ? Math.max(0, Math.min(activeMatch, matches.length - 1)) : -1;
    showMatch(move);
  }

  function moveMatch(step) {
    if (!matches.length) return;
    activeMatch = (activeMatch + step + matches.length) % matches.length;
    showMatch(true);
  }

  function openFind() {
    if (getDocument().home) return;
    closeEditorMenu(true);
    if (findBar.hidden) {
      findOrigin = document.activeElement;
      findSelection = currentSelection();
      if (!findSelection && document.activeElement === source) {
        findSelection = { start: source.selectionStart, end: source.selectionEnd };
      }
      if (findSelection?.text && !/[\r\n]/.test(findSelection.text)) query.value = findSelection.text;
      activeMatch = -1;
      findBar.hidden = false;
      findTrigger.setAttribute('aria-expanded', 'true');
      closeInsert();
    }
    query.focus({ preventScroll: true });
    query.select();
    updateFind(true);
    schedule();
  }

  function closeFind(restore) {
    findBar.hidden = true;
    findTrigger.setAttribute('aria-expanded', 'false');
    activeMatch = -1;
    matches = [];
    highlightMatches();
    markerLayer.replaceChildren();
    if (restore) {
      const target = findOrigin?.isConnected && findOrigin !== document.body && findOrigin.getClientRects().length ? findOrigin : canvas;
      target.focus({ preventScroll: true });
      if (findSelection?.range && findSelection.range.startContainer.isConnected) {
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(findSelection.range);
      } else if (findSelection && target === source) {
        source.setSelectionRange(findSelection.start, findSelection.end);
      }
    }
    schedule();
  }

  findEntry.onclick = openFind;
  findTrigger.onmousedown = event => {
    if (event.button === 0 && findBar.hidden) event.preventDefault();
  };
  findTrigger.onclick = () => {
    if (findBar.hidden) openFind();
    else closeFind(true);
  };
  query.oninput = () => { activeMatch = -1; updateFind(true); };
  previous.onclick = () => moveMatch(-1);
  next.onclick = () => moveMatch(1);
  byId('document-find-close').onclick = () => closeFind(true);

  function closeInsert() {
    insertMenu.hidden = true;
    pendingInsert = null;
  }

  function slashAtCaret() {
    const doc = getDocument();
    if (composing || !findBar.hidden || doc.home) return null;
    if (doc.mode === 'source' && document.activeElement === source) {
      const end = source.selectionStart;
      if (end !== source.selectionEnd) return null;
      const start = end === 0 ? 0 : source.value.lastIndexOf('\n', end - 1) + 1;
      const token = /^[\t ]*([/／、])([^\r\n]*)$/.exec(source.value.slice(start, end));
      if (!token || source.value.slice(end).split(/\r?\n/, 1)[0].trim()) return null;
      return { start, end, term: token[2], rect: sourceRects(end, end)[0] };
    }
    if (doc.mode !== 'instant') return null;
    const selection = window.getSelection();
    if (!selection?.isCollapsed || !selection.rangeCount) return null;
    const caret = selection.getRangeAt(0);
    const parent = containingElement(caret.startContainer);
    const host = parent?.closest('[contenteditable="true"]');
    if (!host || !rendered.contains(host) || host.closest('table, pre')) return null;
    const line = parent.closest('div, p');
    const block = line && host.contains(line) ? line : host;
    const before = document.createRange();
    before.selectNodeContents(block);
    before.setEnd(caret.startContainer, caret.startOffset);
    const after = document.createRange();
    after.selectNodeContents(block);
    after.setStart(caret.endContainer, caret.endOffset);
    const token = /^[\t ]*([/／、])([^\r\n]*)$/.exec(before.toString());
    if (!token || after.toString().trim()) return null;
    return { host, block, term: token[2], rect: caret.getClientRects()[0] ?? block.getBoundingClientRect() };
  }

  function selectInsertion(index) {
    if (!pendingInsert || !items[index]) return;
    const [, , markdown, placeholder] = items[index];
    const target = pendingInsert;
    closeInsert();
    if (target.host) getDocument().insertInstant(target, markdown, placeholder);
    else {
      const offset = placeholder ? markdown.indexOf(placeholder) : markdown.length;
      writeSource(target.start, target.end, markdown, offset, offset + placeholder.length);
    }
    schedule();
  }

  function paintInsert() {
    [...insertMenu.querySelectorAll('[role="option"]')].forEach((button, index) => {
      button.setAttribute('aria-selected', String(index === activeItem));
    });
  }

  function updateInsert() {
    if (composing) return;
    pendingInsert = slashAtCaret();
    if (!pendingInsert) { closeInsert(); return; }
    activeItem = 0;
    const term = pendingInsert.term.trim().toLowerCase();
    items = blocks.filter(([name, aliases]) => (name + ' ' + aliases).toLowerCase().includes(term));
    insertMenu.replaceChildren(...items.map(([name], index) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.tabIndex = -1;
      button.setAttribute('role', 'option');
      button.textContent = name;
      button.onmousedown = event => event.preventDefault();
      button.onclick = () => selectInsertion(index);
      return button;
    }));
    if (!items.length) {
      const empty = document.createElement('span');
      empty.textContent = '没有匹配的元素';
      insertMenu.append(empty);
    }
    paintInsert();
    placeAt(insertMenu, pendingInsert.rect);
    schedule();
  }

  function schedule() {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const state = getDocument();
      const newDocument = context.id !== state.id || state.home;
      if (newDocument || context.mode !== state.mode) {
        closeInsert();
        closeEditorMenu();
        pendingMarks.clear();
        pendingImage = null;
        if (newDocument && !findBar.hidden) closeFind(false);
      }
      if (emojiTarget && (emojiTarget.id !== state.id || emojiTarget.mode !== state.mode || state.home)) closeEmoji();
      placeEmoji();
      context = state;
      findEntry.hidden = state.home;
      if (pendingInsert) {
        const target = slashAtCaret();
        if (target) placeAt(insertMenu, target.rect);
        else closeInsert();
      }
      updateSelection();
      updateToolbarState(state.mode);
      paintSourceMatch();
    });
  }

  function onKey(event) {
    if (event.isComposing || composing || event.defaultPrevented || document.querySelector('dialog[open]')) return false;
    if (!editorMenu.hidden && ['Escape', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'Tab'].includes(event.key)) {
      if (event.key === 'Escape' || event.key === 'Tab') closeEditorMenu(true);
      else {
        const buttons = [...editorMenu.querySelectorAll('button:not(:disabled):not([hidden])')].filter(button => !button.closest('[hidden]'));
        const current = buttons.indexOf(document.activeElement);
        const index = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1
          : (current + (event.key === 'ArrowUp' ? -1 : 1) + buttons.length) % buttons.length;
        buttons[index].focus({ preventScroll: true });
      }
      if (event.key === 'Tab') return false;
      event.preventDefault();
      return true;
    }
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
      const target = editorContext();
      if (target && openEditorMenu(target)) {
        event.preventDefault();
        return true;
      }
    }
    if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'f' &&
        !getDocument().home && !getDocument().stylesOpen) openFind();
    else if (event.key === 'Escape' && !insertMenu.hidden) closeInsert();
    else if (event.key === 'Escape' && !findBar.hidden) closeFind(true);
    else if (pendingInsert && !event.ctrlKey && !event.metaKey && ['ArrowUp', 'ArrowDown', 'Enter'].includes(event.key)) {
      if (event.key === 'Enter') {
        if (!items.length) { closeInsert(); return false; }
        selectInsertion(activeItem);
      } else if (items.length) {
        activeItem = (activeItem + (event.key === 'ArrowUp' ? -1 : 1) + items.length) % items.length;
        paintInsert();
        insertMenu.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
      }
    } else if ((event.key === 'Enter' && event.target === query) || (event.key === 'F3' && !findBar.hidden)) moveMatch(event.shiftKey ? -1 : 1);
    else return false;
    event.preventDefault();
    return true;
  }

  for (const editor of [source, rendered]) {
editor.addEventListener('beforeinput', event => {
      if (composing || !pendingMarks.size || event.inputType !== 'insertText' || !event.data || !event.cancelable) return;
      if (editor === source) {
        event.preventDefault();
        applyPendingSourceText(source.selectionStart, source.selectionEnd, event.data);
      } else {
        const caret = instantCaret();
        if (!caret || !pendingMarks.has('inline-code')) return;
        event.preventDefault();
        applyPendingInstantCode(event.data, caret.range, caret.host);
      }
    });
    editor.addEventListener('compositionstart', () => {
      composing = true;
      if (pendingMarks.size) compositionTarget = editor === source
        ? { start: source.selectionStart } : instantCaret();
      closeInsert();
      schedule();
    });
    editor.addEventListener('compositionend', event => {
      composing = false;
      const target = compositionTarget;
      compositionTarget = null;
      if (target && event.data && pendingMarks.size) {
        if (editor === source) applyPendingSourceText(target.start, source.selectionEnd, event.data);
        else {
          const caret = instantCaret();
          if (caret?.host === target.host && caret.range.endContainer.nodeType === Node.TEXT_NODE &&
              caret.range.endOffset >= event.data.length) {
            const range = caret.range.cloneRange();
            range.setStart(range.endContainer, range.endOffset - event.data.length);
            applyPendingInstantCode(event.data, range, caret.host);
          }
        }
      }
      queueMicrotask(updateInsert);
    });
    editor.addEventListener('keydown', event => {
      if (!event.isComposing && !composing && /^(?:Arrow|Home|End|Page|Escape|Enter)/.test(event.key)) pendingMarks.clear();
    });
    editor.addEventListener('input', () => { updateInsert(); schedule(); updateFind(); });
  }
  document.addEventListener('pointerdown', event => {
    if (emojiTarget && !emojiTarget.button.contains(event.target) && !emojiPicker.contains(event.target)) closeEmoji();
    if (event.target === source || rendered.contains(event.target)) pendingMarks.clear();
    if (!editorMenu.contains(event.target)) closeEditorMenu();
    if (!insertMenu.contains(event.target) && !rendered.contains(event.target) && event.target !== source) closeInsert();
  });
  forcedColors.addEventListener('change', schedule);
  document.addEventListener('selectionchange', schedule);
  document.addEventListener('focusin', schedule);
  const reposition = () => { closeEditorMenu(true); schedule(); };
  canvas.addEventListener('scroll', reposition, { passive: true });
  window.addEventListener('resize', reposition);
  return {
    onKey, runToolbarAction,
    refresh() { schedule(); if (context.id === getDocument().id) updateFind(); },
    revealSource(start, end) {
      source.focus({ preventScroll: true });
      source.setSelectionRange(start, end);
      const rect = sourceRects(start, end)[0];
      const bounds = canvas.getBoundingClientRect();
      if (rect) canvas.scrollTop += rect.top - bounds.top - bounds.height / 3;
    }
  };
}



function buildPrototypeExportHtml(fileName, markdown, escape, images, obsidian) {
  const content = document.createElement('template');
  content.innerHTML = renderPrototypeMarkdown(markdown, '', escape, 0, images, obsidian ? { ...obsidian, exporting: true } : null);
  prototypePopulateFootnotes(content.content);
  prototypePopulateReferenceLinks(content.content);
  prototypePopulateToc(content.content, prototypeDocumentHeadings(content.content));
  const css = [
    ':root { color-scheme: light; color: #20262d; background: #fff; }',
    'body { margin: 0; font: 15px/1.68 "Segoe UI", "Microsoft YaHei", "PingFang SC", sans-serif; }',
    'main { box-sizing: border-box; max-width: 760px; margin: auto; padding: 44px 28px; }',
    'h1, h2, h3, h4, h5, h6 { margin: 1.25em 0 .5em; line-height: 1.3; break-after: avoid; }',
    'h4, h5, h6 { margin: .85em 0 .25em; font-size: 1em; }',
    'h4 { font-weight: 650; } h5 { font-weight: 600; } h6 { font-weight: 550; }',
    'main > :first-child { margin-top: 0; }',
    'p, blockquote, .prototype-md-code, table { margin: .8em 0; }',
    'p, blockquote, td { overflow-wrap: anywhere; }',
    'p { widows: 2; orphans: 2; }',
    '.prototype-md-image { display: block; max-inline-size: 100%; height: auto; }',
    'blockquote { position: relative; padding-inline-start: 1.8rem; color: #4a5662; }',
    'blockquote::before { content: "“"; position: absolute; inset-inline-start: .3rem; inset-block-start: .1rem; color: #536a80; font: 700 22px/1 Georgia, serif; }',
    'blockquote > p:first-child { margin-block-start: 0; }',
    '.prototype-toc { border-inline-start: 1px solid #d6dfe8; padding-inline-start: 12px; }',
    '.prototype-toc ol { margin: 0; padding: 0; list-style: none; }',
    '.prototype-toc li { padding-inline-start: var(--toc-indent, 0px); }',
    '.prototype-toc a { color: #24569c; }',
    '.prototype-footnotes { border-top: 1px solid #d6dfe8; margin-block-start: 1.5em; padding-block-start: .6em; font-size: .92em; }',
    '.prototype-footnotes header { font-weight: 600; }',
    '.prototype-footnotes ol { padding-inline-start: 1.5em; }',
    '.prototype-footnotes li { break-inside: avoid; }',
    '.prototype-footnotes li > p { margin-block: .25em; }',
    '.prototype-footnote-link { color: #24569c; }',
    '.prototype-footnote-back { margin-inline-start: .5em; }',
    '.prototype-math-block { overflow-x: auto; text-align: center; padding-block: .35em; break-inside: avoid; }',
    '.ob-callout { margin-block: .65em; break-inside: avoid; }',
    '.ob-callout-body > p { margin-block: 0; }',
    'hr { border: 0; border-top: 1px solid #d6dfe8; margin: 1.5em 0; }',
    'code, pre { font-family: Consolas, "Cascadia Mono", "Microsoft YaHei", monospace; font-size: .92em; }',
    'code { background: #eef2f6; border-radius: 3px; padding: 0 3px; }',
    '.prototype-md-code { padding: 10px 12px; border: 1px solid #d9e1e9; border-radius: 8px; background: #f6f8fa; }',
    '.prototype-md-code > span { color: #526475; font-size: 11px; }',
    'pre { margin: 4px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; tab-size: 4; }',
    'table { width: 100%; border-collapse: collapse; }',
    'tr { break-inside: avoid; }',
    'th, td { border: 1px solid #d6dfe8; padding: 4px 8px; text-align: start; vertical-align: top; }',
    'th { background: #f1f5f9; font-weight: 600; }',
    '.prototype-md-list { display: flex; align-items: baseline; gap: .55em; padding-inline-start: .8em; }',
    '.prototype-md-list input { margin: 0; }',
    '.prototype-syntax-keyword { color: #74418b; }',
    '.prototype-syntax-string { color: #3e632f; }',
    '.prototype-syntax-number { color: #83521e; }',
    '.prototype-syntax-comment { color: #596575; }',
    '@page { size: A4; margin: 16mm 17mm; }',
    '@media print { main { max-width: none; padding: 0; } body { print-color-adjust: exact; } }'
  ].join('\n');
  return '<!doctype html>\n<html lang="zh-CN"><head><meta charset="utf-8">' +
    '<meta name="viewport" content="width=device-width, initial-scale=1">' +
    '<title>' + escape(fileName) + '</title><style>' + css + '\n' + prototypeObsidianStyles + '</style></head><body><main>' +
    content.innerHTML + '</main></body></html>';
}

function exportPrototypeDocument(format, fileName, markdown, escape, images, obsidian) {
  const baseName = fileName.replace(/\.(md|markdown|txt)$/i, '') || '未命名';
  if (format === 'pdf') {
    const tab = window.open('', '_blank');
    if (!tab) return false;
    tab.opener = null;
    tab.document.open();
    tab.document.write(buildPrototypeExportHtml(baseName, markdown, escape, images, obsidian));
    tab.document.close();
    tab.focus();
    Promise.resolve(tab.document.fonts?.ready).then(() => { if (!tab.closed) tab.print(); });
    return true;
  }

  const html = format === 'html';
  const content = html ? buildPrototypeExportHtml(baseName, markdown, escape, images, obsidian) : markdown;
  const blob = new Blob([content], { type: html ? 'text/html;charset=utf-8' : 'text/markdown;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = baseName + (html ? '.html' : '.md');
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
  return true;
}

function installPrototypeTooltips(app) {
  const tooltip = document.createElement('div');
  tooltip.id = 'prototype-tooltip';
  tooltip.className = 'prototype-tooltip';
  tooltip.setAttribute('role', 'tooltip');
  tooltip.hidden = true;
  app.append(tooltip);

  const namesFromTitle = new WeakSet();
  let anchor;
  let showTimer;
  function adoptTitle(element) {
    if (!(element instanceof HTMLElement)) return;
    const title = element.getAttribute('title');
    if (!title?.trim()) return;
    element.dataset.tooltip = title;
    if (namesFromTitle.has(element) || (!element.hasAttribute('aria-label') && !element.hasAttribute('aria-labelledby') &&
      !element.textContent.trim() && element.matches('button, a, input, select, [role="button"]'))) {
      element.setAttribute('aria-label', title);
      namesFromTitle.add(element);
    }
    element.removeAttribute('title');
    if (element === anchor && !tooltip.hidden) show();
  }

  document.querySelectorAll('[title]').forEach(adoptTitle);

  function hide() {
    window.clearTimeout(showTimer);
    if (anchor) {
      const descriptions = (anchor.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(id => id && id !== tooltip.id);
      if (descriptions.length) anchor.setAttribute('aria-describedby', descriptions.join(' '));
      else anchor.removeAttribute('aria-describedby');
    }
    anchor = null;
    tooltip.hidden = true;
  }

  function show() {
    if (!anchor?.isConnected || !anchor.getClientRects().length || !anchor.dataset.tooltip) {
      hide();
      return;
    }
    const host = anchor.closest('dialog[open]') ?? anchor.closest('#app, #proto-console') ?? app;
    const viewport = app.contains(anchor) ? app.getBoundingClientRect() : document.documentElement.getBoundingClientRect();
    host.append(tooltip);
    tooltip.textContent = anchor.dataset.tooltip;
    tooltip.style.maxWidth = Math.max(0, Math.min(220, viewport.width - 16)) + 'px';
    tooltip.style.left = '0px';
    tooltip.style.top = '0px';
    tooltip.hidden = false;
    const bubble = tooltip.getBoundingClientRect();
    const target = anchor.getBoundingClientRect();
    const x = Math.min(viewport.right - bubble.width - 8, Math.max(viewport.left + 8, (target.left + target.right - bubble.width) / 2));
    const below = target.bottom + 7;
    const y = below + bubble.height <= viewport.bottom - 8 ? below : Math.max(viewport.top + 8, target.top - bubble.height - 7);
    tooltip.style.left = x - bubble.left + 'px';
    tooltip.style.top = y - bubble.top + 'px';

    if ((anchor.getAttribute('aria-label') ?? anchor.textContent.trim()) !== tooltip.textContent) {
      const ids = new Set((anchor.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(Boolean));
      ids.add(tooltip.id);
      anchor.setAttribute('aria-describedby', [...ids].join(' '));
    }
  }

  function start(target, delay) {
    if (target === anchor) return;
    hide();
    if (!target) return;
    anchor = target;
    showTimer = window.setTimeout(show, delay);
  }

  function tooltipTarget(node) {
    return node instanceof Element ? node.closest('[data-tooltip]') : null;
  }

  document.addEventListener('pointerover', event => {
    if (event.pointerType === 'mouse' || event.pointerType === 'pen') start(tooltipTarget(event.target), 300);
  });
  document.addEventListener('pointerout', event => {
    if (anchor?.contains(event.target) && !(event.relatedTarget instanceof Node && anchor.contains(event.relatedTarget))) hide();
  });
  document.addEventListener('focusin', event => {
    if (event.target instanceof Element && event.target.matches(':focus-visible')) start(tooltipTarget(event.target), 120);
  });
  document.addEventListener('focusout', event => {
    if (anchor?.contains(event.target) && !(event.relatedTarget instanceof Node && anchor.contains(event.relatedTarget))) hide();
  });
  document.addEventListener('pointerdown', hide, { capture: true });
  document.addEventListener('keydown', event => { if (event.key === 'Escape') hide(); }, { capture: true });
  document.addEventListener('scroll', hide, { capture: true, passive: true });
  window.addEventListener('resize', hide);

  new MutationObserver(records => {
    for (const record of records) {
      if (record.type === 'attributes') adoptTitle(record.target);
      for (const node of record.addedNodes) {
        if (!(node instanceof HTMLElement)) continue;
        adoptTitle(node);
        node.querySelectorAll('[title]').forEach(adoptTitle);
      }
    }
    if (anchor && !anchor.isConnected) hide();
  }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['title'] });
}
