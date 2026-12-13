// Prepare the Tauri (Linux, no Electron) resources: one self-contained
// backend bundle (browserHost + historian + cloud) that runs on a plain
// Node binary, plus a copy of the built web UI and the protobuf set.

import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const root = process.cwd();
const out = join(root, "src-tauri", "resources");
const backend = join(out, "backend");
mkdirSync(backend, { recursive: true });

const esbuild = join(root, "node_modules", ".bin", "esbuild");
if (!existsSync(esbuild)) {
  throw new Error("esbuild not found: run npm install first");
}
execFileSync(
  esbuild,
  [
    "server/browserHost.mts",
    "--bundle",
    "--platform=node",
    "--target=node22",
    "--format=esm",
    // Bundled CJS deps (undici) call require() at runtime; in pure ESM that is
    // undefined, so esbuild's shim throws. Give it a real one.
    '--banner:js=import { createRequire } from "node:module"; const require = createRequire(import.meta.url);',
    "--log-level=warning",
    "--outfile=" + join(backend, "browserHost.mjs"),
  ],
  { stdio: "inherit" },
);
cpSync(join(root, "public", "dish.protoset"), join(backend, "dish.protoset"));

const dist = join(root, "dist");
if (existsSync(dist)) {
  rmSync(join(out, "dist"), { recursive: true, force: true });
  cpSync(dist, join(out, "dist"), { recursive: true });
} else {
  console.warn("[tauri] dist/ missing - run npm run build first");
}
console.log("[tauri] backend ready in " + backend);
