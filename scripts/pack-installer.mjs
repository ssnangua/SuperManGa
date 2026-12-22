/**
 * Rename the Tauri NSIS setup exe to the release naming scheme:
 *   SuperManGa-{ver}-windows-x64-setup.exe
 *
 * Tauri emits SuperManGa_{ver}_x64-setup.exe under bundle/nsis.
 * Run after `tauri build --bundles nsis`.
 */
import { existsSync, readdirSync, renameSync, rmSync, statSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";

const SAFE_NAME = "SuperManGa";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const tauri = JSON.parse(
  readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"),
);
const version = tauri.version || pkg.version;
const destName = `${SAFE_NAME}-${version}-windows-x64-setup.exe`;
const tauriPrefix = `${SAFE_NAME}_${version}_`.toLowerCase();

const nsisDir = join(root, "src-tauri/target/release/bundle/nsis");
if (!existsSync(nsisDir) || !statSync(nsisDir).isDirectory()) {
  console.error(`Missing ${nsisDir}. Run tauri build --bundles nsis first.`);
  process.exit(1);
}

const setups = readdirSync(nsisDir)
  .filter((name) => name.toLowerCase().endsWith(".exe"))
  .map((name) => join(nsisDir, name))
  .filter((path) => statSync(path).isFile());

if (setups.length === 0) {
  console.error(`No NSIS setup exe in ${nsisDir}.`);
  process.exit(1);
}

const dest = join(nsisDir, destName);
// Only accept this version's freshly emitted Tauri setup, or an already
// renamed dest from the same version. A leftover SuperManGa-*-setup.exe
// from another version must not be renamed into the new filename.
const tauriSetup = setups.find((path) => {
  const name = basename(path).toLowerCase();
  return name.startsWith(tauriPrefix) && name.endsWith("-setup.exe");
});
const source =
  tauriSetup ||
  setups.find((path) => path.toLowerCase() === dest.toLowerCase());

if (!source) {
  console.error(
    `No NSIS setup for version ${version} in ${nsisDir}. Found: ${setups
      .map((path) => basename(path))
      .join(", ")}`,
  );
  process.exit(1);
}

if (source.toLowerCase() !== dest.toLowerCase()) {
  if (existsSync(dest)) rmSync(dest);
  renameSync(source, dest);
}

for (const name of readdirSync(nsisDir)) {
  if (!name.toLowerCase().endsWith(".exe")) continue;
  if (name.toLowerCase() === destName.toLowerCase()) continue;
  try {
    rmSync(join(nsisDir, name));
  } catch {
    // ignore locked leftovers
  }
}

console.log(`Installer: ${dest}`);
