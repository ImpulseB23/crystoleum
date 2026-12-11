// Puts the FFmpeg the app ships with where Tauri expects a bundled program. The build is
// pinned by its checksum, and nothing is downloaded when it's already there.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const VERSION = "9.1";
const ARCHIVE = `ffmpeg-${VERSION}-essentials_build`;
const URL = `https://github.com/GyanD/codexffmpeg/releases/download/${VERSION}/${ARCHIVE}.zip`;
const SHA256 = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";

const dir = path.resolve(import.meta.dirname, "../src-tauri/binaries");
const triple = execFileSync("rustc", ["--print", "host-tuple"]).toString().trim();
const target = path.join(dir, `ffmpeg-${triple}.exe`);
const stamp = path.join(dir, "ffmpeg.version");

if (fs.existsSync(target) && fs.existsSync(stamp) && fs.readFileSync(stamp, "utf8") === SHA256) {
  process.exit(0);
}

console.log(`fetching FFmpeg ${VERSION}`);
const response = await fetch(URL);
if (!response.ok) throw new Error(`${URL}: ${response.status}`);
const zip = Buffer.from(await response.arrayBuffer());
const sum = createHash("sha256").update(zip).digest("hex");
if (sum !== SHA256) throw new Error(`FFmpeg checksum is ${sum}, expected ${SHA256}`);

const work = fs.mkdtempSync(path.join(os.tmpdir(), "ffmpeg-"));
try {
  fs.writeFileSync(path.join(work, "ffmpeg.zip"), zip);
  // Windows' own tar reads zip files. Git's, which can come first on the path, doesn't.
  const tar = path.join(process.env.SystemRoot, "System32", "tar.exe");
  execFileSync(tar, ["-xf", "ffmpeg.zip", `${ARCHIVE}/bin/ffmpeg.exe`], { cwd: work });
  fs.mkdirSync(dir, { recursive: true });
  fs.copyFileSync(path.join(work, ARCHIVE, "bin", "ffmpeg.exe"), target);
  fs.writeFileSync(stamp, SHA256);
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
