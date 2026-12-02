/**
 * Build crates/resample-wasm into src/lib/render/resample_wasm/ for Vite import.
 *
 * Requires: rustup target wasm32-unknown-unknown, wasm-pack on PATH.
 */
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const crate = join(root, "crates", "resample-wasm");
const outDir = join(root, "src", "lib", "render", "resample_wasm");
const pkgDir = join(crate, "pkg");

const env = {
  ...process.env,
  RUSTFLAGS: "-C target-feature=+simd128",
};

console.log("Building resample-wasm (release, simd128)…");
const result = spawnSync(
  "wasm-pack",
  ["build", "--target", "web", "--release", "--out-dir", "pkg", "--out-name", "resample_wasm"],
  { cwd: crate, env, stdio: "inherit", shell: true },
);
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}

mkdirSync(outDir, { recursive: true });
for (const name of ["resample_wasm.js", "resample_wasm_bg.wasm", "resample_wasm.d.ts"]) {
  const from = join(pkgDir, name);
  if (!existsSync(from)) {
    console.error(`missing ${from}`);
    process.exit(1);
  }
  cpSync(from, join(outDir, name));
}

// Tiny ESM re-export so workers can `import init, { resample_rgba, kind_from_name }`.
writeFileSync(
  join(outDir, "index.js"),
  `export { default, resample_rgba, kind_from_name } from "./resample_wasm.js";\n`,
);
writeFileSync(
  join(outDir, "index.d.ts"),
  `export { default, resample_rgba, kind_from_name } from "./resample_wasm";\n`,
);

const wasmBytes = readFileSync(join(outDir, "resample_wasm_bg.wasm")).length;
console.log(`OK → ${outDir} (wasm ${wasmBytes} bytes)`);

// Drop wasm-pack's package.json noise from pkg (optional cleanup).
try {
  rmSync(join(pkgDir, ".gitignore"), { force: true });
} catch {
  // ignore
}
