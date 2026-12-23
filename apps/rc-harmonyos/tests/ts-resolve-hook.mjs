import fs from 'node:fs';
import { registerHooks } from 'node:module';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PROJECT_ROOT_LOWER = PROJECT_ROOT.toLowerCase();

function isInsideProject(targetPath) {
  const normalized = path.resolve(targetPath);
  const lower = normalized.toLowerCase();
  return lower === PROJECT_ROOT_LOWER || lower.startsWith(PROJECT_ROOT_LOWER + path.sep);
}

function checkExactCaseFile(targetPath) {
  const rel = path.relative(PROJECT_ROOT, targetPath);
  if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) {
    return { exists: false, caseMismatch: false };
  }

  let cur = PROJECT_ROOT;
  for (const seg of rel.split(path.sep)) {
    let entries;
    try {
      entries = fs.readdirSync(cur);
    } catch {
      return { exists: false, caseMismatch: false };
    }
    if (!entries.includes(seg)) {
      const ciMatch = entries.find((e) => e.toLowerCase() === seg.toLowerCase());
      return { exists: false, caseMismatch: Boolean(ciMatch), actualSegment: ciMatch };
    }
    cur = path.join(cur, seg);
  }

  try {
    return { exists: fs.statSync(cur).isFile(), caseMismatch: false };
  } catch {
    return { exists: false, caseMismatch: false };
  }
}

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (
      !context.parentURL ||
      !context.parentURL.startsWith('file:') ||
      specifier.startsWith('@kit.') ||
      specifier.endsWith('.ets') ||
      !(specifier.startsWith('./') || specifier.startsWith('../')) ||
      path.posix.extname(specifier) !== ''
    ) {
      return nextResolve(specifier, context);
    }

    const parentPath = fileURLToPath(context.parentURL);
    if (!isInsideProject(parentPath)) {
      return nextResolve(specifier, context);
    }

    const candidatePath = path.resolve(path.dirname(parentPath), `${specifier}.ts`);
    if (!isInsideProject(candidatePath)) {
      return nextResolve(specifier, context);
    }

    const check = checkExactCaseFile(candidatePath);
    if (check.exists) {
      return nextResolve(pathToFileURL(candidatePath).href, context);
    }

    if (check.caseMismatch) {
      const err = new Error(
        `Case-sensitive import mismatch for "${specifier}" from "${parentPath}" (filesystem has "${check.actualSegment}")`
      );
      err.code = 'ERR_MODULE_NOT_FOUND';
      throw err;
    }

    return nextResolve(specifier, context);
  },
});
