// Prepares a release: moves CHANGELOG.md's "Unreleased" notes into the new version, sets the
// version everywhere it lives, then commits and tags. Pushing the tag starts the GitHub build.
//
//   npm run release 0.2.0
//   git push --follow-tags
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const root = new URL("../", import.meta.url);
const file = (p) => new URL(p, root);
const read = (p) => readFileSync(file(p), "utf8");
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();

const version = process.argv[2]?.replace(/^v/, "");
if (!version || !/^\d+\.\d+\.\d+$/.test(version)) fail("Usage: npm run release <version>, e.g. npm run release 0.2.0");

const current = JSON.parse(read("src-tauri/tauri.conf.json")).version;
if (compare(version, current) <= 0) fail(`${version} isn't newer than the current version ${current}.`);
if (git("tag", "--list", `v${version}`)) fail(`The tag v${version} already exists.`);
if (git("status", "--porcelain", "--untracked-files=no", "--", ".", ":!src/assets/brand"))
  fail("Commit or stash your changes first (the release commit should only hold the version bump).");

// CHANGELOG.md: "## [Unreleased]" notes become "## [version] - date", with a fresh empty Unreleased above.
const changelog = read("CHANGELOG.md");
const lines = changelog.split(/\r?\n/);
const start = lines.findIndex((l) => l.startsWith("## [Unreleased]"));
if (start < 0) fail('CHANGELOG.md needs a "## [Unreleased]" section.');
const end = lines.findIndex((l, i) => i > start && l.startsWith("## "));
const notes = lines.slice(start + 1, end < 0 ? undefined : end).join("\n").trim();
if (!notes) fail("Nothing under Unreleased in CHANGELOG.md: write what changed first.");
const date = new Date().toISOString().slice(0, 10);
lines.splice(start, (end < 0 ? lines.length : end) - start, "## [Unreleased]", "", `## [${version}] - ${date}`, "", notes, "");
writeFileSync(file("CHANGELOG.md"), lines.join("\n"));

// The version, everywhere it lives.
setJson("package.json", (j) => (j.version = version));
setJson("package-lock.json", (j) => {
  j.version = version;
  if (j.packages?.[""]) j.packages[""].version = version;
});
setJson("src-tauri/tauri.conf.json", (j) => (j.version = version));
replaceOnce("src-tauri/Cargo.toml", /^version = "[^"]+"/m, `version = "${version}"`);
replaceOnce("src-tauri/Cargo.lock", /(name = "shelf"\r?\nversion = )"[^"]+"/, `$1"${version}"`);

git("add", "CHANGELOG.md", "package.json", "package-lock.json", "src-tauri/tauri.conf.json", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock");
git("commit", "-m", `Release v${version}`);
git("tag", "-a", `v${version}`, "-m", `Shelf v${version}`);
console.log(`Tagged v${version}. Publish it with:\n\n  git push --follow-tags\n`);

function setJson(p, change) {
  const text = read(p);
  const json = JSON.parse(text);
  change(json);
  writeFileSync(file(p), JSON.stringify(json, null, 2) + (text.endsWith("\n") ? "\n" : ""));
}

function replaceOnce(p, pattern, replacement) {
  const text = read(p);
  if (!pattern.test(text)) fail(`Couldn't find the version in ${p}.`);
  writeFileSync(file(p), text.replace(pattern, replacement));
}

function compare(a, b) {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] - pb[i];
  return 0;
}

function fail(message) {
  console.error(message);
  process.exit(1);
}
