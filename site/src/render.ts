// The viewer's pages as plain view nodes. Nothing here touches the DOM except
// `toDom`, which builds elements with createElement/createTextNode only: data
// is always text, never markup. `toHtml` serializes the same nodes with
// escaping, for tests.

import type { Check, VerifyResult } from "./verify/verify.ts";

export interface VNode {
  tag: string;
  attrs: Record<string, string>;
  children: (VNode | string)[];
}

export type Child = VNode | string | number | null | undefined | false | Child[];

const SAFE_ATTRS = new Set([
  "id",
  "class",
  "href",
  "rel",
  "target",
  "type",
  "for",
  "name",
  "autocomplete",
  "spellcheck",
  "placeholder",
  "required",
  "pattern",
  "tabindex",
  "scope",
  "role",
  "title",
  "datetime",
  "lang",
  "data-action",
  "data-text",
  "aria-label",
  "aria-labelledby",
  "aria-describedby",
  "aria-hidden",
  "aria-live",
  "aria-current",
]);

/** Only in-app routes and https links; nothing that can run script. */
export function safeHref(href: string): boolean {
  return /^#\/[A-Za-z0-9_.\-/]*$/.test(href) || /^https:\/\/[^\s"'<>`]+$/.test(href);
}

function flatten(c: Child, out: (VNode | string)[]): void {
  if (c === null || c === undefined || c === false) return;
  if (Array.isArray(c)) for (const x of c) flatten(x, out);
  else if (typeof c === "number") out.push(String(c));
  else out.push(c);
}

export function h(tag: string, attrs: Record<string, string | undefined> = {}, ...children: Child[]): VNode {
  if (!/^[a-z][a-z0-9]*$/.test(tag) || tag === "script" || tag === "style" || tag === "iframe") {
    throw new Error(`tag ${tag} is not allowed`);
  }
  const a: Record<string, string> = {};
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined) continue;
    if (!SAFE_ATTRS.has(k)) throw new Error(`attribute ${k} is not allowed`);
    if (k === "href" && !safeHref(v)) throw new Error(`href ${v} is not allowed`);
    a[k] = v;
  }
  const kids: (VNode | string)[] = [];
  for (const c of children) flatten(c, kids);
  return { tag, attrs: a, children: kids };
}

export function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

const VOID = new Set(["br", "hr", "input", "img", "meta", "link"]);

export function toHtml(n: VNode | string): string {
  if (typeof n === "string") return escapeHtml(n);
  const attrs = Object.entries(n.attrs)
    .map(([k, v]) => ` ${k}="${escapeHtml(v)}"`)
    .join("");
  if (VOID.has(n.tag)) return `<${n.tag}${attrs}>`;
  return `<${n.tag}${attrs}>${n.children.map(toHtml).join("")}</${n.tag}>`;
}

/** Visible text only, as a screen reader would get it (ignoring aria-hidden). */
export function toText(n: VNode | string): string {
  if (typeof n === "string") return n;
  if (n.attrs["aria-hidden"] === "true") return "";
  return n.children.map(toText).join(n.tag === "li" || n.tag === "p" || n.tag === "td" ? " " : "");
}

export function toDom(n: VNode | string, doc: Document = document): Node {
  if (typeof n === "string") return doc.createTextNode(n);
  const el = doc.createElement(n.tag);
  for (const [k, v] of Object.entries(n.attrs)) el.setAttribute(k, v);
  for (const c of n.children) el.appendChild(toDom(c, doc));
  return el;
}

// ---------------------------------------------------------------------------
// Routes.
// ---------------------------------------------------------------------------

export type Route =
  | { kind: "home" }
  | { kind: "repo"; owner: string; repo: string }
  | { kind: "receipt"; owner: string; repo: string; commit: string }
  | { kind: "bad"; reason: string };

const NAME = /^[A-Za-z0-9_.-]+$/;
const COMMIT = /^[0-9a-f]{40}([0-9a-f]{24})?$/;

