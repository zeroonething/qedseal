// Reading published receipts from raw.githubusercontent.com. No tokens, no
// cookies: every request is anonymous and sends no referrer.

import {
  decodeStatement,
  h,
  homeView,
  messageView,
  notPublishedView,
  receiptView,
  repoHref,
  repoView,
  summaryText,
  validCommit,
  validName,
  verifyCommand,
} from "./render.ts";
import type { Route, VNode } from "./render.ts";
import { verifyReceipt } from "./verify/verify.ts";

export const RECEIPTS_BRANCH = "qedseal-receipts";
export const INDEX_SCHEMA = "https://qedseal.dev/receipt-index/v0";
const RAW = "https://raw.githubusercontent.com";

export type Fetch = (url: string, init?: RequestInit) => Promise<Response>;

const INIT: RequestInit = { credentials: "omit", referrerPolicy: "no-referrer", cache: "no-cache" };

export function rawUrl(owner: string, repo: string, ref: string, path: string): string {
  if (!validName(owner) || !validName(repo)) throw new Error("bad owner/repo");
  if (ref !== RECEIPTS_BRANCH && !validCommit(ref)) throw new Error("bad ref");
  const segs = path.split("/");
  if (segs.some((s) => s === "" || s === "." || s === "..")) throw new Error(`bad path ${path}`);
  return `${RAW}/${owner}/${repo}/${ref}/${segs.map(encodeURIComponent).join("/")}`;
}

export class FetchProblem extends Error {
  kind: "not-found" | "rate-limited" | "network" | "http" | "invalid";
  constructor(kind: FetchProblem["kind"], message: string) {
    super(message);
    this.kind = kind;
  }
}

/** GET a URL; null on 404, a FetchProblem for anything else that is not 200. */
async function get(fetchFn: Fetch, url: string): Promise<Response | null> {
  let res: Response;
  try {
    res = await fetchFn(url, INIT);
  } catch {
    throw new FetchProblem(
      "network",
      "Could not reach raw.githubusercontent.com. Check your connection or any content blocker, then reload the page.",
    );
  }
  if (res.status === 404) return null;
  if (res.status === 403 || res.status === 429) {
    throw new FetchProblem(
      "rate-limited",
      "GitHub is limiting requests from your network right now. Wait a few minutes and reload, or check the receipt locally with qedseal verify --repo <owner>/<repo> <commit>.",
    );
  }
  if (!res.ok) throw new FetchProblem("http", `raw.githubusercontent.com answered HTTP ${res.status}. Reload the page to try again.`);
  return res;
}

async function json(res: Response, what: string): Promise<unknown> {
  try {
    return JSON.parse(await res.text());
  } catch {
    throw new FetchProblem("invalid", `${what} is not valid JSON.`);
  }
}

export type IndexResult = { kind: "ok"; index: any } | { kind: "not-published" };

export async function fetchIndex(owner: string, repo: string, fetchFn: Fetch = fetch): Promise<IndexResult> {
  const res = await get(fetchFn, rawUrl(owner, repo, RECEIPTS_BRANCH, "index.json"));
  if (!res) return { kind: "not-published" };
  const index: any = await json(res, "The receipt index");
  if (!index || typeof index !== "object" || index.schema !== INDEX_SCHEMA || !Array.isArray(index.receipts)) {
    throw new FetchProblem("invalid", `The receipt index is not a ${INDEX_SCHEMA} index.`);
  }
  return { kind: "ok", index };
}

/** The receipt for a commit, or null if none is published. */
export async function fetchReceipt(owner: string, repo: string, commit: string, fetchFn: Fetch = fetch): Promise<unknown | null> {
  const res = await get(fetchFn, rawUrl(owner, repo, RECEIPTS_BRANCH, `receipts/${commit}.json`));
  return res ? json(res, "The receipt") : null;
}

/** qedseal.config.json at the commit, or null if it has none. Invalid JSON reads as null too. */
export async function fetchConfig(owner: string, repo: string, commit: string, fetchFn: Fetch = fetch): Promise<unknown | null> {
  const res = await get(fetchFn, rawUrl(owner, repo, commit, "qedseal.config.json"));
  if (!res) return null;
  try {
    return JSON.parse(await res.text());
  } catch {
    return null;
  }
}

