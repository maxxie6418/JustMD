/* Optional Obsidian Markdown rendering for the offline prototype. */
const prototypeObsidianInlinePattern = /(?<![\\!])!?\[\[(?:\\.|[^\]\\\r\n])+\]\]|(?<!\\)(?:==[^\r\n]+?==|%%[^\r\n]*?%%|(?:^|[\t ])\^[a-zA-Z0-9-]+$)|(?<![\p{L}\p{N}_\/\\])#[\p{L}\p{N}_\p{Extended_Pictographic}-][\p{L}\p{N}_\p{Extended_Pictographic}\/-]*/u;
const prototypeObsidianWiki = /^(!?)\[\[((?:\\.|[^\]\\\r\n])+)\]\]$/;
const prototypeObsidianCallout = /^ {0,3}>[\t ]*\[!([a-z][a-z0-9-]*)\]([+-])?(?:[\t ]+(.*))?$/i;
const prototypeObsidianHeading = /^ {0,3}(#{1,6})[\t ]+(.+?)\s*$/;
const prototypeObsidianBlockId = /(?:^|[\t ])\^([a-zA-Z0-9-]+)$/;

const prototypeObsidianStyles = [
  '.ob-link { color: var(--primary, #2563eb); text-decoration: underline; text-underline-offset: 2px; }',
  '.ob-link:focus-visible { outline: 1px solid currentColor; border-radius: 3px; }',
  '.ob-highlight { color: inherit; background: color-mix(in srgb, var(--ob-highlight, #f2b535) 35%, transparent); border-radius: 2px; padding-inline: 1px; }',
  '.ob-tag { color: var(--primary, #2563eb); background: color-mix(in srgb, currentColor 8%, transparent); border-radius: 4px; padding-inline: .25em; }',
  '.ob-callout, .ob-embed { --ob-color: var(--primary, #2563eb); box-sizing: border-box; border: 1px solid color-mix(in srgb, var(--ob-color) 28%, transparent); border-radius: 8px; padding: .65em .85em; background: color-mix(in srgb, var(--ob-color) 7%, transparent); }',
  '.ob-callout[data-ob-tone="info"] { --ob-color: #0e7490; }',
  '.ob-callout[data-ob-tone="success"] { --ob-color: #16825b; }',
  '.ob-callout[data-ob-tone="warning"] { --ob-color: #bc710d; }',
  '.ob-callout[data-ob-tone="danger"] { --ob-color: #ca4545; }',
  '.ob-callout[data-ob-tone="special"] { --ob-color: #8056bc; }',
  '.ob-callout-title { font-weight: 650; }',
  '.ob-callout-icon { display: inline-grid; place-items: center; inline-size: 1.25em; block-size: 1.25em; margin-inline-end: .45em; border: 1px solid currentColor; border-radius: 5px; color: var(--ob-color); font: 700 .82em/1 system-ui, sans-serif; vertical-align: .1em; }',
  '.ob-callout summary { cursor: pointer; }',
  '.ob-callout-body, .ob-embed-body { display: grid; gap: .45em; margin-block-start: .4em; }',
  '.ob-callout-body:empty { display: none; }',
  '.ob-embed-body { overflow-wrap: anywhere; }',
  '.ob-embed-unavailable { font-size: .9em; color: var(--muted-foreground, #636a76); }'
].join('\n');

function parsePrototypeWiki(token) {
  const match = prototypeObsidianWiki.exec(token);
  if (!match) return null;
  const text = match[2].replaceAll('\\|', '|');
  const split = text.indexOf('|');
  const target = (split < 0 ? text : text.slice(0, split)).trim();
  if (!target) return null;
  const hash = target.indexOf('#');
  return {
    embed: Boolean(match[1]),
    file: (hash < 0 ? target : target.slice(0, hash)).trim(),
    anchor: hash < 0 ? '' : target.slice(hash + 1).trim(),
    alias: split < 0 ? '' : text.slice(split + 1).trim(),
    target
  };
}

function prototypeObsidianAttribute(value, escape) {
  return escape(value).replaceAll('"', '&quot;');
}

function prototypeObsidianLink(link, token, escape, options, label = link.alias || link.target) {
  const attributes = ' class="ob-link" data-ob-doc="' + prototypeObsidianAttribute(options.id, escape) +
    '" data-ob-source="' + prototypeObsidianAttribute(token, escape) + '" contenteditable="false"';
  return options.exporting ? '<span' + attributes + '>' + escape(label) + '</span>'
    : '<a href="#"' + attributes + '>' + escape(label) + '</a>';
}

function prototypeObsidianImage(link, token, escape, images, options) {
  if (!link.embed || link.anchor || !link.file) return null;
  const image = images?.get(prototypeImageReference(link.file)) ?? options.resolveImage?.(link.file, options.id, options.exporting);
  if (!image) return null;
  const size = /^([1-9]\d{0,3})(?:x([1-9]\d{0,3}))?$/.exec(link.alias);
  const dimensions = size ? ' width="' + size[1] + '"' + (size[2] ? ' height="' + size[2] + '"' : '') : '';
  return '<img class="prototype-md-image" src="' + prototypeObsidianAttribute(image, escape) + '" alt="' + prototypeObsidianAttribute(link.file, escape) +
    '" data-ob-source="' + prototypeObsidianAttribute(token, escape) + '" contenteditable="false"' + dimensions + '>';
}

function renderPrototypeObsidianInline(token, inline, escape, options, images) {
  if (token.startsWith('[[') || token.startsWith('![[')) {
    const link = parsePrototypeWiki(token);
    if (!link) return escape(token);
    return prototypeObsidianImage(link, token, escape, images, options) ?? prototypeObsidianLink(link, token, escape, options);
  }
  if (token.startsWith('==')) {
    const highlight = token.slice(2, -2);
    const colors = { '🔴': '#df635c', '🟠': '#eb8b45', '🟡': '#f2b535', '🟢': '#56b67e', '🔵': '#62a4e6', '🟣': '#b28aee' };
    const first = Array.from(highlight)[0];
    const color = colors[first];
    const style = color ? ' style="--ob-highlight:' + color + '" data-ob-color="' + first + '"' : '';
    return '<mark class="ob-highlight"' + style + '>' + inline(color ? highlight.slice(first.length) : highlight) + '</mark>';
  }
  if (token.startsWith('%%')) {
    return '<span hidden contenteditable="false" data-ob-source="' + prototypeObsidianAttribute(token, escape) + '"></span>';
  }
  const blockId = prototypeObsidianBlockId.exec(token);
  if (blockId) {
    return '<span hidden contenteditable="false" data-ob-block="' + blockId[1] + '" data-ob-source="' + prototypeObsidianAttribute(token, escape) + '"></span>';
  }
  if (token.startsWith('#')) {
    return /^#\d+$/.test(token) ? escape(token) : '<span class="ob-tag">' + escape(token) + '</span>';
  }
  return null;
}

function findPrototypeObsidianAnchor(markdown, name) {
  const lines = markdown.split(/\r\n|\n|\r/);
  let first = 0;
  let last = lines.length;
  if (!name) return { first, last, lines };
  let fence = null;
  let comment = false;
  let level = 7;
  let found = false;
  const yaml = lines[0]?.replace(/^\uFEFF/, '') === '---' ? lines.indexOf('---', 1) : -1;
  const headings = name.toLowerCase().split('#').filter(Boolean);
  const parents = [];
  for (let index = yaml + 1; index < lines.length; index++) {
    const line = lines[index].replace(/^\uFEFF/, '');
    if (comment) {
      if (/(?<!\\)%%/.test(line)) comment = false;
      continue;
    }
    if (fence) {
      if (fence.test(line)) fence = null;
      continue;
    }
    const opening = /^ {0,3}([\x60]{3,}|~{3,})/.exec(line);
    if (opening) {
      fence = new RegExp('^ {0,3}' + opening[1][0] + '{' + opening[1].length + ',}[\\t ]*$');
      continue;
    }
    if (/^[\t ]*%%/.test(line)) {
      comment = !/^[\t ]*%%.*?(?<!\\)%%/.test(line);
      continue;
    }
    if (name.startsWith('^') && prototypeObsidianBlockId.exec(line)?.[1] === name.slice(1)) {
      let previous = index;
      if (line.trim() === name) {
        while (previous > 0 && (!lines[previous].trim() || previous === index)) previous--;
      }
      return { first: previous, last: previous + 1, lines };
    }
    const heading = prototypeObsidianHeading.exec(line);
    if (!heading) continue;
    const depth = heading[1].length;
    if (found && depth <= level) { last = index; break; }
    const title = heading[2].replace(/[\t ]+#+$/, '').trim().toLowerCase();
    while (parents.at(-1)?.depth >= depth) parents.pop();
    parents.push({ depth, title });
    if (!found && !name.startsWith('^') && headings.length && headings.every((part, index) =>
      part.trim() === parents[parents.length - headings.length + index]?.title)) {
      first = index;
      level = depth;
      found = true;
    }
  }
  return found ? { first, last, lines } : null;
}

const standardPrototypeCallouts = {
  note: ['note', 'i'], tip: ['success', '✦'], important: ['special', '◆'],
  warning: ['warning', '!'], caution: ['danger', '×']
};

function renderPrototypeCallout(lines, index, inline, escape, images, options, depth) {
  const callout = prototypeObsidianCallout.exec(lines[index]);
  const standard = callout && Object.hasOwn(standardPrototypeCallouts, callout[1].toLowerCase());
  if (callout && depth < 8 && (options || (standard && !callout[2]))) {
    const [, kind, fold, title] = callout;
    const type = kind.toLowerCase();
    const group = (!options && standard ? standardPrototypeCallouts[type][0] : null) ?? [
      ['info', 'info|abstract|summary|tldr|todo'],
      ['success', 'tip|hint|important|success|check|done'],
      ['warning', 'warning|caution|attention|question|help|faq'],
      ['danger', 'danger|error|failure|fail|missing|bug'],
      ['special', 'example|quote|cite']
    ].find(([, names]) => names.split('|').includes(type))?.[0] ?? 'note';
    const body = [];
    let last = index;
    let quoted;
    while ((quoted = /^ {0,3}>[\t ]?(.*)$/.exec(lines[last + 1] ?? ''))) {
      body.push(quoted[1]);
      last++;
    }
    const name = title || type.charAt(0).toUpperCase() + type.slice(1);
    const container = fold ? 'details' : 'aside';
    const header = fold ? 'summary' : 'div';
    const icon = standard ? standardPrototypeCallouts[type][1]
      : { info: 'i', success: '✓', warning: '!', danger: '×', special: '◆', note: 'i' }[group];
    const html = '<' + container + ' class="ob-callout" data-ob-tone="' + group + '" contenteditable="false"' +
      (fold === '+' ? ' open' : '') + '><' + header + ' class="ob-callout-title">' +
      '<span class="ob-callout-icon" aria-hidden="true">' + icon + '</span>' + inline(name) + '</' + header +
      '><div class="ob-callout-body">' + renderPrototypeMarkdown(body.join('\n'), '', escape, 0, images,
        options, true, depth + 1) + '</div></' + container + '>';
    return { html, last };
  }
  return null;
}

function renderPrototypeObsidianBlock(lines, index, inline, escape, images, options) {
  const line = lines[index].replace(/^\uFEFF/, '');
  if (/^[\t ]*%%/.test(line)) {
    const opening = line.indexOf('%%');
    let last = index;
    let closing = /(?<!\\)%%/.exec(line.slice(opening + 2));
    let suffix = closing ? line.slice(opening + 2 + closing.index + 2) : '';
    while (!closing && ++last < lines.length) {
      closing = /(?<!\\)%%/.exec(lines[last]);
      if (closing) suffix = lines[last].slice(closing.index + 2);
    }
    const html = suffix.trim() ? '<p contenteditable="false">' + inline(suffix) + '</p>' : '';
    return { html, last };
  }
  const token = line.trim();
  const link = parsePrototypeWiki(token);
  if (!link?.embed) return null;
  const media = prototypeObsidianImage(link, token, escape, images, options);
  if (media) return null; // The inline renderer supplies the responsive image.
  const note = options.resolve(link.file, options.id);
  const section = note && !options.ancestors.includes(note.id) && options.ancestors.length < 4
    ? findPrototypeObsidianAnchor(note.markdown, link.anchor) : null;
  const content = section
    ? renderPrototypeMarkdown(section.lines.slice(section.first, section.last).join('\n'), '', escape,
      section.first, note.images, { ...options, id: note.id, ancestors: [...options.ancestors, note.id], fragment: true })
    : '<span class="ob-embed-unavailable" title="请打开对应笔记或附件">' +
      escape(note && options.ancestors.includes(note.id) ? '循环嵌入' : '嵌入内容不可用') + '</span>';
  return {
    last: index,
    html: '<section class="ob-embed" contenteditable="false">' + prototypeObsidianLink(link, token, escape, options) +
      '<div class="ob-embed-body">' + content + '</div></section>'
  };
}
