import { invoke } from "@tauri-apps/api/core";

export interface DocumentInfo {
  id: number;
  version: number;
  name: string;
  path: string;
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
  errors?: string[];
  recent?: RecentDocument[];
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

export function listRecentDocuments() {
  return invoke<RecentDocument[]>("list_recent_documents");
}

export function openRecentDocument(path: string) {
  return invoke<DocumentSelection>("open_recent_document", { path });
}

export function openDroppedDocument(sequence: number) {
  return invoke<DocumentSelection>("open_dropped_document", { sequence });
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

export function readPreview({ id, version }: DocumentInfo) {
  return invoke<PreviewLayout>("document_preview", { id, version });
}

export function readInstantLayout({ id, version }: DocumentInfo) {
  return invoke<InstantLayout>("instant_layout", { id, version });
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

export function saveDocument({ id, version }: DocumentInfo, overwrite?: number) {
  return invoke<{
    status: DocumentStatus;
    outcome: "saved" | "unchanged" | "conflict" | "versionChanged" | "staleComparison";
  }>("save_document", { id, version, overwrite });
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
