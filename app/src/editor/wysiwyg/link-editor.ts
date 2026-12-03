import type { EditorView } from "prosemirror-view";
import { safeHref, schema } from "./markdown";

export function editLink(view: EditorView): boolean {
  const state = view.state;
  const { selection } = state;
  const type = schema.marks.link;
  const mark = type.isInSet(selection.$from.marks());
  let { from, to } = selection;
  if (selection.empty && mark) {
    const parent = selection.$from.parent;
    const start = selection.$from.start();
    const siblings: { from: number; to: number; marked: boolean }[] = [];
    parent.forEach((node, offset) => siblings.push({
      from: start + offset,
      to: start + offset + node.nodeSize,
      marked: Boolean(mark.isInSet(node.marks)),
    }));
    const index = siblings.findIndex((node) => node.marked && node.from <= from && from <= node.to);
    if (index >= 0) {
      let left = index;
      let right = index;
      while (siblings[left - 1]?.marked) left--;
      while (siblings[right + 1]?.marked) right++;
      ({ from } = siblings[left]);
      ({ to } = siblings[right]);
    }
  }

  const dialog = document.createElement("dialog");
  dialog.className = "instant-link-editor";
  const form = document.createElement("form");
  form.method = "dialog";
  const label = document.createElement("label");
  label.textContent = "链接地址";
  const input = document.createElement("input");
  input.value = mark?.attrs.href ?? "";
  input.required = true;
  label.append(input);
  const actions = document.createElement("div");
  const cancel = action("取消", "cancel");
  cancel.formNoValidate = true;
  actions.append(cancel);
  if (mark) {
    const remove = action("移除链接", "remove");
    remove.formNoValidate = true;
    actions.append(remove);
  }
  actions.append(action("应用", "apply"));
  form.append(label, actions);
  dialog.append(form);
  dialog.setAttribute("aria-label", "编辑链接");
  document.body.append(dialog);

  form.addEventListener("submit", (event) => {
    if ((event.submitter as HTMLButtonElement | null)?.value !== "apply") return;
    if (!safeHref(input.value.trim())) {
      event.preventDefault();
      input.setCustomValidity("请输入可用的链接地址。");
      input.reportValidity();
    }
  });
  input.addEventListener("input", () => input.setCustomValidity(""));
  dialog.addEventListener("close", () => {
    const result = dialog.returnValue;
    dialog.remove();
    if (view.isDestroyed) return;
    if (view.state.doc.eq(state.doc) && (result === "apply" || result === "remove")) {
      const tr = view.state.tr;
      if (from < to) tr.removeMark(from, to, type);
      if (result === "apply") {
        const value = input.value.trim();
        if (to === from) {
          tr.insertText(value, from);
          to += value.length;
        }
        tr.addMark(from, to, type.create({ href: value, title: mark?.attrs.title ?? null }));
      }
      if (tr.docChanged) view.dispatch(tr);
    }
    view.focus();
  }, { once: true });
  dialog.showModal();
  input.select();
  return true;
}

function action(label: string, value: string): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "submit";
  button.textContent = label;
  button.value = value;
  return button;
}
