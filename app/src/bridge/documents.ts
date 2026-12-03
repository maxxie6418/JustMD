import { invoke } from "@tauri-apps/api/core";

export interface DocumentInfo {
  id: number;
  version: number;
  name: string;
  path: string;
  format: {
    bom: boolean;
    lineEnding: "none" | "lf" | "crlf" | "cr" | "mixed";
  };
}

export interface PreviewLayout {
  chunks: { firstLine: number; lastLine: number }[];
  anchors: { id: string; chunk: number }[];
  firstHtml: string;
}

export interface TextPoint {
  line: number;
  column: number;
}

export interface TextEdit {
  from: TextPoint;
  to: TextPoint;
  insert: string;
}

export function openMarkdown() {
  return invoke<(DocumentInfo & { preview: PreviewLayout }) | null>("open_markdown");
}

export function readSource({ id, version }: DocumentInfo) {
  return invoke<string>("document_source", { id, version });
}

export function readPreview({ id, version }: DocumentInfo) {
  return invoke<PreviewLayout>("document_preview", { id, version });
}

export function readPreviewChunk({ id, version }: DocumentInfo, chunk: number) {
  return invoke<string>("preview_chunk", { id, version, chunk });
}

export function submitEdits({ id, version }: DocumentInfo, edits: TextEdit[]) {
  return invoke<number>("apply_source_edits", { id, version, edits });
}

export function openPreviewLink(url: string) {
  return invoke<void>("open_preview_link", { url });
}
