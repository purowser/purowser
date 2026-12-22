// Purowser's skill: how an agent does web tasks with the browser's tools, as an Agent Skill (a folder that holds
// SKILL.md: a name and a description in its head, the instructions after it). The file ships in this package; it is
// a copy of the one kept with the browser's code.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** The skill, read. */
export interface Skill {
  name: string;
  /** What a host shows a model so it can decide to load the skill. */
  description: string;
  /** The instructions. */
  text: string;
  /** Its folder, the one that holds SKILL.md. */
  path: string;
}

/** The folder that holds the skill's folder: what a host that loads skills from folders takes as a path. */
export function skillsPath(): string {
  // Beside `src` in the repository and beside `dist` in the package.
  return join(dirname(dirname(fileURLToPath(import.meta.url))), "skills");
}

/** Purowser's skill, read from the package. */
export function skill(): Skill {
  const path = join(skillsPath(), "purowser");
  return parseSkill(readFileSync(join(path, "SKILL.md"), "utf8"), path);
}

/** A SKILL.md's head (`key: value` lines between two `---` lines) and the text after it. */
export function parseSkill(source: string, path = ""): Skill {
  const lines = source.split("\n");
  if (lines[0]?.trim() !== "---") throw new Error("a skill starts with its head, between two --- lines");
  const end = lines.findIndex((line, i) => i > 0 && line.trim() === "---");
  if (end < 0) throw new Error("a skill's head ends with a --- line");
  const head: Record<string, string> = {};
  for (const line of lines.slice(1, end)) {
    const colon = line.indexOf(":");
    if (colon > 0) head[line.slice(0, colon).trim()] = line.slice(colon + 1).trim();
  }
  if (!head.name || !head.description) throw new Error("a skill's head names it and describes it");
  return { name: head.name, description: head.description, text: lines.slice(end + 1).join("\n").trim() + "\n", path };
}
