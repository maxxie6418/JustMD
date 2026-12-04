import hljs from "highlight.js/lib/core";
import javascript from "highlight.js/lib/languages/javascript";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import css from "highlight.js/lib/languages/css";
import json from "highlight.js/lib/languages/json";
import bash from "highlight.js/lib/languages/bash";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import markdown from "highlight.js/lib/languages/markdown";
import yaml from "highlight.js/lib/languages/yaml";

for (const [name, parser] of Object.entries({ javascript, typescript, xml, css, json, bash, python, rust, markdown, yaml })) {
  hljs.registerLanguage(name, parser);
}

export function highlight(language: string, code: HTMLElement): void {
  if (hljs.getLanguage(language)) code.innerHTML = hljs.highlight(code.textContent, { language, ignoreIllegals: true }).value;
}
