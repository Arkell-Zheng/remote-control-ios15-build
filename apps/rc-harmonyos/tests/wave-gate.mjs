import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const HOOK_SPECIFIER = './tests/ts-resolve-hook.mjs';

export const WAVES = {
  '0': [
    'tests/model/AudioState.test.ts',
    'tests/model/FeedbackPrefs.test.ts',
    'tests/model/SessionPhase.test.ts',
    'tests/model/VdisplaySpec.test.ts',
    'tests/model/WindowCardOrder.test.ts',
    'tests/ui/AppPrefsL10n.test.ts',
  ],
  '1': [],
  '2': [],
};

function usage() {
  return [
    'Usage:',
    '  node tests/wave-gate.mjs --wave <0|1|2|all>',
    '  node tests/wave-gate.mjs <test-file.test.ts> [...]',
  ].join('\n');
}

function parseArgs(argv) {
  let wave = null;
  const files = [];

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--wave') {
      if (i + 1 >= argv.length) {
        throw new Error('Missing value for --wave');
      }
      wave = argv[++i];
    } else if (arg.startsWith('--wave=')) {
      wave = arg.slice('--wave='.length);
    } else if (arg === '-h' || arg === '--help') {
      console.log(usage());
      process.exit(0);
    } else if (arg.startsWith('-')) {
      throw new Error(`Unknown option: ${arg}`);
    } else {
      files.push(arg);
    }
  }

  if (wave !== null && files.length > 0) {
    throw new Error('Specify either --wave or explicit test files, not both');
  }

  if (wave !== null) {
    if (wave === 'all') {
      return [...WAVES['0'], ...WAVES['1'], ...WAVES['2']];
    }
    if (!Object.prototype.hasOwnProperty.call(WAVES, wave)) {
      throw new Error(`Invalid wave "${wave}". Expected 0, 1, 2, or all`);
    }
    return [...WAVES[wave]];
  }

  if (files.length === 0) {
    throw new Error(`No wave or test files specified.\n${usage()}`);
  }

  return files;
}

function validateFiles(rawFiles) {
  if (rawFiles.length === 0) {
    throw new Error('Test file list is empty; at least one .test.ts file is required');
  }

  const seen = new Set();
  const resolved = [];

  for (const raw of rawFiles) {
    if (/[*?\[\]]/.test(raw)) {
      throw new Error(`Glob pattern not allowed: "${raw}". List .test.ts files explicitly`);
    }
    if (!raw.endsWith('.test.ts')) {
      throw new Error(`Expected a .test.ts file, got: "${raw}"`);
    }
    const abs = path.isAbsolute(raw) ? path.resolve(raw) : path.resolve(PROJECT_ROOT, raw);
    if (!fs.existsSync(abs) || !fs.statSync(abs).isFile()) {
      throw new Error(`Missing test file: ${abs}`);
    }
    const key = abs.toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      resolved.push(abs);
    }
  }

  return resolved;
}

function normalizePathKey(p) {
  return path.resolve(p).toLowerCase();
}

function parseTapSummary(stdout, files) {
  const counts = {
    tests: null,
    pass: null,
    fail: null,
    cancelled: null,
    skipped: null,
    todo: null,
  };
  const fileKeyToPath = new Map(files.map((f) => [normalizePathKey(f), f]));
  const emptyFiles = [];

  for (const line of stdout.split(/\r?\n/)) {
    const m = /^#\s+(tests|pass|fail|cancelled|skipped|todo)\s+(\d+)\s*$/.exec(line);
    if (m) {
      counts[m[1]] = Number.parseInt(m[2], 10);
      continue;
    }
    const okMatch = /^ok\s+\d+\s+-\s+(.+?)(?:\s+#.*)?$/.exec(line);
    if (okMatch) {
      const unescaped = okMatch[1].replace(/\\\\/g, '\\').trim();
      const candidate = path.isAbsolute(unescaped)
        ? normalizePathKey(unescaped)
        : normalizePathKey(path.resolve(PROJECT_ROOT, unescaped));
      const matched = fileKeyToPath.get(candidate);
      if (matched && !emptyFiles.includes(matched)) {
        emptyFiles.push(matched);
      }
    }
  }

  return { counts, emptyFiles };
}

function main() {
  let files;
  try {
    files = validateFiles(parseArgs(process.argv.slice(2)));
  } catch (err) {
    console.error(`wave-gate ERROR: ${err.message}`);
    process.exit(1);
  }

  const hookAbs = path.resolve(PROJECT_ROOT, HOOK_SPECIFIER);
  if (!fs.existsSync(hookAbs)) {
    console.error(`wave-gate ERROR: Missing resolve hook at ${hookAbs}`);
    process.exit(1);
  }

  const args = [
    '--experimental-transform-types',
    '--import',
    HOOK_SPECIFIER,
    '--test',
    '--test-reporter=tap',
    ...files,
  ];

  const result = spawnSync(process.execPath, args, {
    cwd: PROJECT_ROOT,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  if (result.stdout) {
    process.stdout.write(result.stdout);
  }
  if (result.stderr) {
    process.stderr.write(result.stderr);
  }

  if (result.error) {
    console.error(`wave-gate FAIL: Failed to spawn node: ${result.error.message}`);
    process.exit(1);
  }

  const { counts, emptyFiles } = parseTapSummary(result.stdout || '', files);
  const discrepancies = [];

  if (result.status !== 0) {
    discrepancies.push(`node exited with status ${result.status ?? result.signal}`);
  }
  if (emptyFiles.length > 0) {
    discrepancies.push(`file(s) registered 0 tests: ${emptyFiles.join(', ')}`);
  }
  if (counts.tests === null) {
    discrepancies.push('missing TAP "# tests" summary');
  } else if (counts.tests <= 0) {
    discrepancies.push(`registered test count is ${counts.tests} (must be > 0)`);
  }
  if (counts.fail === null || counts.fail > 0) {
    discrepancies.push(`fail count is ${counts.fail}`);
  }
  if (counts.cancelled === null || counts.cancelled > 0) {
    discrepancies.push(`cancelled count is ${counts.cancelled}`);
  }
  if (counts.skipped === null || counts.skipped > 0) {
    discrepancies.push(`unexpected skip count is ${counts.skipped}`);
  }
  if (counts.todo === null || counts.todo > 0) {
    discrepancies.push(`unexpected todo count is ${counts.todo}`);
  }
  if (counts.tests !== null && counts.pass !== counts.tests) {
    discrepancies.push(`pass count (${counts.pass}) !== total tests (${counts.tests})`);
  }

  if (discrepancies.length > 0) {
    console.error(`wave-gate FAIL: ${discrepancies.join('; ')}`);
    process.exit(1);
  }

  console.log(`wave-gate PASS: ${counts.pass}/${counts.tests} tests passed across ${files.length} file(s)`);
}

if (fileURLToPath(import.meta.url) === path.resolve(process.argv[1] || '')) {
  main();
}
