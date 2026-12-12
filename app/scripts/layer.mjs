// Builds the Vulkan layer and puts it where Tauri picks it up as a file to bundle.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");
const cargo = (args, options) => execFileSync("cargo", args, { cwd: root, ...options });

cargo(["build", "--release", "-p", "crystoleum-vklayer", "--lib"], { stdio: "inherit" });
const metadata = cargo(["metadata", "--format-version", "1", "--no-deps"], {
  encoding: "utf8",
  maxBuffer: 64 * 1024 * 1024,
});
const built = path.join(JSON.parse(metadata).target_directory, "release", "crystoleum_vklayer.dll");

const dir = path.resolve(import.meta.dirname, "../src-tauri/binaries");
fs.mkdirSync(dir, { recursive: true });
fs.copyFileSync(built, path.join(dir, "crystoleum_vklayer.dll"));
