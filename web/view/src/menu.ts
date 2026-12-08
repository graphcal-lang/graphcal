// A context menu: a list of actions at the pointer, closed by a choice, a
// click elsewhere or Escape.
import { button, el } from "./dom.ts";

export interface MenuAction {
  label: string;
  disabled?: boolean;
  /** The choice in effect among its neighbours: it carries a check mark. */
  checked?: boolean;
  /** Something changed since the base under this choice: it carries the diff's dot. */
  changed?: boolean;
  run: () => void;
}

/** An action, or a rule between two groups of actions. */
export type MenuItem = MenuAction | { separator: true };

export class Menu {
  private readonly el: HTMLElement;

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "menu";
    this.el.hidden = true;
    document.body.append(this.el);
    document.addEventListener("pointerdown", (event) => {
      if (!this.el.hidden && !this.el.contains(event.target as Node)) this.close();
    });
  }

  close(): void {
    this.el.hidden = true;
  }

  open(x: number, y: number, items: readonly MenuItem[]): void {
    this.el.replaceChildren();
    // A menu with a checked choice keeps a column for the mark, so its labels line up.
    const marks = items.some((item) => !("separator" in item) && item.checked !== undefined);
    for (const item of items) {
      if ("separator" in item) {
        this.el.append(el("div", "menu-rule"));
        continue;
      }
      const entry = button("", "", "");
      if (marks) entry.append(el("span", "menu-mark", item.checked === true ? "✓" : ""));
      entry.append(el("span", "menu-label", item.label));
      if (item.changed === true) entry.append(el("span", "menu-changed"));
      entry.disabled = item.disabled ?? false;
      entry.addEventListener("click", () => {
        this.close();
        item.run();
      });
      this.el.append(entry);
    }
    this.el.hidden = false;
    this.el.style.left = `${Math.min(x, window.innerWidth - this.el.offsetWidth - 8)}px`;
    // A menu taller than the window scrolls inside it (see `.menu`), so its top stays in reach.
    this.el.style.top = `${Math.max(8, Math.min(y, window.innerHeight - this.el.offsetHeight - 8))}px`;
  }
}
