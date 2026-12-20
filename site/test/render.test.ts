// The viewer's pages, routes and data path, without a DOM: pages are view
// nodes (render.ts) serialized with escaping, and fetches are stubbed with the
// shared receipt vectors.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import {
  checkPanelView,
  h,
  homeView,
  notPublishedView,
  parseLookup,
  parseRoute,
  repoView,
  statementView,
  tierSpec,
  tiersRun,
  toHtml,
  toText,
  verdictView,
} from "../src/render.ts";
import type { VNode } from "../src/render.ts";
import { fetchIndex, loadPage, rawUrl } from "../src/github.ts";
import type { Fetch } from "../src/github.ts";

const SITE = fileURLToPath(new URL("../", import.meta.url));
const VECTORS = join(SITE, "test/vectors");
const NOW = new Date("2026-12-21T00:00:00Z");
const XSS = "<img src=x onerror=alert(1)>";

const PY = { owner: "zeroonething", repo: "qedseal-demo-python", commit: "b3d43754303578af21935dee347bac5f5ec6e3a2", vector: "sigstore-py" };
const TS = { owner: "zeroonething", repo: "qedseal-demo", commit: "cb3161df48ef31d4edc3cd107f9144122fb87e0b", vector: "sigstore-ts" };

/** Every page the viewer renders goes through here, so each test also checks the wording rule. */
function html(n: VNode): string {
  const out = toHtml(n);
  assert.doesNotMatch(out, /verified/i, "pages say what was checked, never 'verified'");
  return out;
}

function walk(n: VNode | string, f: (n: VNode) => void): void {
  if (typeof n === "string") return;
  f(n);
  for (const c of n.children) walk(c, f);
}

/** Verdicts and check results carry an icon and words, never colour alone; controls are labelled. */
function assertAccessible(page: VNode): void {
  const ids = new Set<string>();
  walk(page, (n) => n.attrs.id && ids.add(n.attrs.id));
  walk(page, (n) => {
    if ((n.attrs.class ?? "").split(" ").includes("badge")) {
      assert.ok(n.children.some((c) => typeof c !== "string" && c.attrs["aria-hidden"] === "true"), "badge has an icon");
      assert.match(toText(n).trim(), /[a-z]{2,}/i, "badge has words");
    }
    if (n.tag === "a") assert.ok(n.attrs.href && toText(n).trim(), "links have an href and text");
    if (n.tag === "button") assert.ok(toText(n).trim(), "buttons have text");
    if (n.tag === "input") assert.ok(n.attrs.id && ids.has(n.attrs.id), "inputs have ids");
    if (n.attrs.tabindex === "0") assert.ok(n.attrs["aria-label"], "focusable regions are labelled");
  });
  walk(page, (n) => {
    if (n.tag === "input") {
      let labelled = false;
      walk(page, (l) => {
        if (l.tag === "label" && l.attrs.for === n.attrs.id) labelled = true;
      });
      assert.ok(labelled, `input ${n.attrs.id} has a label`);
    }
  });
}

/** A fetch that serves raw.githubusercontent.com from the vectors. */
function stubFetch(routes: Record<string, string | Uint8Array | number>): Fetch & { calls: { url: string; init?: RequestInit }[] } {
  const calls: { url: string; init?: RequestInit }[] = [];
  const f = async (url: string, init?: RequestInit) => {
    calls.push({ url, init });
    const body = routes[url];
    if (body === undefined) return new Response("404: Not Found", { status: 404 });
    if (typeof body === "number") return new Response("", { status: body });
    return new Response(body as BodyInit, { status: 200 });
  };
  return Object.assign(f, { calls });
}

async function vectorRoutes(v: typeof PY, files: Record<string, string>, opts: { vector?: string } = {}) {
  const dir = join(VECTORS, opts.vector ?? v.vector);
  const raw = "https://raw.githubusercontent.com";
  const routes: Record<string, string | Uint8Array> = {
    [`${raw}/${v.owner}/${v.repo}/qedseal-receipts/receipts/${v.commit}.json`]: await readFile(join(dir, "receipt.json"), "utf8"),
    [`${raw}/${v.owner}/${v.repo}/${v.commit}/qedseal.config.json`]: await readFile(join(dir, "config.json"), "utf8"),
  };
  for (const [path, local] of Object.entries(files)) {
    routes[`${raw}/${v.owner}/${v.repo}/${v.commit}/${path}`] = new Uint8Array(await readFile(join(dir, "files", local)));
  }
  return routes;
}

