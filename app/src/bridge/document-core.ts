import { invoke } from "@tauri-apps/api/core";

interface DocumentCoreStatus {
  core: string;
  version: string;
  app_updates: boolean;
  windows: boolean;
}

export function getDocumentCoreStatus(): Promise<DocumentCoreStatus> {
  return invoke("document_core_status");
}
