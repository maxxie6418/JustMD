import { invoke } from "@tauri-apps/api/core";

interface DocumentCoreStatus {
  core: string;
  version: string;
}

export function getDocumentCoreStatus(): Promise<DocumentCoreStatus> {
  return invoke("document_core_status");
}