async function finalPage(route: string, fetchFn: Fetch): Promise<{ page: VNode; status: string; stages: string[] }> {
  const stages: string[] = [];
  let last: { page: VNode; status: string } | null = null;
  await loadPage(parseRoute(route), (page, status) => {
    stages.push(status);
    last = { page, status };
  }, fetchFn, NOW);
  assert.ok(last);
  return { ...(last as { page: VNode; status: string }), stages };
}

const SAMPLE_INDEX = {
  schema: "https://qedseal.dev/receipt-index/v0",
  updatedAt: "2026-12-20T12:00:00Z",
  receipts: [
    {
      commit: TS.commit,
      path: `receipts/${TS.commit}.json`,
      createdAt: "2026-12-19T08:24:49Z",
      verdict: "refused",
      adapter: "typescript",
      qedsealVersion: "0.2.0",
      weakenings: 2,
      claims: [{ function: "src/pricing.ts#clamp", tier: null, specLabel: "S1", verdict: "refused" }],
      signer: { kind: "local-key", keyid: "ed25519:0123456789abcdef" },
    },
    {
      commit: PY.commit,
      path: `receipts/${PY.commit}.json`,
      createdAt: "2026-12-20T17:57:08Z",
      verdict: "accepted",
      adapter: "python",
      qedsealVersion: "0.3.1",
      weakenings: 0,
      claims: [
        { function: "src/shopapi/pricing.py#clamp", tier: "T4", specLabel: "S3", verdict: "accepted" },
        { function: XSS, tier: "T2", specLabel: "S3", verdict: "accepted" },
      ],
      signer: {
        kind: "sigstore",
        keyid: "sigstore:fc162b13879c17fb",
        identity: "https://github.com/zeroonething/qedseal-demo-python/.github/workflows/qedseal.yml@refs/pull/6/merge",
        issuer: "https://token.actions.githubusercontent.com",
      },
    },
  ],
};

test("routes: home, repo, receipt, and bad owner/repo rejected", () => {
  for (const h of ["", "#", "#/", "#app", "#//"]) assert.deepEqual(parseRoute(h), { kind: "home" }, h);
  assert.deepEqual(parseRoute("#/zeroonething/qedseal-demo"), { kind: "repo", owner: "zeroonething", repo: "qedseal-demo" });
  assert.deepEqual(parseRoute("#/a_b/c.d-e/"), { kind: "repo", owner: "a_b", repo: "c.d-e" });
  assert.deepEqual(parseRoute(`#/o/r/${TS.commit.toUpperCase()}`), { kind: "receipt", owner: "o", repo: "r", commit: TS.commit });
  for (const bad of [
    "#/zeroonething",
    "#/a b/c",
    "#/a/%3Cscript%3E",
    "#/../etc",
    "#/a/..",
    "#/a/b/c/d",
    "#/a/b/xyz",
    "#/a/b/1234567",
    "#/a/b%2Fc",
    "#/a/%E0%A4%A",
    `#/${"x".repeat(101)}/r`,
  ]) {
    assert.equal(parseRoute(bad).kind, "bad", bad);
  }
  assert.deepEqual(parseLookup(" zeroonething/qedseal-demo "), { owner: "zeroonething", repo: "qedseal-demo" });
  assert.deepEqual(parseLookup("https://github.com/zeroonething/qedseal-demo.git"), { owner: "zeroonething", repo: "qedseal-demo" });
  for (const bad of ["zeroonething", "a/b/c", "a b/c", "../x", "<x>/y"]) assert.equal(parseLookup(bad), null, bad);
  assert.throws(() => rawUrl("a b", "c", "qedseal-receipts", "index.json"));
  assert.throws(() => rawUrl("a", "c", "main", "index.json"), /bad ref/);
  assert.throws(() => rawUrl("a", "c", TS.commit, "../x"));
  assert.equal(rawUrl("a", "c", TS.commit, "src/a b#c.ts"), `https://raw.githubusercontent.com/a/c/${TS.commit}/src/a%20b%23c.ts`);
});

