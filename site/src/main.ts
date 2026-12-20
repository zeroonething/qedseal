// The hosted viewer's entry point: hash routing and DOM wiring. All content is
// built by render.ts as view nodes and inserted with toDom (text nodes only).

import { loadPage } from "./github.ts";
import { parseLookup, parseRoute, repoHref, toDom } from "./render.ts";
import type { VNode } from "./render.ts";

const app = document.getElementById("app")!;
const status = document.getElementById("status")!;
let generation = 0;

function show(page: VNode, message: string, focus: boolean): void {
  const hadFocus = app.contains(document.activeElement);
  app.replaceChildren(toDom(page));
  status.textContent = message;
  wire();
  // Move focus to the new heading on navigation, or when the focused element was replaced.
  if (focus || hadFocus) (document.getElementById("page-title") as HTMLElement | null)?.focus();
}

function wire(): void {
  const form = app.querySelector<HTMLFormElement>('form[data-action="lookup"]');
  form?.addEventListener("submit", (e) => {
    e.preventDefault();
    const input = form.querySelector<HTMLInputElement>("input");
    const v = parseLookup(input?.value ?? "");
    if (!v) {
      status.textContent = "Enter a repository as owner/repo, using letters, digits, '.', '-' and '_'.";
      input?.setAttribute("aria-invalid", "true");
      input?.focus();
      return;
    }
    location.hash = repoHref(v.owner, v.repo);
  });
  for (const b of app.querySelectorAll<HTMLButtonElement>('button[data-action="copy"]')) {
    b.addEventListener("click", async () => {
      const text = b.getAttribute("data-text") ?? "";
      try {
        await navigator.clipboard.writeText(text);
        b.textContent = "Copied";
        status.textContent = "Command copied to the clipboard";
      } catch {
        const code = document.getElementById("verify-command");
        if (code) getSelection()?.selectAllChildren(code);
        status.textContent = "Copying is not allowed here; the command is selected, press Ctrl+C or Cmd+C.";
      }
    });
  }
}

async function route(): Promise<void> {
  const mine = ++generation;
  let first = true;
  await loadPage(parseRoute(location.hash), (page, message) => {
    if (mine !== generation) return; // the reader moved on
    show(page, message, first);
    first = false;
  });
}

window.addEventListener("hashchange", () => void route());
void route();
