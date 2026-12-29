// Only this bundle is injected into WKContentWorld.defaultClientWorld.
// The attachment markup lives in the page, with scripts and network disabled.
declare global {
  interface Window {
    justmdShared?: boolean;
    webkit: { messageHandlers: { justmd: {
      postMessage: (value: unknown) => Promise<unknown>;
    } } };
  }
}

if (window.justmdShared) {
  // This sheet has a native Done button and no document picker. Keep the
  // header grid intact when hiding the application's Back button.
  document.getElementById("back")!.style.visibility = "hidden";
  document.getElementById("open-file")!.hidden = true;
}

export function invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  return window.webkit.messageHandlers.justmd.postMessage({ command, args }) as Promise<T>;
}

export async function listen(event: string, callback: () => void): Promise<() => void> {
  window.addEventListener(event, callback);
  return () => window.removeEventListener(event, callback);
}
