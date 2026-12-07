import { invoke } from "@tauri-apps/api/core";

export interface DocumentInfo {
  id: number;
  version: number;
  name: string;
  path: string;
  draft: boolean;
  status: DocumentStatus;
  format: {
    bom: boolean;
    lineEnding: "none" | "lf" | "crlf" | "cr" | "mixed";
  };
}

export interface DocumentStatus {
  version: number;
  savedVersion: number;
  characters: number;
  sequence: number;
  conflict: { token: number; ignored: boolean } | null;
}

export interface OpenedDocument extends DocumentInfo {
  kind: "markdown";
  preview: PreviewLayout;
  watchError: string | null;
}

export interface HtmlDocument {
  kind: "html";
  id: number;
  name: string;
  path: string;
}

export interface DocumentTab {
  id: number;
  name: string;
  path: string;
  dirty: boolean;
}

export interface DocumentSelection {
  document: OpenedDocument | HtmlDocument | null;
  tabs: DocumentTab[];
  focusedExisting?: boolean;
  errors?: string[];
  recent?: RecentDocument[];
}

export function completeWindowClose(discard: boolean) {
  return invoke<void>("complete_window_close", { discard });
}

export interface RecentDocument {
  name: string;
  path: string;
}

export interface ComparisonSide {
  firstLine: number;
  lastLine: number;
  content: string;
    source?: string;
}

export interface ConflictView {
  status: DocumentStatus;
  comparison: {
    segments: { current: ComparisonSide; disk: ComparisonSide }[];
    sourceIssue: string | null;
    formatChanged: boolean;
  } | null;
}

export interface PreviewLayout {
  chunks: { firstLine: number; lastLine: number }[];
  anchors: { id: string; chunk: number; line: number; level: number; title: string }[];
  firstHtml: string;
  tableFrontmatter: string;
  frontmatter: string;
  obsidian: boolean;
}

export interface TableSource {
  firstLine: number;
  lastLine: number;
  source: string;
  frontmatter: string;
  obsidian: boolean;
}

export interface InstantPage {
  firstLine: number;
  endLine: number | null;
  lastLine: number;
}

export interface InstantPiece {
  kind: "editable" | "readonly" | "hidden" | "space";
  raw: string;
  html: string | null;
  nestedTables: number;
}

export interface InstantLayout {
  pages: InstantPage[];
  references: { label: string; href: string; title: string }[];
  frontmatter: string;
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

export function openDocument() {
  return invoke<DocumentSelection | null>("open_document");
}

export function newDocument() {
  return invoke<DocumentSelection | null>("new_document");
}

export interface UnsavedDocument {
  id: number;
  version: number;
  name: string;
  draft: boolean;
}

export function listUnsavedDocuments() {
  return invoke<UnsavedDocument[]>("unsaved_documents");
}

export function saveDraft({ id, version }: Pick<DocumentInfo, "id" | "version">) {
  return invoke<DocumentSelection | null>("save_draft", { id, version });
}

export function listRecentDocuments() {
  return invoke<RecentDocument[]>("list_recent_documents");
}

export function openRecentDocument(path: string) {
  return invoke<DocumentSelection>("open_recent_document", { path });
}

export function openDroppedDocument(sequence: number, newWindow: boolean) {
  return invoke<DocumentSelection | null>("open_dropped_document", { sequence, newWindow });
}

export function openInitialDrop() {
  return invoke<DocumentSelection | null>("open_initial_drop");
}

export function setDocumentTabMode(multiple: boolean) {
  return invoke<DocumentTab[]>("set_document_tab_mode", { multiple });
}

export function selectDocumentTab(id: number) {
  return invoke<DocumentSelection>("activate_document_tab", { id });
}

export function closeDocumentTab(id: number, discard = false) {
  return invoke<DocumentSelection | null>("close_document_tab", { id, discard });
}

export function readSource({ id, version }: DocumentInfo) {
  return invoke<string>("document_source", { id, version });
}

export type ExportFormat = "markdown" | "html" | "pdf";

export function exportDocument({ id, version }: DocumentInfo, format: ExportFormat) {
  return invoke<string | null>("export_document", { id, version, format });
}

export function readTableSource({ id, version }: DocumentInfo, index: number) {
  return invoke<TableSource>("document_table", { id, version, index });
}

export function planTableInsertion({ id, version }: DocumentInfo, edit: TextEdit, line: number) {
  return invoke<{ index: number; frontmatter: string }>("document_table_insertion", { id, version, edit, line });
}

export function readSearchHtml({ id, version }: DocumentInfo) {
  return invoke<string>("document_search_html", { id, version });
}

export function readPreview({ id, version }: DocumentInfo, obsidian: boolean) {
  return invoke<PreviewLayout>("document_preview", { id, version, obsidian });
}

export function readOutline({ id, version }: DocumentInfo) {
  return invoke<PreviewLayout["anchors"]>("document_outline", { id, version });
}

export function readInstantLayout({ id, version }: DocumentInfo, obsidian: boolean) {
  return invoke<InstantLayout>("instant_layout", { id, version, obsidian });
}

export function readInstantPage({ id, version }: DocumentInfo, { firstLine, endLine }: InstantPage) {
  return invoke<InstantPiece[]>("instant_page", { id, version, firstLine, endLine });
}

export function readPreviewChunk({ id, version }: DocumentInfo, chunk: number) {
  return invoke<string>("preview_chunk", { id, version, chunk });
}

export function submitEdits({ id, version }: DocumentInfo, edits: TextEdit[]) {
  return invoke<DocumentStatus>("apply_source_edits", { id, version, edits });
}

export function readDiskStatus(id: number) {
  return invoke<DocumentStatus>("document_disk_status", { id });
}

export function saveDocument({ id, version }: Pick<DocumentInfo, "id" | "version">, overwrite?: number, background = false) {
  return invoke<{
    status: DocumentStatus;
    outcome: "saved" | "unchanged" | "conflict" | "versionChanged" | "staleComparison";
  }>("save_document", { id, version, overwrite, background });
}

export function compareExternal(id: number, readable: boolean) {
  return invoke<ConflictView>("compare_external_change", { id, readable });
}

export function ignoreExternal(id: number, token: number) {
  return invoke<DocumentStatus>("ignore_external_change", { id, token });
}

export function reloadExternal(id: number, version: number, token: number) {
  return invoke<{ status: DocumentStatus; document: OpenedDocument | null }>("reload_external_change", { id, version, token });
}

export function saveConflictCopy({ id, version }: DocumentInfo) {
  return invoke<string | null>("save_conflict_copy", { id, version });
}

export function openPreviewLink(url: string) {
  return invoke<void>("open_preview_link", { url });
}
