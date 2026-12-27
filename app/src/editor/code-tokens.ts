const common = /\/\/[^\n]*|\/\*[\s\S]*?\*\//.source;
const grammars = [
  {
    languages: "js javascript jsx ts typescript tsx rust rs c cpp java go",
    comment: common,
    words: "as async await bool break case catch class const continue default else enum export extends false fn for from func function if impl import in interface let match mod mut new null number of package pub return self static str string struct super switch this throw trait true try type undefined use var void while yield",
  },
  {
    languages: "py python bash sh shell ps1 powershell yaml yml",
    comment: /#[^\n]*/.source,
    words: "and as async await break case class def do done elif else except export false fi finally for from if import in is lambda let match None null or raise return then true True False try while with yield",
  },
  { languages: "json jsonc", comment: common, words: "true false null" },
  { languages: "html xml markdown md", comment: /<!--[\s\S]*?-->/.source, words: "" },
];

const patterns = new Map(grammars.flatMap(({ languages, comment, words }) => {
  const strings = /"(?:\\.|[^"\\\r\n])*"|'(?:\\.|[^'\\\r\n])*'|\x60(?:\\.|[^\x60\\])*\x60/.source;
  const numbers = /\b(?:0[xX][\da-fA-F]+|\d+(?:\.\d+)?)\b/.source;
  const keywords = words ? "|(?<keyword>\\b(?:" + words.replaceAll(" ", "|") + ")\\b)" : "";
  const pattern = new RegExp("(?<comment>" + comment + ")|(?<string>" + strings + ")|(?<number>" + numbers + ")" + keywords, "g");
  return languages.split(" ").map((language) => [language, pattern] as const);
}));

export function codeTokens(source: string, language: string): { from: number; to: number; className: string }[] {
  const pattern = patterns.get(language.toLowerCase());
  if (!pattern) return [];
  return Array.from(source.matchAll(pattern), (match) => {
    const kind = Object.keys(match.groups!).find((key) => match.groups![key] !== undefined);
    return { from: match.index, to: match.index + match[0].length, className: "syntax-" + kind };
  });
}

export function highlightCode(code: HTMLElement, language: string): void {
  const source = code.textContent ?? "";
  const tokens = codeTokens(source, language);
  if (!tokens.length) return;
  const content = document.createDocumentFragment();
  let previous = 0;
  for (const { from, to, className } of tokens) {
    const span = document.createElement("span");
    span.className = className;
    span.textContent = source.slice(from, to);
    content.append(source.slice(previous, from), span);
    previous = to;
  }
  content.append(source.slice(previous));
  code.replaceChildren(content);
}
