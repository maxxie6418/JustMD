import { Channel, invoke } from "@tauri-apps/api/core";

interface AppUpdate {
  version: string;
  notes: string | null;
}

interface DownloadProgress {
  downloaded: number;
  total: number | null;
}

type Phase = "idle" | "checking" | "available" | "downloading" | "downloaded" | "installing";

export function bindAppUpdates(version: string, closeMenus: () => void, installUpdate: () => Promise<void>): void {
  const openButton = document.querySelector<HTMLButtonElement>("#check-app-update")!;
  const dialog = document.querySelector<HTMLDialogElement>("#app-update")!;
  const status = dialog.querySelector<HTMLElement>("#app-update-status")!;
  const notes = dialog.querySelector<HTMLElement>("#app-update-notes")!;
  const progress = dialog.querySelector<HTMLProgressElement>("#app-update-progress")!;
  const recheck = dialog.querySelector<HTMLButtonElement>("#app-update-recheck")!;
  const download = dialog.querySelector<HTMLButtonElement>("#app-update-download")!;
  const install = dialog.querySelector<HTMLButtonElement>("#app-update-install")!;
  const close = dialog.querySelector<HTMLButtonElement>("#app-update-close")!;
  dialog.querySelector("#app-update-version")!.textContent = `当前版本 ${version}`;
  let phase: Phase = "idle";
  let update: AppUpdate | null = null;

  function show(next: Phase, message: string): void {
    phase = next;
    status.textContent = message;
    notes.textContent = update?.notes ?? "";
    notes.hidden = !notes.textContent;
    recheck.disabled = next === "checking" || next === "downloading" || next === "installing";
    download.hidden = next !== "available";
    progress.hidden = next !== "downloading";
    install.hidden = next !== "downloaded";
    close.disabled = next === "installing";
    if (dialog.open && document.activeElement instanceof HTMLButtonElement
      && (document.activeElement.hidden || document.activeElement.disabled)) {
      close.focus();
    }
  }

  function describe(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  async function check(): Promise<void> {
    update = null;
    show("checking", "正在检查更新…");
    try {
      update = await invoke<AppUpdate | null>("check_app_update");
      if (update) show("available", `发现新版本 ${update.version}。`);
      else show("idle", "当前已是最新版本。");
    } catch (error) {
      show("idle", describe(error));
    }
  }

  openButton.hidden = false;
  openButton.addEventListener("click", () => {
    closeMenus();
    dialog.showModal();
    if (phase === "idle") void check();
  });
  recheck.addEventListener("click", () => { void check(); });
  download.addEventListener("click", async () => {
    progress.removeAttribute("value");
    show("downloading", `正在下载 ${update?.version}…`);
    const onProgress = new Channel<DownloadProgress>();
    onProgress.onmessage = ({ downloaded, total }) => {
      if (total) {
        progress.max = total;
        progress.value = downloaded;
      }
    };
    try {
      await invoke("download_app_update", { onProgress });
      show("downloaded", `${update?.version} 已下载并通过验证。`);
    } catch (error) {
      show("available", describe(error));
    }
  });
  install.addEventListener("click", async () => {
    show("installing", "正在准备安装…");
    try {
      await installUpdate();
    } catch (error) {
      show("downloaded", describe(error));
    }
  });
  dialog.addEventListener("cancel", (event) => {
    if (phase === "installing") event.preventDefault();
  });
}
