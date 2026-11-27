// Prints one version's section of CHANGELOG.md (without its heading): the release notes for
// GitHub and for Shelf's "What's new". Fails when the section is missing or empty, or when the
// version doesn't match the app's, so a release never goes out without notes or mislabeled.
//
//   node scripts/changelog.mjs 0.2.0
import { readFileSync } from "node:fs";

const version = process.argv[2]?.replace(/^v/, "");
if (!version) fail("Usage: node scripts/changelog.mjs <version>");

const conf = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
if (conf.version !== version) fail(`The tag says ${version}, but tauri.conf.json says ${conf.version}.`);

const notes = section(readFileSync(new URL("../CHANGELOG.md", import.meta.url), "utf8"), version);
if (notes === null) fail(`CHANGELOG.md has no "## [${version}]" section.`);
if (!notes) fail(`The CHANGELOG.md section for ${version} is empty.`);
process.stdout.write(notes + "\n");

/** The body of the "## [version]" section, trimmed; null when there's no such section. */
export function section(changelog, version) {
  const lines = changelog.split(/\r?\n/);
  const start = lines.findIndex((l) => l.startsWith(`## [${version}]`));
  if (start < 0) return null;
  const end = lines.findIndex((l, i) => i > start && l.startsWith("## "));
  return lines
    .slice(start + 1, end < 0 ? undefined : end)
    .join("\n")
    .trim();
}

function fail(message) {
  console.error(message);
  process.exit(1);
}
