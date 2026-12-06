import { spawnSync } from "node:child_process";
import { renameSync, rmSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scripts = dirname(fileURLToPath(import.meta.url));
const web = resolve(scripts, "..");
const root = resolve(web, "..");
const outDir = resolve(root, "target/wasm-pure");
const input = resolve(root, "target/wasm32-unknown-unknown/wasm-release/codegraph_viz_web.wasm");

function run(command, args, cwd = root) {
  const result = spawnSync(command, args, {
    cwd,
    stdio: "inherit",
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${command} exited with ${result.status}`);
}

run("cargo", [
  "+nightly",
  "build",
  "-Z", "build-std=std,panic_abort",
  "-Z", "build-std-features=optimize_for_size",
  "-p", "codegraph-viz-web",
  "--target", "wasm32-unknown-unknown",
  "--profile", "wasm-release",
]);
rmSync(outDir, { recursive: true, force: true });
run("wasm-bindgen", [
  "--target", "web",
  "--remove-name-section",
  "--remove-producers-section",
  "--out-dir", outDir,
  input,
]);
const wasm = resolve(outDir, "codegraph_viz_web_bg.wasm");
const optimized = resolve(outDir, "codegraph_viz_web_bg.opt.wasm");
run(process.execPath, [
  resolve(web, "node_modules/binaryen/bin/wasm-opt"),
  "-Oz", "--converge", "--enable-bulk-memory", "--strip-debug", "--strip-producers", wasm, "-o", optimized,
], web);
renameSync(optimized, wasm);
const bytes = statSync(wasm).size;
if (bytes >= 500 * 1024) throw new Error(`WASM size gate failed: ${bytes} bytes`);
console.log(`codegraph_viz_web_bg.wasm: ${bytes} bytes (${(bytes / 1024).toFixed(1)} KiB)`);
