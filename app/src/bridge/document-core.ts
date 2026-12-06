import { invoke } from "@tauri-apps/api/core";

export type AppUpdateMode = "installer" | "portable";

interface DocumentCoreStatus {
  core: string;
  version: string;
  app_updates: AppUpdateMode | null;
  windows: boolean;
}

export function getDocumentCoreStatus(): Promise<DocumentCoreStatus> {
  return invoke("document_core_status");
}
