function prototypeFrontmatter(source) {
  const opening = /^(?:\uFEFF)?---[ \t]*(\r\n|\n|\r)/.exec(source);
  if (!opening) return null;
  const start = opening[0].length;
  const closing = /^(?:---|\.\.\.)[ \t]*(?=\r|\n|$)/m.exec(source.slice(start));
  if (!closing) return null;
  const body = source.slice(start, start + closing.index);
  const end = start + closing.index + closing[0].length;
  return { start, body, end, nextLine: source.slice(0, end).split(/\r\n|\n|\r/).length, eol: opening[1] };
}

function prototypeProperties(source) {
  const metadata = prototypeFrontmatter(source);
  if (!metadata) return null;
  const yaml = prototypeMarkup.parseDocument(metadata.body, { keepSourceTokens: true });
  const invalid = yaml.errors.length > 0 || (yaml.contents !== null && !prototypeMarkup.isMap(yaml.contents));
  const fields = new Map();
  const plainScalar = value => prototypeMarkup.isScalar(value) && value.range && !value.anchor && !value.tag &&
    !/[\r\n]/.test(metadata.body.slice(value.range[0], value.range[1]));
  if (!invalid) for (const pair of yaml.contents?.items ?? []) {
    if (!prototypeMarkup.isScalar(pair.key) || typeof pair.key.value !== 'string') continue;
    const name = pair.key.value;
    if (name === 'litemark_tables') continue;
    const node = pair.value;
    const tags = name === 'tags' && prototypeMarkup.isSeq(node) && !node.anchor && !node.tag &&
      (!node.flow || !/[\r\n]/.test(metadata.body.slice(node.range[0], node.range[1]))) &&
      node.items.every(item => plainScalar(item) && typeof item.value === 'string');
    const type = tags ? 'tags' : plainScalar(node) && ['string', 'boolean', 'number'].includes(typeof node.value) &&
      (typeof node.value !== 'number' || Number.isFinite(node.value)) ? typeof node.value : 'source';
    fields.set(name, { key: pair.key, node, type });
  }
  return { ...metadata, invalid, fields, canAppend: !invalid && !yaml.contents?.flow };
}

function prototypePatchProperty(source, metadata, edits) {
  for (const [from, to, value] of edits.sort((a, b) => b[0] - a[0])) {
    source = source.slice(0, metadata.start + from) + value + source.slice(metadata.start + to);
  }
  return source;
}

function prototypeTagEdits(metadata, field, change) {
  const { node, key } = field;
  const tags = node.items.map(item => item.value);
  if (node.flow) {
    if (typeof change === 'number') tags.splice(change, 1);
    else tags.push(change);
    return [[node.range[0], node.range[1], JSON.stringify(tags)]];
  }
  const token = index => node.srcToken.items[index].start.find(part => part.type === 'seq-item-ind');
  if (typeof change !== 'number') {
    const end = node.items.at(-1).range[2];
    return [[end, end, ' '.repeat(token(0).indent) + '- ' + JSON.stringify(change) + metadata.eol]];
  }
  const item = node.items[change];
  const dash = token(change);
  const suffix = metadata.body.slice(item.range[1], item.range[2]).trim();
  const edits = [[dash.offset - dash.indent, item.range[2],
    suffix ? ' '.repeat(Math.max(1, dash.indent)) + suffix + metadata.eol : '']];
  if (tags.length === 1) {
    const colon = metadata.body.indexOf(':', key.range[1]);
    edits.push([colon + 1, colon + 1, ' []']);
  }
  return edits;
}

