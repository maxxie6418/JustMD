function bindFontSteppers() {
  for (const select of document.querySelectorAll("select[data-font-stepper]")) {
    const label = select.getAttribute("aria-label") || select.labels[0].textContent.trim();
    const controls = document.createElement("span");
    controls.className = "theme-font-stepper";
    select.replaceWith(controls);

    const step = (direction) => {
      const count = select.options.length;
      if (select.disabled || count < 2) return;
      select.selectedIndex = (select.selectedIndex + direction + count) % count;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const arrow = (direction, text, description) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = text;
      button.title = description + label;
      button.setAttribute("aria-label", button.title);
      button.addEventListener("click", () => step(direction));
      return button;
    };
    controls.append(arrow(-1, "‹", "上一个"), select, arrow(1, "›", "下一个"));
    select.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      step(event.key === "ArrowLeft" ? -1 : 1);
    });
  }
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", bindFontSteppers, { once: true });
} else {
  bindFontSteppers();
}