test("tier/spec labels and tiers run", () => {
  assert.equal(tierSpec("T2", "S3"), "T2/S3");
  assert.equal(tierSpec(null, "S3"), "--/S3");
  assert.equal(tierSpec(undefined, "S0"), "--/S0");
  assert.equal(tierSpec("T9", XSS), "--/S?");
  const claim = {
    tier: "T4",
    steps: ["T0", "T0", "T1", "T2", "T2", "T4"].map((tier, i) => ({ tier, step: `s${i}`, verdict: "accepted" })),
  };
  const runs = tiersRun(claim);
  assert.deepEqual(runs.map((t) => `${t.tier}:${t.run ? "run" : "not run"}`), ["T0:run", "T1:run", "T2:run", "T3:not run", "T4:run", "T5:not run", "T6:not run"]);
  assert.deepEqual(runs[4]!.steps, ["s5: accepted"]);
  assert.equal(tiersRun({}).filter((t) => t.run).length, 0);
  for (const v of ["accepted", "refused", "could-not-tell", "skipped", "weird"]) {
    const view = verdictView(v);
    assert.ok(view.icon && view.text, v);
  }
});

test("data is never inserted as HTML", async () => {
  // Through the view helpers: the string stays one text node and is escaped on output.
  const st = {
    predicate: {
      qedsealVersion: XSS,
      result: {
        head: XSS,
        verdict: XSS,
        claims: [{ function: { name: XSS, file: XSS, startLine: 1, endLine: 2 }, tier: "T2", specLabel: "S3", verdict: "accepted", steps: [{ tier: "T0", step: XSS, verdict: "accepted" }] }],
        weakenings: [{ kind: XSS, file: XSS, line: 3, message: XSS }],
        tools: [{ name: XSS, version: "1" }],
      },
    },
  };
  for (const page of [statementView(st, { kind: "sigstore", identity: XSS, issuer: XSS }, "pending"), repoView("o", "r", SAMPLE_INDEX)]) {
    const out = html(page);
    assert.ok(!out.includes("<img"), out);
    assert.ok(out.includes("&lt;img src=x onerror=alert(1)&gt;"));
    let found = false;
    walk(page, (n) => n.children.forEach((c) => c === XSS && (found = true)));
    assert.ok(found, "the hostile string is a text child, unchanged");
  }
  // The node builder refuses anything that could run script.
  assert.throws(() => h("a", { href: "javascript:alert(1)" }));
  assert.throws(() => h("a", { href: "#/x\" onmouseover=\"a" }));
  assert.throws(() => h("div", { onclick: "alert(1)" }));
  assert.throws(() => h("script"));
  assert.throws(() => h("img onerror=x"));
  // No HTML-parsing sinks anywhere in the viewer's source.
  for (const dir of ["src", "src/verify"]) {
    for (const f of await readdir(join(SITE, dir))) {
      if (!f.endsWith(".ts")) continue;
      const src = await readFile(join(SITE, dir, f), "utf8");
      assert.doesNotMatch(src, /innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(|new Function/, `${dir}/${f}`);
    }
  }
});

test("index.html: CSP, no referrer, no third-party resources, no 'verified'", async () => {
  const page = await readFile(join(SITE, "index.html"), "utf8");
  const csp = page.match(/http-equiv="Content-Security-Policy" content="([^"]+)"/)?.[1];
  assert.equal(
    csp,
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src https://raw.githubusercontent.com https://api.github.com https://rekor.sigstore.dev; base-uri 'none'; form-action 'none'",
  );
  assert.match(page, /<meta name="referrer" content="no-referrer">/);
  assert.doesNotMatch(page, /verified/i);
  assert.doesNotMatch(page, /<script(?![^>]*src="app\.js")/, "only the bundled script");
  assert.doesNotMatch(page, /\sstyle=|<style/, "no inline styles under style-src 'self'");
  for (const m of page.matchAll(/(?:src|href)="([^"]+)"/g)) {
    assert.ok(/^(app\.js|style\.css|data:,|#\/|https:\/\/github\.com\/zeroonething\/qedseal)$/.test(m[1]!), `relative or allowed: ${m[1]}`);
  }
  const css = await readFile(join(SITE, "src/style.css"), "utf8");
  assert.doesNotMatch(css, /@import|url\(/, "no external fonts or images");
  assert.match(css, /prefers-color-scheme: dark/);
  assert.match(css, /:focus-visible/);
});

test("home and not-published pages", async () => {
  const home = homeView();
  const out = html(home);
  assert.match(out, /href="#\/zeroonething\/qedseal-demo"/);
  assert.match(toText(home), /T2\/S3/);
  assert.match(toText(home), /does not re-run the claims/);
  assertAccessible(home);

  const fetchFn = stubFetch({});
  const { page, status } = await finalPage("#/zeroonething/qedseal-demo", fetchFn);
  const text = toText(page);
  assert.match(text, /has published no receipts/);
  assert.match(text, /publish: true/);
  assert.match(text, /qedseal publish\ngit push origin qedseal-receipts/);
  assert.match(status, /published no receipts/);
  assert.equal(fetchFn.calls[0]!.url, "https://raw.githubusercontent.com/zeroonething/qedseal-demo/qedseal-receipts/index.json");
  html(page);
  assertAccessible(notPublishedView("o", "r"));
});

test("anonymous requests only: no credentials, no referrer, only raw.githubusercontent.com", async () => {
  const fetchFn = stubFetch(await vectorRoutes(PY, { "src/shopapi/pricing.py": "src/shopapi/pricing.py" }));
  await finalPage(`#/${PY.owner}/${PY.repo}/${PY.commit}`, fetchFn);
  assert.ok(fetchFn.calls.length >= 3);
  for (const c of fetchFn.calls) {
    assert.ok(c.url.startsWith("https://raw.githubusercontent.com/"), c.url);
    assert.equal(c.init?.credentials, "omit");
    assert.equal(c.init?.referrerPolicy, "no-referrer");
    assert.equal(new Headers(c.init?.headers).has("authorization"), false);
  }
});

test("repo page lists receipts newest first with verdict and tier/spec pairs", async () => {
  const fetchFn = stubFetch({
    "https://raw.githubusercontent.com/zeroonething/qedseal-demo/qedseal-receipts/index.json": JSON.stringify(SAMPLE_INDEX),
  });
  const { page, status } = await finalPage("#/zeroonething/qedseal-demo", fetchFn);
  const out = html(page);
  const text = toText(page);
  assert.match(status, /Loaded 2 receipt/);
  assert.ok(out.indexOf(PY.commit.slice(0, 12)) < out.indexOf(TS.commit.slice(0, 12)), "newest first");
  assert.match(out, new RegExp(`href="#/zeroonething/qedseal-demo/${PY.commit}"`));
  for (const s of ["T4/S3", "T2/S3", "--/S1", "accepted", "refused", "ed25519:0123456789abcdef", "qedseal.yml@refs/pull/6/merge"]) {
    assert.ok(text.includes(s), s);
  }
  assertAccessible(page);
});

test("repo page errors say what to do next", async () => {
  const url = "https://raw.githubusercontent.com/o/r/qedseal-receipts/index.json";
  for (const [code, want] of [[403, /limiting requests.*Wait a few minutes/], [429, /limiting requests/], [500, /HTTP 500.*Reload/]] as const) {
    const { page } = await finalPage("#/o/r", stubFetch({ [url]: code }));
    assert.match(toText(page), want);
  }
  const offline: Fetch = async () => {
    throw new TypeError("Failed to fetch");
  };
  assert.match(toText((await finalPage("#/o/r", offline)).page), /Could not reach raw\.githubusercontent\.com.*reload/);
  assert.match(toText((await finalPage("#/o/r", stubFetch({ [url]: "{not json" }))).page), /not valid JSON/);
  assert.match(toText((await finalPage("#/o/r", stubFetch({ [url]: '{"schema":"x"}' }))).page), /receipt-index\/v0/);
  const bad = await finalPage("#/a b/c", stubFetch({}));
  assert.match(toText(bad.page), /letters, digits/);
});

test("receipt page: claims with tiers run and not run, then a passing browser check", async () => {
  const fetchFn = stubFetch(await vectorRoutes(PY, { "src/shopapi/pricing.py": "src/shopapi/pricing.py" }));
  const { page, status, stages } = await finalPage(`#/${PY.owner}/${PY.repo}/${PY.commit}`, fetchFn);
  assert.deepEqual(stages.slice(0, 2), ["Loading the receipt", "Receipt loaded; running checks"]);
  const text = toText(page).replace(/\s+/g, " ");
  const out = html(page);
  assert.match(status, /^Signature checks passed\. Full re-run: qedseal verify --repo zeroonething\/qedseal-demo-python b3d4375/);
  assert.match(text, /Signature checks passed/);
  assert.match(text, /do not re-run the claims/);
  assert.match(out, /data-text="qedseal verify --repo zeroonething\/qedseal-demo-python b3d43754303578af21935dee347bac5f5ec6e3a2"/);
  // Each claim, its location, its tier/spec pair and every tier run or not run.
  assert.match(text, /clamp T4\/S3/);
  assert.match(text, /apply_discount T2\/S3/);
  assert.match(text, /src\/shopapi\/pricing\.py:\d+-\d+/);
  assert.match(text, /T3 not run/);
  assert.match(text, /T4 run \(crosshair: accepted\)/);
  assert.match(text, /T5 not run/);
  for (const s of ["Head", "Base", "Adapter", "python", "QEDseal version", "0.3.1", "Tools", "Settings", "Weakenings (0)", "Sigstore keyless"]) {
    assert.ok(text.includes(s), s);
  }
  // Every check with its status in words.
  for (const id of ["commit", "payload-type", "statement", "signature", "certificate-chain", "identity", "rekor-inclusion", "envelope-match", "sct", "subjects"]) {
    assert.ok(text.includes(`(${id})`), id);
  }
  assert.match(text, /not checked.*checked by `qedseal verify`, not in the browser/s);
  assertAccessible(page);

  // While the check runs, the statement is labelled as not yet checked.
  let pending: VNode | null = null;
  await loadPage(parseRoute(`#/${PY.owner}/${PY.repo}/${PY.commit}`), (p, s) => {
    if (s === "Receipt loaded; running checks") pending = p;
  }, fetchFn, NOW);
  assert.match(toText(pending!), /has not been checked yet/);
  html(pending!);
});

test("receipt page: a tampered receipt reads NOT VALID with its failing checks", async () => {
  // The demo receipt, with the file at the commit changed after signing.
  const fetchFn = stubFetch(await vectorRoutes(TS, { "src/pricing.ts": "src/pricing.ts" }, { vector: "sigstore-subject-differs" }));
  const { page, status } = await finalPage(`#/${TS.owner}/${TS.repo}/${TS.commit}`, fetchFn);
  assert.match(status, /^NOT VALID: subjects\./);
  assert.match(toText(page), /FAILED, so do not rely on what it says/);
  assert.match(toText(page).replace(/\s+/g, " "), /T2 run \(properties: skipped\)/);
  html(page);
  assertAccessible(page);

  // A receipt file published under another commit's name.
  const local = JSON.parse(await readFile(join(VECTORS, "local/receipt.json"), "utf8"));
  const raw = "https://raw.githubusercontent.com/o/r";
  const mismatch = await finalPage(`#/o/r/${TS.commit}`, stubFetch({ [`${raw}/qedseal-receipts/receipts/${TS.commit}.json`]: JSON.stringify(local) }));
  assert.match(mismatch.status, /^NOT VALID: commit, /);
  html(mismatch.page);

  // No receipt published for the commit.
  const none = await finalPage(`#/o/r/${TS.commit}`, stubFetch({}));
  assert.match(toText(none.page), /published no receipt for commit/);

  // Every vector renders without the forbidden word, valid or not.
  const expected = JSON.parse(await readFile(join(VECTORS, "expected.json"), "utf8"));
  const { verifyReceipt } = await import("../src/verify/verify.ts");
  for (const name of Object.keys(expected.vectors)) {
    const receipt = JSON.parse(await readFile(join(VECTORS, name, "receipt.json"), "utf8"));
    const result = await verifyReceipt({ receipt, config: null, fetchFile: async () => null, now: NOW });
    html(checkPanelView(result, "o", "r", TS.commit));
  }
});

test("live: raw.githubusercontent.com for zeroonething/qedseal-demo", { skip: !process.env.QEDSEAL_LIVE_TESTS && "set QEDSEAL_LIVE_TESTS=1" }, async () => {
  const r = await fetchIndex("zeroonething", "qedseal-demo");
  // Not published yet: the not-published path. Once the demo publishes, a valid index.
  if (r.kind === "ok") assert.ok(Array.isArray(r.index.receipts));
  else assert.equal(r.kind, "not-published");
  console.log(`live index for zeroonething/qedseal-demo: ${r.kind}`);
});
