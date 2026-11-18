import { api } from "./api";

/** What to launch for a manual game, prefilled from an .exe or a Windows shortcut. */
export interface LaunchTarget {
  title: string;
  exePath: string;
  launchArgs: string;
  workingDir: string;
}

export const PROGRAM_RE = /\.(exe|bat|cmd)$/i;
export const ADDABLE_RE = /\.(exe|bat|cmd|lnk)$/i;
export const ADDABLE_EXTENSIONS = ["exe", "lnk", "bat", "cmd"];

/** Turns a dropped/picked file into a launch target. Shortcuts are resolved to their exe, args and "Start in" folder. */
export async function targetFromFile(path: string): Promise<LaunchTarget> {
  if (/\.lnk$/i.test(path)) {
    const s = await api.resolveShortcut(path);
    if (!PROGRAM_RE.test(s.target)) {
      throw `The shortcut "${s.name}" points to ${s.target}, which isn't a program (.exe).`;
    }
    return { title: s.name, exePath: s.target, launchArgs: s.arguments ?? "", workingDir: s.workingDir ?? "" };
  }
  return { title: titleFromExe(path), exePath: path, launchArgs: "", workingDir: "" };
}

export function titleFromExe(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? "";
  return file
    .replace(PROGRAM_RE, "")
    .replace(/[_.-]+/g, " ")
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .trim();
}