export function validName(s: string): boolean {
  return NAME.test(s) && s !== "." && s !== ".." && s.length <= 100;
}

export function validCommit(s: string): boolean {
  return COMMIT.test(s);
}

export function parseRoute(hash: string): Route {
  // Only `#/...` addresses are routes; anything else (an empty or in-page hash) is the start page.
  if (!hash.startsWith("#/")) return { kind: "home" };
  const path = hash.slice(1).replace(/^\/+|\/+$/g, "");
  if (path === "") return { kind: "home" };
  let parts: string[];
  try {
    parts = path.split("/").map((p) => decodeURIComponent(p));
  } catch {
    return { kind: "bad", reason: "The address is not a valid owner/repo." };
  }
  const [owner, repo, commit] = parts;
  if (parts.length < 2 || parts.length > 3 || !owner || !repo) {
    return { kind: "bad", reason: "Addresses look like #/owner/repo or #/owner/repo/<commit>." };
  }
  if (!validName(owner) || !validName(repo)) {
    return { kind: "bad", reason: "Owner and repository names may contain only letters, digits, '.', '-' and '_'." };
  }
  if (commit === undefined) return { kind: "repo", owner, repo };
  const c = commit.toLowerCase();
  if (!validCommit(c)) return { kind: "bad", reason: "A commit is 40 (or 64) hexadecimal digits." };
  return { kind: "receipt", owner, repo, commit: c };
}