/** A `fetchFile` for verifyReceipt: file bytes at the commit, null if absent. */
export function fileFetcher(owner: string, repo: string, commit: string, fetchFn: Fetch = fetch) {
  return async (path: string): Promise<Uint8Array | null> => {
    let url: string;
    try {
      url = rawUrl(owner, repo, commit, path);
    } catch {
      return null;
    }
    const res = await get(fetchFn, url);
    return res ? new Uint8Array(await res.arrayBuffer()) : null;
  };
}

function problemView(title: string, e: unknown): VNode {
  const msg = e instanceof FetchProblem ? e.message : `Something went wrong: ${e instanceof Error ? e.message : String(e)}`;
  return messageView(title, h("p", {}, msg), h("p", {}, h("a", { href: "#/" }, "Back to the start page")));
}

/**
 * Build the page for a route, reporting each stage through `update` (the page
 * and a short status line for the live region).
 */
export async function loadPage(
  route: Route,
  update: (page: VNode, status: string) => void,
  fetchFn: Fetch = fetch,
  now?: Date,
): Promise<void> {
  switch (route.kind) {
    case "home":
      update(homeView(), "");
      return;
    case "bad":
      update(
        messageView("Not a repository address", h("p", {}, route.reason), h("p", {}, h("a", { href: "#/" }, "Back to the start page"))),
        route.reason,
      );
      return;
    case "repo": {
      const { owner, repo } = route;
      update(messageView(`${owner}/${repo}`, h("p", {}, "Loading receipts\u2026")), `Loading receipts for ${owner}/${repo}`);
      try {
        const r = await fetchIndex(owner, repo, fetchFn);
        if (r.kind === "not-published") {
          update(notPublishedView(owner, repo), `${owner}/${repo} has published no receipts`);
        } else {
          update(repoView(owner, repo, r.index), `Loaded ${r.index.receipts.length} receipt(s) for ${owner}/${repo}`);
        }
      } catch (e) {
        update(problemView(`Could not load receipts for ${owner}/${repo}`, e), "Could not load receipts");
      }
      return;
    }
    case "receipt": {
      const { owner, repo, commit } = route;
      update(messageView(`${owner}/${repo}`, h("p", {}, "Loading the receipt\u2026")), "Loading the receipt");
      let receipt: any;
      let config: unknown | null;
      try {
        receipt = await fetchReceipt(owner, repo, commit, fetchFn);
        if (receipt === null) {
          update(
            messageView(
              "No receipt for this commit",
              h("p", {}, `${owner}/${repo} has published no receipt for commit ${commit}.`),
              h("p", {}, h("a", { href: repoHref(owner, repo) }, `All receipts for ${owner}/${repo}`)),
            ),
            "No receipt for this commit",
          );
          return;
        }
        config = await fetchConfig(owner, repo, commit, fetchFn);
      } catch (e) {
        update(problemView("Could not load the receipt", e), "Could not load the receipt");
        return;
      }
      const statement = decodeStatement(receipt);
      update(receiptView(owner, repo, commit, receipt, statement, "pending"), "Receipt loaded; running checks");
      const result = await verifyReceipt({
        receipt,
        config,
        fetchFile: fileFetcher(owner, repo, commit, fetchFn),
        now,
      });
      // The file at receipts/<commit>.json must be about <commit>.
      const head = statement?.predicate?.result?.head;
      const same = head === commit;
      result.checks.unshift({
        id: "commit",
        label: "Receipt is about the requested commit",
        status: same ? "pass" : "fail",
        detail: same ? `head ${commit.slice(0, 12)}` : `the receipt is about ${String(head)}, not ${commit}`,
      });
      if (!same) result.valid = false;
      update(receiptView(owner, repo, commit, receipt, statement, result), `${summaryText(result)}. Full re-run: ${verifyCommand(owner, repo, commit)}`);
      return;
    }
  }
}
