export function bindFileExportMenu(root: HTMLDetailsElement): void {
  const branch = root.querySelector<HTMLElement>(".file-exports")!;
  const trigger = branch.querySelector<HTMLButtonElement>("#file-export-trigger")!;
  const menu = branch.querySelector<HTMLElement>("#file-export-menu")!;
  const options = () => [...menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled):not([hidden])")];

  function position(): void {
    if (menu.hidden) return;
    const row = branch.getBoundingClientRect();
    const right = innerWidth - row.right - 6;
    const left = row.left - 6;
    const opensRight = right >= 136 || right >= left;
    const width = Math.min(136, Math.max(96, opensRight ? right : left));
    const x = opensRight ? Math.min(row.right, innerWidth - width - 6) : Math.max(6, row.left - width);
    branch.dataset.side = opensRight ? "right" : "left";
    menu.style.width = width + "px";
    menu.style.left = x - row.left + "px";
    const y = Math.max(6, Math.min(row.top, innerHeight - menu.offsetHeight - 6));
    menu.style.top = y - row.top + "px";
  }

  function show(focus = false): void {
    if (!options().length) return;
    menu.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    position();
    if (focus) options()[0]?.focus({ preventScroll: true });
  }

  function close(): void {
    menu.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
  }

  branch.addEventListener("pointerenter", (event) => { if (event.pointerType !== "touch") show(); });
  branch.addEventListener("pointerleave", () => { if (!menu.contains(document.activeElement)) close(); });
  branch.addEventListener("focusout", (event) => {
    if (!branch.contains(event.relatedTarget as Node | null) && !branch.matches(":hover")) close();
  });
  trigger.addEventListener("click", (event) => show(event.detail === 0));
  root.addEventListener("toggle", () => { if (!root.open) close(); });
  window.addEventListener("resize", position);
  branch.addEventListener("keydown", (event) => {
    if (event.target === trigger && (event.key === "ArrowRight" || event.key === "ArrowDown")) {
      event.preventDefault();
      show(true);
    } else if (!menu.hidden && (event.key === "ArrowLeft" || event.key === "Escape")) {
      event.preventDefault();
      event.stopPropagation();
      trigger.focus({ preventScroll: true });
      close();
    } else if (!menu.hidden && menu.contains(event.target as Node) && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      const items = options();
      if (!items.length) return;
      const index = items.indexOf(document.activeElement as HTMLButtonElement);
      items[(index + items.length + (event.key === "ArrowDown" ? 1 : -1)) % items.length].focus({ preventScroll: true });
    }
  });
}
