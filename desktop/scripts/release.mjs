// Builds the installer without the builder's own folder names inside it.
// Rust normally embeds full source paths, which include the username.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const project = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const cargo = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const rustup = process.env.RUSTUP_HOME ?? join(homedir(), ".rustup");
// When several match, the last one wins, so the general rule goes first.
const flags = [
  [homedir(), "home"],
  [rustup, "rustup"],
  [cargo, "cargo"],
  [project, "pastehop"],
].map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
if (process.platform === "win32") flags.push("-Clink-arg=/PDBALTPATH:%_PDB%");

const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") };
// The encryption library is C, and Microsoft's compiler reads extra options from CL.
if (process.platform === "win32") {
  env.CL = `${process.env.CL ?? ""} "/d1trimfile:${homedir()}"`.trim();
}

const run = (command, cwd) => {
  const { status } = spawnSync(command, { cwd, shell: true, stdio: "inherit", env });
  if (status !== 0) process.exit(status ?? 1);
};
// Cargo does not notice a changed CL, so that library is always built fresh.
run("cargo clean --release -p aws-lc-sys", join(project, "src-tauri"));
run("npx tauri build", project);

// Refuse to hand over an app that still names whoever built it.
const suffix = process.platform === "win32" ? ".exe" : "";
const app = readFileSync(join(project, "src-tauri", "target", "release", `pastehop${suffix}`));
for (const encoding of ["utf8", "utf16le"]) {
  if (app.includes(Buffer.from(homedir(), encoding))) {
    console.error("The app still contains your home folder path. Do not publish it.");
    process.exit(1);
  }
}
console.log("Checked: no personal folder names inside the app.");