/** Parse what someone typed into the lookup form: `owner/repo` or a GitHub URL. */
export function parseLookup(input: string): { owner: string; repo: string } | null {
  const s = input
    .trim()
    .replace(/^https?:\/\/github\.com\//i, "")
    .replace(/\.git$/, "")
    .replace(/\/+$/, "");
  const parts = s.split("/");
  if (parts.length !== 2 || !validName(parts[0]!) || !validName(parts[1]!)) return null;
  return { owner: parts[0]!, repo: parts[1]! };
}

export const repoHref = (owner: string, repo: string) => `#/${owner}/${repo}`;
export const receiptHref = (owner: string, repo: string, commit: string) => `#/${owner}/${repo}/${commit}`;
export const verifyCommand = (owner: string, repo: string, commit: string) =>
  `qedseal verify --repo ${owner}/${repo} ${commit}`;

// ---------------------------------------------------------------------------
// Small formatters.
// ---------------------------------------------------------------------------

export const TIERS = ["T0", "T1", "T2", "T3", "T4", "T5", "T6"] as const;

export const TIER_MEANING: Record<string, string> = {
  T0: "types and lint pass",
  T1: "existing tests pass",
  T2: "approved properties hold on generated inputs and kill mutants above the threshold",
  T3: "differential or fuzz testing against a reference",
  T4: "bounded model checking or SMT checks",
  T5: "a Dafny model is proven against the contract",
  T6: "kernel-checked proof",
};

export const SPEC_MEANING: Record<string, string> = {
  S0: "no spec",
  S1: "spec written or changed without human approval",
  S2: "spec reviewed by a human, approval unsigned",
  S3: "spec approved and signed by a human",
};

function str(v: unknown, fallback = "?"): string {
  return typeof v === "string" ? v : typeof v === "number" ? String(v) : fallback;
}

/** `T2/S3`; a claim that reached no tier shows `--/S3`. */
export function tierSpec(tier: unknown, spec: unknown): string {
  const t = typeof tier === "string" && /^T[0-6]$/.test(tier) ? tier : "--";
  const s = typeof spec === "string" && /^S[0-3]$/.test(spec) ? spec : "S?";
  return `${t}/${s}`;
}

export function tierSpecTitle(tier: unknown, spec: unknown): string {
  const t = typeof tier === "string" && TIER_MEANING[tier] ? `${tier}: ${TIER_MEANING[tier]}` : "no tier reached";
  const s = typeof spec === "string" && SPEC_MEANING[spec] ? `${spec}: ${SPEC_MEANING[spec]}` : "spec label unknown";
  return `${t}; ${s}`;
}

export interface VerdictView {
  icon: string;
  text: string;
  cls: string;
}

export function verdictView(v: unknown): VerdictView {
  switch (v) {
    case "accepted":
      return { icon: "\u2713", text: "accepted", cls: "ok" };
    case "refused":
      return { icon: "\u2717", text: "refused", cls: "bad" };
    case "could-not-tell":
      return { icon: "?", text: "could not tell", cls: "warn" };
    case "skipped":
      return { icon: "\u2013", text: "skipped", cls: "muted" };
    default:
      return { icon: "?", text: `unknown (${str(v)})`, cls: "warn" };
  }
}

/** A verdict as icon plus text: never colour alone. */
export function verdictBadge(v: unknown): VNode {
  const view = verdictView(v);
  return h("span", { class: `badge ${view.cls}` }, h("span", { class: "icon", "aria-hidden": "true" }, view.icon), " ", view.text);
}

export interface TierRun {
  tier: string;
  run: boolean;
  /** `step: verdict` for each step of this tier. */
  steps: string[];
}

/** For T0..T6: whether the claim's steps include that tier, and how its steps ended. */
export function tiersRun(claim: any): TierRun[] {
  const steps: any[] = Array.isArray(claim?.steps) ? claim.steps : [];
  return TIERS.map((tier) => {
    const mine = steps.filter((s) => s?.tier === tier);
    return { tier, run: mine.length > 0, steps: mine.map((s) => `${str(s?.step)}: ${verdictView(s?.verdict).text}`) };
  });
}

export function shortCommit(c: unknown): string {
  return str(c).slice(0, 12);
}

export function formatDate(v: unknown): string {
  const s = str(v, "");
  const d = new Date(s);
  if (!s || Number.isNaN(d.getTime())) return s || "unknown date";
  return d.toISOString().replace("T", " ").replace(/\.\d+Z$/, " UTC").replace(/Z$/, " UTC");
}

function signerText(signer: any): string {
  if (signer?.kind === "sigstore") return str(signer?.identity, str(signer?.keyid));
  return str(signer?.keyid);
}

// ---------------------------------------------------------------------------
// Pages.
// ---------------------------------------------------------------------------

export const EXAMPLE_REPO = "zeroonething/qedseal-demo";

export function homeView(): VNode {
  return h(
    "section",
    { "aria-labelledby": "page-title" },
    h("h1", { id: "page-title", tabindex: "-1" }, "QEDseal receipts"),
    h(
      "p",
      {},
      "A QEDseal receipt is a signed record of how far the checks got for each function an AI or a person changed in a commit. " +
        "Each claim is a tier/spec pair such as T2/S3: the tier says which checks passed (T0 types and lint, T1 existing tests, " +
        "T2 approved properties and mutation testing, up to T6), the spec label says how much a human stands behind the spec it was checked against (S0 none to S3 approved and signed). " +
        "A pair is evidence about those checks, not a proof that the code is correct.",
    ),
    h(
      "p",
      {},
      "This page reads the receipts a repository publishes on its qedseal-receipts branch and checks their signatures, transparency-log entries and file digests in your browser. It does not re-run the claims; ",
      h("code", {}, "qedseal verify"),
      " does.",
    ),
    h(
      "form",
      { class: "lookup", "data-action": "lookup", role: "search", "aria-label": "Look up a repository" },
      h("label", { for: "repo-input" }, "Repository (owner/repo)"),
      h(
        "div",
        { class: "row" },
        h("input", {
          id: "repo-input",
          name: "repo",
          type: "text",
          autocomplete: "off",
          spellcheck: "false",
          placeholder: EXAMPLE_REPO,
          required: "",
          "aria-describedby": "repo-hint",
        }),
        h("button", { type: "submit" }, "Show receipts"),
      ),
      h("p", { id: "repo-hint", class: "hint" }, "Letters, digits, '.', '-' and '_' only, for example ", h("a", { href: `#/${EXAMPLE_REPO}` }, EXAMPLE_REPO), "."),
    ),
  );
}

export function messageView(title: string, ...body: Child[]): VNode {
  return h("section", { "aria-labelledby": "page-title" }, h("h1", { id: "page-title", tabindex: "-1" }, title), ...body);
}

export function notPublishedView(owner: string, repo: string): VNode {
  return messageView(
    `${owner}/${repo}`,
    h("p", {}, "This repository has published no receipts (or it does not exist, or it is private)."),
    h("p", {}, "To publish receipts, set ", h("code", {}, "publish: true"), " in the QEDseal GitHub Action, or run:"),
    h("pre", {}, h("code", {}, "qedseal publish\ngit push origin qedseal-receipts")),
    h("p", {}, "Receipts are read from the repository's own ", h("code", {}, "qedseal-receipts"), " branch; there is no QEDseal server."),
  );
}

function crumbs(owner: string, repo: string, commit?: string): VNode {
  return h(
    "nav",
    { "aria-label": "Breadcrumb", class: "crumbs" },
    h("a", { href: "#/" }, "Home"),
    " / ",
    commit ? h("a", { href: repoHref(owner, repo) }, `${owner}/${repo}`) : h("span", { "aria-current": "page" }, `${owner}/${repo}`),
    commit ? [" / ", h("span", { "aria-current": "page" }, shortCommit(commit))] : null,
  );
}

function claimPairs(claims: any[]): VNode {
  if (claims.length === 0) return h("span", { class: "muted" }, "no claims");
  return h(
    "ul",
    { class: "pairs" },
    claims.map((c) =>
      h(
        "li",
        {},
        h("span", { class: "pair", title: tierSpecTitle(c?.tier, c?.specLabel) }, tierSpec(c?.tier, c?.specLabel)),
        " ",
        h("span", { class: "fn" }, str(c?.function)),
        " ",
        verdictBadge(c?.verdict),
      ),
    ),
  );
}

/** Index entries newest first. */
export function sortReceipts(receipts: any[]): any[] {
  return [...receipts].sort((a, b) => str(b?.createdAt, "").localeCompare(str(a?.createdAt, "")));
}

export function repoView(owner: string, repo: string, index: any): VNode {
  const receipts = sortReceipts(Array.isArray(index?.receipts) ? index.receipts : []);
  return h(
    "section",
    { "aria-labelledby": "page-title" },
    crumbs(owner, repo),
    h("h1", { id: "page-title", tabindex: "-1" }, `Receipts for ${owner}/${repo}`),
    h(
      "p",
      { class: "muted" },
      `${receipts.length} published receipt(s), newest first. Index updated ${formatDate(index?.updatedAt)}. ` +
        "The index only lists receipts; open one to check it.",
    ),
    receipts.length === 0
      ? h("p", {}, "The index lists no receipts yet.")
      : h(
          "div",
          { class: "table-wrap", role: "region", "aria-label": "Receipts", tabindex: "0" },
          h(
            "table",
            {},
            h(
              "thead",
              {},
              h("tr", {}, ["Commit", "Created", "Verdict", "Claims (tier/spec)", "Weakenings", "Signer"].map((t) => h("th", {}, t))),
            ),
            h(
              "tbody",
              {},
              receipts.map((r) => {
                const commit = str(r?.commit, "");
                const claims: any[] = Array.isArray(r?.claims) ? r.claims : [];
                const weak = typeof r?.weakenings === "number" ? r.weakenings : Array.isArray(r?.weakenings) ? r.weakenings.length : 0;
                return h(
                  "tr",
                  {},
                  h(
                    "td",
                    {},
                    validCommit(commit)
                      ? h("a", { href: receiptHref(owner, repo, commit), class: "mono", "aria-label": `Receipt for commit ${commit}` }, shortCommit(commit))
                      : h("span", { class: "mono" }, shortCommit(commit)),
                  ),
                  h("td", {}, formatDate(r?.createdAt)),
                  h("td", {}, verdictBadge(r?.verdict)),
                  h("td", {}, claimPairs(claims)),
                  h("td", {}, String(weak)),
                  h("td", { class: "signer" }, signerText(r?.signer)),
                );
              }),
            ),
          ),
        ),
  );
}

function dl(rows: [string, Child][]): VNode {
  return h("dl", { class: "facts" }, rows.map(([k, v]) => [h("dt", {}, k), h("dd", {}, v)]));
}

function claimView(c: any, i: number): VNode {
  const f = c?.function ?? {};
  const lines = f.startLine !== undefined ? `${str(f.startLine)}-${str(f.endLine)}` : "?";
  return h(
    "article",
    { class: "claim", "aria-labelledby": `claim-${i}` },
    h("h3", { id: `claim-${i}` }, h("span", { class: "fn" }, str(f.name)), " ", h("span", { class: "pair", title: tierSpecTitle(c?.tier, c?.specLabel) }, tierSpec(c?.tier, c?.specLabel)), " ", verdictBadge(c?.verdict)),
    h("p", { class: "mono" }, `${str(f.file)}:${lines}`),
    h(
      "ul",
      { class: "tiers", "aria-label": `Tiers for ${str(f.name)}` },
      tiersRun(c).map((t) =>
        h(
          "li",
          { class: t.run ? "run" : "not-run" },
          h("span", { class: "icon", "aria-hidden": "true" }, t.run ? "\u25CF" : "\u25CB"),
          ` ${t.tier} `,
          t.run ? `run (${t.steps.join(", ")})` : "not run",
        ),
      ),
    ),
  );
}

/** The statement, decoded from the receipt for display. */
export function statementView(statement: any, signer: any, checked: "pending" | "passed" | "failed"): VNode {
  const result = statement?.predicate?.result ?? {};
  const claims: any[] = Array.isArray(result.claims) ? result.claims : [];
  const weakenings: any[] = Array.isArray(result.weakenings) ? result.weakenings : [];
  const tools: any[] = Array.isArray(result.tools) ? result.tools : [];
  const settings = result.settings ?? {};
  const note =
    checked === "pending"
      ? "Decoded from the receipt for display; its signature has not been checked yet."
      : checked === "passed"
        ? "Decoded from the receipt; the checks below passed for this statement."
        : "Decoded from the receipt; the checks below FAILED, so do not rely on what it says.";
  return h(
    "section",
    { "aria-labelledby": "statement-title", class: "statement" },
    h("h2", { id: "statement-title" }, "What the receipt says"),
    h("p", { class: `note ${checked}` }, note),
    dl([
      ["Verdict", verdictBadge(result.verdict)],
      ["Head", h("span", { class: "mono" }, str(result.head))],
      ["Base", h("span", { class: "mono" }, str(result.base))],
      ["Adapter", str(result.adapter)],
      ["QEDseal version", str(statement?.predicate?.qedsealVersion)],
      ["Created", formatDate(statement?.predicate?.createdAt)],
      ["Tools", tools.length ? tools.map((t) => `${str(t?.name)} ${str(t?.version)}`).join(", ") : "none listed"],
      [
        "Settings",
        `seed ${str(settings.seed)}, ${str(settings.numRuns)} runs, mutation threshold ${str(settings.mutationThreshold)}, step timeout ${str(settings.stepTimeoutMs)} ms`,
      ],
      [
        "Signer",
        signer?.kind === "sigstore"
          ? `Sigstore keyless: ${str(signer?.identity)} (issuer ${str(signer?.issuer)})`
          : `local key ${str(signer?.keyid)}`,
      ],
    ]),
    h("h2", {}, `Claims (${claims.length})`),
    claims.length ? claims.map(claimView) : h("p", {}, "No functions changed in this commit."),
    h("h2", {}, `Weakenings (${weakenings.length})`),
    weakenings.length
      ? h(
          "ul",
          { class: "weakenings" },
          weakenings.map((w) => h("li", {}, h("strong", {}, str(w?.kind)), " ", h("span", { class: "mono" }, `${str(w?.file)}:${str(w?.line)}`), " ", str(w?.message, ""))),
        )
      : h("p", {}, "None found."),
  );
}

const CHECK_STATUS: Record<string, VerdictView> = {
  pass: { icon: "\u2713", text: "pass", cls: "ok" },
  fail: { icon: "\u2717", text: "fail", cls: "bad" },
  "not-checked": { icon: "\u2013", text: "not checked", cls: "muted" },
};

function checkRow(c: Check): VNode {
  const s = CHECK_STATUS[c.status] ?? CHECK_STATUS.fail!;
  return h(
    "tr",
    {},
    h("td", {}, h("span", { class: `badge ${s.cls}` }, h("span", { class: "icon", "aria-hidden": "true" }, s.icon), " ", s.text)),
    h("th", { scope: "row" }, c.label, h("span", { class: "check-id mono" }, ` (${c.id})`)),
    h("td", { class: "detail" }, c.detail),
  );
}

export function summaryText(result: VerifyResult): string {
  if (result.valid) return "Signature checks passed";
  const failing = result.checks.filter((c) => c.status === "fail").map((c) => c.id);
  if (failing.length) return `NOT VALID: ${failing.join(", ")}`;
  const missing = result.checks.filter((c) => c.status !== "pass" && c.id !== "sct").map((c) => c.id);
  return `NOT VALID: not checked: ${missing.join(", ")}`;
}

export function checkPanelView(result: VerifyResult, owner: string, repo: string, commit: string): VNode {
  const cmd = verifyCommand(owner, repo, commit);
  return h(
    "section",
    { "aria-labelledby": "checks-title", class: `checks ${result.valid ? "valid" : "invalid"}` },
    h("h2", { id: "checks-title" }, "Browser check"),
    h(
      "p",
      { class: `summary badge ${result.valid ? "ok" : "bad"}` },
      h("span", { class: "icon", "aria-hidden": "true" }, result.valid ? "\u2713" : "\u2717"),
      " ",
      summaryText(result),
    ),
    h(
      "p",
      {},
      "These are signature, transparency-log and file-digest checks run in your browser against the receipt, the repository's qedseal.config.json at the commit and the files at the commit. " +
        "They do not re-run the claims. To re-run every claim in a clean checkout, run:",
    ),
    h(
      "div",
      { class: "command" },
      h("pre", {}, h("code", { id: "verify-command" }, cmd)),
      h("button", { type: "button", "data-action": "copy", "data-text": cmd, "aria-describedby": "verify-command" }, "Copy command"),
    ),
    h(
      "div",
      { class: "table-wrap", role: "region", "aria-label": "Checks", tabindex: "0" },
      h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, "Result"), h("th", {}, "Check"), h("th", {}, "Detail"))), h("tbody", {}, result.checks.map(checkRow))),
    ),
  );
}

export function receiptView(
  owner: string,
  repo: string,
  commit: string,
  receipt: any,
  statement: any,
  checks: VerifyResult | "pending",
): VNode {
  const checked = checks === "pending" ? "pending" : checks.valid ? "passed" : "failed";
  return h(
    "section",
    { "aria-labelledby": "page-title" },
    crumbs(owner, repo, commit),
    h("h1", { id: "page-title", tabindex: "-1" }, `Receipt for ${owner}/${repo} at ${shortCommit(commit)}`),
    h(
      "p",
      { class: "muted" },
      h("a", { href: `https://github.com/${owner}/${repo}/commit/${commit}`, rel: "noopener noreferrer" }, "View the commit on GitHub"),
    ),
    checks === "pending" ? h("p", { class: "pending" }, "Running checks\u2026") : checkPanelView(checks, owner, repo, commit),
    statement ? statementView(statement, receipt?.signer, checked) : h("p", {}, "The receipt's statement cannot be decoded."),
  );
}

/** Decode the envelope payload for display, without checking anything. */
export function decodeStatement(receipt: any): any | null {
  try {
    const bin = atob(String(receipt?.envelope?.payload ?? ""));
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    return JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
  } catch {
    return null;
  }
}