function prototypePropertyRows(metadata, { editable = false, sourceAction = false, escape }) {
  const rows = [];
  for (const [name, field] of metadata?.fields ?? []) {
    const label = escape(name);
    let control;
    if (field.type === 'source') {
      control = sourceAction ? '<button type="button" data-property-source>在源码中查看</button>'
        : '<span class="prototype-property-status">复杂属性</span>';
    } else if (field.type === 'tags') {
      control = '<div class="prototype-property-tags">' + field.node.items.map(({ value }, index) =>
        '<span class="prototype-property-tag">' + escape(value) + (editable
          ? '<button type="button" data-remove-tag="' + index + '" aria-label="移除标签 ' + escape(value) + '">×</button>'
          : '') + '</span>'
      ).join('') + (editable ? '<form data-add-tag><input type="text" aria-label="新标签" placeholder="添加标签" required>' +
        '<button type="submit" aria-label="添加标签">＋</button></form>' : '') + '</div>';
    } else if (!editable) {
      control = '<span>' + escape(String(field.node.value)) + '</span>';
    } else {
      const type = { string: 'text', number: 'number', boolean: 'checkbox' }[field.type];
      control = '<input data-property-value aria-label="' + label + '" type="' + type + '"' +
        (type === 'number' ? ' step="any" required' : '') +
        (type === 'checkbox' ? (field.node.value ? ' checked' : '') : ' value="' + escape(String(field.node.value)) + '"') + '>';
    }
    rows.push('<div class="prototype-property-row" data-property="' + label + '"><span class="prototype-property-key">' +
      label + '</span>' + control + '</div>');
  }
  return rows.join('') || '<div class="prototype-property-status">' +
    (metadata?.invalid ? 'YAML 格式有误' : '暂无文档属性') + '</div>';
}

function mountPrototypeProperties(root, { read, write, editSource, editable, expanded, setExpanded, escape }) {
  const metadata = prototypeProperties(read());
  if (!metadata && !editable) return;
  const panel = document.createElement('details');
  panel.className = 'prototype-properties';
  panel.open = expanded ?? Boolean(metadata);
  panel.innerHTML = '<summary>文档属性</summary><div class="prototype-properties-body">' +
    prototypePropertyRows(metadata, { editable, sourceAction: true, escape }) +
    '<div class="prototype-property-actions"><button type="button" data-property-source>编辑 YAML 源码</button></div>' +
    (editable && (!metadata || metadata.canAppend) ? '<details class="prototype-add-property"><summary>添加属性</summary>' +
      '<form data-add-property><input aria-label="属性名" placeholder="属性名" required>' +
      '<select aria-label="属性类型"><option value="string">文本</option><option value="number">数字</option>' +
      '<option value="boolean">布尔值</option><option value="tags">标签列表</option></select>' +
      '<button type="submit">添加</button></form></details>' : '') + '</div>';
  root.prepend(panel);
  panel.addEventListener('toggle', event => { if (event.target === panel) setExpanded(panel.open); });

  function patch(getEdits, redraw = true) {
    const source = read();
    const current = prototypeProperties(source);
    if (!current || current.invalid) return;
    const edits = getEdits(current);
    if (edits?.length) write(prototypePatchProperty(source, current, edits), redraw);
  }
  panel.addEventListener('click', event => {
    const button = event.target.closest('button');
    if (!button) return;
    if (button.hasAttribute('data-property-source')) {
      const current = prototypeProperties(read());
      const field = current?.fields.get(button.closest('[data-property]')?.dataset.property);
      const from = current ? current.start + (field?.key.range[0] ?? 0) : 0;
      const to = current ? current.start + (field?.key.range[1] ?? 0) : 0;
      editSource(from, to);
    } else if (button.dataset.removeTag !== undefined) {
      const name = button.closest('[data-property]').dataset.property;
      patch(current => {
        const field = current.fields.get(name);
        const index = Number(button.dataset.removeTag);
        if (field?.type === 'tags' && index < field.node.items.length) return prototypeTagEdits(current, field, index);
      });
    }
  });
  panel.addEventListener('change', event => {
    const control = event.target;
    if (!control.matches('[data-property-value]') || !control.reportValidity()) return;
    const name = control.closest('[data-property]').dataset.property;
    patch(current => {
      const field = current.fields.get(name);
      const value = control.type === 'checkbox' ? control.checked
        : control.type === 'number' ? control.valueAsNumber : control.value;
      if (field?.type !== typeof value || value === field.node.value) return;
      return [[field.node.range[0], field.node.range[1], JSON.stringify(value)]];
    }, false);
  });
  panel.addEventListener('submit', event => {
    event.preventDefault();
    const form = event.target;
    const input = form.querySelector('input');
    const name = input.value.trim();
    if (!name) return;
    if (form.hasAttribute('data-add-tag')) {
      const key = form.closest('[data-property]').dataset.property;
      patch(current => {
        const field = current.fields.get(key);
        if (field?.type === 'tags' && !field.node.items.some(item => item.value === name)) {
          return prototypeTagEdits(current, field, name);
        }
      });
      root.querySelector('[data-add-tag] input')?.focus({ preventScroll: true });
      return;
    }
    const type = form.querySelector('select').value;
    const source = read();
    const current = prototypeProperties(source);
    if (name === 'litemark_tables' || current?.fields.has(name) || (type === 'tags') !== (name === 'tags')) {
      input.setCustomValidity('请使用未占用的属性名，标签列表使用 tags');
      input.reportValidity();
      input.addEventListener('input', () => input.setCustomValidity(''), { once: true });
      return;
    }
    const value = { string: '""', number: '0', boolean: 'false', tags: '[]' }[type];
    const key = /^[\p{L}_][\p{L}\p{N}_-]*$/u.test(name) && !/^(?:true|false|null)$/i.test(name)
      ? name : JSON.stringify(name);
    const eol = current?.eol ?? (/\r\n|\n|\r/.exec(source)?.[0] ?? '\n');
    const line = key + ': ' + value + eol;
    if (current?.canAppend) {
      write(prototypePatchProperty(source, current, [[current.body.length, current.body.length, line]]));
    } else if (!current) {
      const bom = source.startsWith('\uFEFF') ? '\uFEFF' : '';
      write(bom + '---' + eol + line + '---' + eol + eol + source.slice(bom.length));
    }
  });
}

