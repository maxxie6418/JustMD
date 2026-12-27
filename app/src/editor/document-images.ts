import { invoke } from "@tauri-apps/api/core";

export class DocumentImages {
  private readonly cache = new Map<string, Promise<string | null>>();

  constructor(private readonly id: number) {}

  load(path: string, source?: string): Promise<string | null> {
    if (!path || /^(?:[a-z][a-z\d+.-]*:|[/\\])/i.test(path)) return Promise.resolve(null);
    const key = (source ?? "") + "\0" + path;
    let request = this.cache.get(key);
    if (!request) {
      request = invoke<string | null>("document_image", { id: this.id, path, source })
        .catch(() => null);
      this.cache.set(key, request);
      if (this.cache.size > 24) this.cache.delete(this.cache.keys().next().value!);
      void request.then((src) => { if (!src && this.cache.get(key) === request) this.cache.delete(key); });
    }
    return request;
  }

  decorate(root: HTMLElement, source?: string): void {
    for (const image of root.querySelectorAll<HTMLImageElement>("img[src]")) {
      const path = image.getAttribute("src")!;
      if (!/^(?:https?:|data:)/i.test(path)) {
        image.removeAttribute("src");
        this.set(image, path, source);
      }
    }
  }

  set(image: HTMLImageElement, path: string, source?: string): void {
    void this.load(path, source).then((url) => {
      if (url) image.src = url;
    });
  }

  nodeView(path: string, alt?: string, title?: string) {
    const image = document.createElement("img");
    image.alt = alt ?? "";
    if (title) image.title = title;
    if (/^(?:https?:|data:)/i.test(path)) image.src = path;
    else this.set(image, path);
    return { dom: image, ignoreMutation: () => true };
  }
}
