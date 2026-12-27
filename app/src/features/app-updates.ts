import { Channel, invoke } from "@tauri-apps/api/core";
import type { AppUpdateMode } from "../bridge/document-core";
import { openPreviewLink } from "../bridge/documents";

interface AppUpdate {
  version: string;
  notes: string | null;
  download_url?: string;
}

interface DownloadProgress {
  downloaded: number;
  total: number | null;
}

type Phase = "idle" | "checking" | "available" | "downloading" | "downloaded" | "installing";

const labels: Record<Phase, string> = {
  idle: "检查更新",
  checking: "检查中…",
  available: "下载更新",
  downloading: "下载中…",
  downloaded: "安装并重启",
  installing: "正在安装…",
};

export function bindAppUpdates(mode: AppUpdateMode, installUpdate: () => Promise<void>, checkOnLaunch = false): void {
  const dialog = document.querySelector<HTMLDialogElement>("#about-dialog")!;
  const action = dialog.querySelector<HTMLButtonElement>("#about-update-action")!;
  const close = dialog.querySelector<HTMLButtonElement>("#about-close")!;
  const status = dialog.querySelector<HTMLElement>("#about-update-status")!;
  const info = dialog.querySelector<HTMLElement>("#about-update-info")!;
  const notes = dialog.querySelector<HTMLElement>("#about-update-notes")!;
  const progress = dialog.querySelector<HTMLProgressElement>("#about-update-progress")!;
  let phase: Phase = "idle";
  let update: AppUpdate | null = null;

  function show(next: Phase, message = ""): void {
    phase = next;
    status.textContent = message;
    status.title = message;
    notes.textContent = update?.notes?.trim() ?? "";
    info.hidden = !notes.textContent;
    action.textContent = labels[next];
    action.removeAttribute("title");
    action.setAttribute("aria-disabled", String(next === "checking" || next === "downloading" || next === "installing"));
    progress.hidden = next !== "downloading" || mode !== "installer";
    close.disabled = next === "installing";
  }

  function describe(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  async function check(background = false): Promise<void> {
    update = null;
    show("checking");
    try {
      update = await invoke<AppUpdate | null>(mode === "portable" ? "check_portable_update" : "check_app_update");
      if (update) {
        show("available", `发现新版本 ${update.version}。`);
        if (background) {
          const about = document.querySelector<HTMLButtonElement>("#open-about")!;
          about.textContent = "有更新";
          about.title = `关于 JustMD · 发现新版本 ${update.version}`;
        }
      } else {
        show("idle");
        if (!background) action.textContent = "已是最新版本";
      }
    } catch (error) {
      show("idle", background ? "" : describe(error));
      if (background) return;
      action.textContent = "检查失败，重试";
      action.title = describe(error);
    }
  }

  async function download(): Promise<void> {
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
  }

  async function downloadPortable(): Promise<void> {
    const url = update?.download_url;
    if (!url) return;
    show("downloading", "正在打开浏览器…");
    try {
      await openPreviewLink(url);
      show("available", `已在浏览器中打开 ${update?.version} 单文件版下载。`);
    } catch (error) {
      show("available", describe(error));
    }
  }

  async function install(): Promise<void> {
    show("installing", "正在准备安装…");
    try {
      await installUpdate();
    } catch (error) {
      show("downloaded", describe(error));
    }
  }

  action.hidden = false;
  if (checkOnLaunch) void check(true);
  action.addEventListener("click", () => {
    if (phase === "idle") void check();
    else if (phase === "available") void (mode === "portable" ? downloadPortable() : download());
    else if (phase === "downloaded") void install();
  });
  dialog.addEventListener("cancel", (event) => {
    if (phase === "installing") event.preventDefault();
  });
}