const prototypeReferenceLink = /(?<![\\[])!?\[(?!\^)(?:\\.|[^[\]\\\r\n])+\](?:\[(?!\^)(?:\\.|[^[\]\\\r\n])*\])?(?![\[(])/;
const prototypeReferenceParts = /^\[((?:\\.|[^[\]\\])+)\](?:\[((?:\\.|[^[\]\\])*)\])?$/;
const prototypeReferenceLabel = /^ {0,3}\[(?!\^)((?:\\.|[^[\]\\])+)\]:[\t ]*(.*)$/;
const prototypeReferenceTitle = /^(?:"((?:\\.|[^"\\])*)"|'((?:\\.|[^'\\])*)'|\(((?:\\.|[^()\\])*)\))$/;
const prototypeReferenceUnescape = value => value.replace(/\\([!-/:-@\[-\x60{-~])/g, '$1');
const prototypeReferenceKey = value => prototypeReferenceUnescape(value).trim().replace(/\s+/g, ' ').toLowerCase();

function prototypeReadReference(lines, index) {
  const definition = prototypeReferenceLabel.exec(lines[index]);
  if (!definition || !definition[1].trim()) return null;
  let last = index;
  const source = definition[2].trim() || (lines[++last] ?? '').trim();
  const destination = /^(?:<((?:\\.|[^<>\\])*)>|([^\s<>]+))(?:[\t ]+(.*))?$/.exec(source);
  if (!destination) return null;
  let title = '';
  if (destination[3]) {
    const match = prototypeReferenceTitle.exec(destination[3].trim());
    if (!match) return null;
    title = match[1] ?? match[2] ?? match[3];
  } else {
    const match = prototypeReferenceTitle.exec((lines[last + 1] ?? '').trim());
    if (match) {
      last++;
      title = match[1] ?? match[2] ?? match[3];
    }
  }
  return {
    key: prototypeReferenceKey(definition[1]),
    href: prototypeReferenceUnescape(destination[1] ?? destination[2]),
    title: prototypeReferenceUnescape(title),
    last
  };
}

function prototypePopulateReferenceLinks(root) {
  const definitions = new Map();
  for (const definition of root.querySelectorAll('template[data-reference-definition]')) {
    const { referenceDefinition: key, referenceHref: href, referenceTitle: title } = definition.dataset;
    if (!definitions.has(key)) definitions.set(key, { href, title });
    definition.remove();
  }
  for (const candidate of root.querySelectorAll('[data-reference-label]')) {
    const { referenceLabel: key, referenceSource: raw } = candidate.dataset;
    const definition = definitions.get(key);
    let allowed = false;
    if (definition?.href) {
      try {
        allowed = ['http:', 'https:', 'mailto:'].includes(new URL(definition.href, 'https://example.invalid/').protocol);
      } catch {}
    }
    if (!allowed) {
      candidate.replaceWith(document.createTextNode(raw));
      continue;
    }
    const link = document.createElement('a');
    link.className = 'doc-link prototype-reference-link';
    link.setAttribute('href', definition.href);
    if (!definition.href.startsWith('#')) {
      link.target = '_blank';
      link.rel = 'noopener noreferrer';
    }
    if (definition.title) link.title = definition.title;
    link.dataset.referenceSource = raw;
    link.contentEditable = 'false';
    link.append(...candidate.childNodes);
    candidate.replaceWith(link);
  }
}

const prototypeFootnoteReference = /(?<![\\[])\[\^[^\s[\]\\]+\]/;
const prototypeFootnoteDefinition = /^ {0,3}\[\^([^\s[\]\\]+)\]:[\t ]*(.*)$/;

function prototypeReadFootnote(lines, index) {
  const definition = prototypeFootnoteDefinition.exec(lines[index]);
  if (!definition) return null;
  const [, label, first] = definition;
  const body = [first];
  let last = index;
  let blankLines = 0;
  for (let row = index + 1; row < lines.length; row++) {
    const line = lines[row];
    if (!line.trim()) {
      blankLines++;
      continue;
    }
    const indented = /^(?: {4}|\t)(.*)$/.exec(line);
    const hardBreak = !blankLines && / {2,}$/.test(lines[last]) &&
      !/^ {0,3}(?:\[[^\]]+\]:|#{1,6}\s|>|\x60{3}|~{3}|[-*_]{3}|[-*+]\s|\d+[.)]\s|\[toc\]|\$\$|\|)/i.test(line);
    if (!indented && !hardBreak) break;
    for (; blankLines; blankLines--) body.push('');
    body.push(indented?.[1] ?? line);
    last = row;
  }
  return { label, last, body: body.join('\n') };
}

function prototypePopulateFootnotes(root) {
  const definitions = new Map();
  for (const template of root.querySelectorAll('template[data-footnote-definition]')) {
    const label = template.dataset.footnoteDefinition.toLowerCase();
    if (!definitions.has(label)) definitions.set(label, template.content);
    template.remove();
  }
  const notes = new Map();
  for (const reference of root.querySelectorAll('[data-footnote-source]')) {
    const raw = reference.dataset.footnoteSource;
    const label = raw.slice(2, -1).toLowerCase();
    const content = definitions.get(label);
    if (!content) {
      reference.replaceWith(document.createTextNode(raw));
      continue;
    }
    if (!notes.has(label)) notes.set(label, { number: notes.size + 1, content, links: [] });
    const note = notes.get(label);
    const link = document.createElement('a');
    link.id = 'footnote-ref-' + note.number + '-' + (note.links.length + 1);
    link.href = '#footnote-' + note.number;
    link.className = 'prototype-footnote-link';
    link.setAttribute('aria-label', '查看脚注 ' + note.number);
    link.title = content.textContent.trim().replace(/\s+/g, ' ').slice(0, 140);
    link.textContent = note.number;
    note.links.push(link.id);

    const marker = document.createElement('sup');
    marker.className = 'prototype-footnote-ref';
    marker.dataset.footnoteSource = raw;
    marker.contentEditable = 'false';
    marker.append(link);
    reference.replaceWith(marker);
  }
  if (!notes.size) return;

  const section = document.createElement('section');
  section.className = 'prototype-footnotes';
  section.setAttribute('aria-label', '脚注');
  const title = document.createElement('header');
  title.textContent = '脚注';
  const list = document.createElement('ol');
  for (const { number, content, links } of notes.values()) {
    const item = document.createElement('li');
    item.id = 'footnote-' + number;
    item.tabIndex = -1;
    item.append(content);
    const last = item.lastElementChild;
    const destination = last?.tagName === 'P' ? last : item;
    links.forEach((id, index) => {
      const link = document.createElement('a');
      link.href = '#' + id;
      link.className = 'prototype-footnote-link prototype-footnote-back';
      link.setAttribute('aria-label', '返回脚注 ' + number + ' 的第 ' + (index + 1) + ' 处引用');
      link.textContent = links.length === 1 ? '↩' : '↩' + (index + 1);
      destination.append(link);
    });
    list.append(item);
  }
  section.append(title, list);
  root.append(section);
}

function prototypeDocumentHeadings(root) {
  return [...root.querySelectorAll('h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]')].map(heading => {
    const label = heading.cloneNode(true);
    label.querySelectorAll('annotation, .prototype-footnote-ref, [aria-hidden="true"]').forEach(node => node.remove());
    return { id: heading.id, level: Number(heading.tagName[1]), text: label.textContent };
  });
}

function prototypePopulateToc(root, headings) {
  const navs = root.querySelectorAll('.prototype-toc');
  if (!navs.length) return;
  const baseline = headings.reduce((level, heading) => Math.min(level, heading.level), 6);
  for (const nav of navs) {
    const list = document.createElement('ol');
    for (const heading of headings) {
      const item = document.createElement('li');
      item.style.setProperty('--toc-indent', Math.max(0, heading.level - baseline) * 12 + 'px');
      const link = document.createElement('a');
      link.href = '#' + heading.id;
      link.textContent = heading.text;
      item.append(link);
      list.append(item);
    }
    nav.replaceChildren(list);
    if (!headings.length) nav.textContent = '暂无标题';
  }
}

const prototypeInlineMath = /(?<![\\$])\$(?![$\s])(?:\\.|[^\\$\r\n\x60])*?(?<!\s)\$(?![\d$])/;

function renderPrototypeMath(tex, raw, display, editRange, escape) {
  let output;
  try {
    output = prototypeMarkup.renderMath(tex, { displayMode: display, output: 'mathml', trust: false, maxExpand: 1000 });
  } catch {
    output = '<code class="prototype-math-error">' + escape(raw) + '</code>';
  }
  if (editRange) {
    const [line, column, length] = editRange;
    output = '<button type="button" contenteditable="false" data-math-edit="' + [line, column, length].join(':') +
      '" data-math-source="' + escape(raw) + '" aria-label="' + escape('编辑公式源码 ' + tex) +
      '" title="编辑公式源码">' + output + '</button>';
  }
  return display ? '<div class="prototype-math-block">' + output + '</div>' : output;
}

function renderPrototypeDisplayMath(lines, index, editable, lineOffset, escape) {
  const opening = /^ {0,3}\$\$(.*)$/.exec(lines[index]);
  if (!opening) return null;
  let last = index;
  let tex = /^\s*(\S.*?)\$\$[\t ]*$/.exec(opening[1])?.[1];
  if (tex === undefined && !opening[1].trim()) {
    while (++last < lines.length && !/^ {0,3}\$\$[\t ]*$/.test(lines[last])) {
      if (/^ {0,3}(?:\x60{3,}|~{3,})/.test(lines[last])) return null;
    }
    if (last < lines.length) tex = lines.slice(index + 1, last).join('\n');
  }
  if (!tex?.trim()) return null;
  const raw = lines.slice(index, last + 1).join('\n');
  const range = editable ? [lineOffset + index, 0, raw.length] : null;
  return { html: renderPrototypeMath(tex, raw, true, range, escape), last };
}
