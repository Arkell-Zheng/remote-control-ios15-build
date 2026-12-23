import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { pathToFileURL } from 'node:url';

const tag = process.env.TAG || '';
const exePath = process.env.EXE_PATH || '';
const apkPath = (process.env.APK_PATH || '').trim();
const ipaPath = (process.env.IPA_PATH || '').trim();
const hapPath = (process.env.HAP_PATH || '').trim();
const assetsDir = (process.env.ASSETS_DIR || '').trim();
const manifestOut = process.env.OUT_MANIFEST !== undefined ? process.env.OUT_MANIFEST.trim() : 'latest.json';
const githubRepo = process.env.GITHUB_REPO || '';
const cnbRepo = (process.env.CNB_REPO || '').trim();
const signingKeyHex = (process.env.UPDATE_SIGNING_KEY || '').trim();
const cnbToken = (process.env.CNB_TOKEN || '').trim();
const notesEnv = (process.env.NOTES || '').trim();
const inheritAndroid = process.env.INHERIT_ANDROID === '1';
const inheritPc = process.env.INHERIT_PC === '1';
const prevManifestUrl = (process.env.PREV_MANIFEST_URL || '').trim();

const zipPaths = { arm64: process.env.MACOS_ARM64_PATH?.trim(), x86_64: process.env.MACOS_X86_64_PATH?.trim() };
const macOut = (process.env.OUT_MACOS_MANIFEST ?? 'latest-macos.json').trim();
const inheritMac = process.env.INHERIT_MACOS === '1';

function stripTagPrefix(rawTag) {
  return rawTag.replace(/^(?:pc-|android-|macos-|linux-|ios-|ohos-|relay-)?v/, '');
}

function resolveReleaseNotes(rawTag, version) {
  if (notesEnv) return notesEnv;
  const keys = [rawTag, version].filter(Boolean);
  if (keys.length === 0) return '';
  try {
    const changelogPath = path.resolve('CHANGELOG.md');
    if (!fs.existsSync(changelogPath)) return '';
    const md = fs.readFileSync(changelogPath, 'utf8');
    for (const key of keys) {
      const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const re = new RegExp(`^##\\s+v?${escaped}(?=$|\\s)[^\\n]*\\n([\\s\\S]*?)(?=^##\\s+|$(?!\\n))`, 'm');
      const m = md.match(re);
      if (m) return m[1].trim();
    }
    return '';
  } catch {
    return '';
  }
}

const version = stripTagPrefix(tag);
const isPrerelease = version.split('+')[0].includes('-');
const notes = resolveReleaseNotes(tag, version);

function requireEnv(name, val) {
  if (!val) throw new Error(`Missing required env: ${name}`);
  return val;
}

const ARCHES = ['arm64', 'x86_64'];
const semverId = '(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)';
const semver = new RegExp('^(?:0|[1-9][0-9]*)(?:\\.(?:0|[1-9][0-9]*)){2}' +
  '(?:-' + semverId + '(?:\\.' + semverId + ')*)?(?:\\+[0-9A-Za-z-]+(?:\\.[0-9A-Za-z-]+)*)?$');
const hex = (s, n) => typeof s === 'string' && s.length === n && /^[0-9a-f]+$/.test(s);
const record = (obj) => obj !== null && typeof obj === 'object' && !Array.isArray(obj);
const digest = (buf) => crypto.createHash('sha256').update(buf).digest('hex');

function privateKey(seedHex) {
  if (!hex(seedHex?.toLowerCase(), 64)) throw new Error('UPDATE_SIGNING_KEY must be 64 hex chars');
  return crypto.createPrivateKey({ format: 'der', type: 'pkcs8',
    key: Buffer.from('302e020100300506032b657004220420' + seedHex, 'hex') });
}

function verificationKey() {
  const raw = process.env.UPDATE_PUBLIC_KEY?.trim();
  if (!raw) return crypto.createPublicKey(privateKey(requireEnv('UPDATE_SIGNING_KEY or UPDATE_PUBLIC_KEY', signingKeyHex)));
  if (!hex(raw.toLowerCase(), 64)) throw new Error('UPDATE_PUBLIC_KEY must be 64 hex chars');
  return crypto.createPublicKey({ format: 'der', type: 'spki',
    key: Buffer.from('302a300506032b6570032100' + raw, 'hex') });
}

const payload = (v, sha, arch) => Buffer.from((arch
  ? 'remote-control-update-macos-v1\n' + arch + '\n'
  : 'remote-control-update-v1\n') + v + '\n' + sha + '\n');

function urlsFor(name) {
  const suffix = '/releases/download/' + encodeURIComponent(tag) + '/' + encodeURIComponent(name);
  return [...(cnbRepo ? ['https://cnb.cool/' + cnbRepo + '/-' + suffix] : []),
    'https://github.com/' + githubRepo + suffix];
}

function checkEntry(obj, sized) {
  if (!record(obj) || !hex(obj.sha256, 64)) throw new Error('Invalid sha256');
  if (sized && (!Number.isSafeInteger(obj.size) || obj.size <= 0)) throw new Error('Invalid size');
  if (!Array.isArray(obj.urls) || !obj.urls.length || !obj.urls.every((s) => {
    if (typeof s !== 'string' || !/^https:\/\/[^/\s\\][^\s\\]*$/i.test(s)) return false;
    try { const u = new URL(s); return u.protocol === 'https:' && !!u.hostname && !u.username && !u.password; }
    catch { return false; }
  })) throw new Error('Invalid HTTPS download URL');
}

function checkHeader(m) {
  if (!record(m) || typeof m.version !== 'string' || !semver.test(m.version) ||
      typeof m.notes !== 'string') throw new Error('Invalid version or notes');
}

function checkSignature(obj, v, arch, pub) {
  if (!hex(obj.sig, 128) || !crypto.verify(null, payload(v, obj.sha256, arch), pub, Buffer.from(obj.sig, 'hex')))
    throw new Error('Invalid signature: ' + (arch || 'Windows'));
}

export function verifyMac(m, pub, required = ARCHES) {
  checkHeader(m);
  if (!record(m.platforms) || Object.keys(m).some(k => !['version', 'notes', 'platforms'].includes(k)))
    throw new Error('Invalid macOS manifest structure');
  if (!Object.keys(m.platforms).length || required.some(a => !Object.hasOwn(m.platforms, a)))
    throw new Error('Missing required macOS architecture');
  for (const [arch, item] of Object.entries(m.platforms)) {
    if (!ARCHES.includes(arch)) throw new Error('Unknown macOS architecture: ' + arch);
    checkEntry(item, true);
    checkSignature(item, m.version, arch, pub);
  }
}

export function verifyPC(m, pub) {
  checkHeader(m);
  checkEntry(m, false);
  checkSignature(m, m.version, null, pub);
  if (Object.hasOwn(m, 'android')) {
    const a = m.android;
    checkEntry(a, true);
    if (!Number.isSafeInteger(a.code) || a.code <= 0 || typeof a.version !== 'string' ||
        !semver.test(a.version)) throw new Error('Invalid Android version or code');
  }
}

export function makeMacManifest(version, notes, artifacts, key) {
  const m = { version, notes, platforms: {} };
  for (const [arch, { bytes, urls }] of Object.entries(artifacts)) {
    if (!ARCHES.includes(arch)) throw new Error('Unknown macOS architecture: ' + arch);
    const sha256 = digest(bytes);
    m.platforms[arch] = { sha256, size: bytes.length, urls,
      sig: crypto.sign(null, payload(version, sha256, arch), key).toString('hex') };
  }
  verifyMac(m, crypto.createPublicKey(key));
  return m;
}

// Skip only if every source reports 404; never drop the pointer on a transient failure.
export async function previousMac(urls, get = fetch) {
  let failure;
  for (const url of urls) {
    try {
      const res = await get(url, { signal: AbortSignal.timeout(15_000) });
      if (res.status === 404) continue;
      if (!res.ok) throw new Error('HTTP ' + res.status);
      return await res.json();
    } catch (e) { failure = new Error(url + ': ' + e.message); }
  }
  if (failure || !urls.length) throw failure || new Error('No previous macOS manifest source');
  return undefined;
}

async function buildMac() {
  const hasZip = Object.values(zipPaths).some(Boolean);
  if (!hasZip && !inheritMac) return;
  requireEnv('OUT_MACOS_MANIFEST', macOut);
  let mac;
  if (hasZip) {
    const key = privateKey(requireEnv('UPDATE_SIGNING_KEY', signingKeyHex));
    const artifacts = Object.fromEntries(ARCHES.map(arch => {
      const file = requireEnv('MACOS_' + arch.toUpperCase() + '_PATH', zipPaths[arch]);
      return [arch, { bytes: fs.readFileSync(file), urls: urlsFor(path.basename(file)) }];
    }));
    mac = makeMacManifest(version, notes, artifacts, key);
  } else {
    const override = process.env.PREV_MACOS_MANIFEST_URL?.trim();
    mac = await previousMac(override ? [override] : [
      'https://github.com/' + githubRepo + '/releases/latest/download/latest-macos.json',
      ...(cnbRepo ? ['https://cnb.cool/' + cnbRepo + '/-/releases/download/latest/latest-macos.json'] : []),
    ]);
    if (mac === undefined) {
      fs.rmSync(macOut, { force: true });
      console.warn('Previous latest-macos.json not found (404); skipping macOS manifest.');
      return;
    }
    verifyMac(mac, verificationKey());
  }
  fs.writeFileSync(macOut, JSON.stringify(mac, null, 2) + '\n');
  console.log('Wrote ' + macOut + ': macOS ' + mac.version);
}

function verifyFiles() {
  const required = (process.env.REQUIRE_MACOS_ARCHES || '').split(',').map(s => s.trim()).filter(Boolean);
  const pc = manifestOut && fs.existsSync(manifestOut);
  const mac = macOut && fs.existsSync(macOut);
  if (required.length && !mac) throw new Error('Missing required latest-macos.json');
  if (!pc && !mac) throw new Error('No update manifests to verify');
  const pub = verificationKey();
  if (pc) verifyPC(JSON.parse(fs.readFileSync(manifestOut, 'utf8')), pub);
  if (mac) verifyMac(JSON.parse(fs.readFileSync(macOut, 'utf8')), pub, required.length ? required : ARCHES);
  console.log('Verified: ' + [pc && manifestOut, mac && macOut].filter(Boolean).join(', '));
}

async function fetchPreviousManifest() {
  const candidates = [];
  if (prevManifestUrl) candidates.push(prevManifestUrl);
  if (githubRepo) {
    candidates.push(`https://github.com/${githubRepo}/releases/latest/download/latest.json`);
  }
  if (cnbRepo) {
    candidates.push(`https://cnb.cool/${cnbRepo}/-/releases/download/latest/latest.json`);
  }
  let lastErr = null;
  for (const url of candidates) {
    try {
      const res = await fetch(url, { redirect: 'follow' });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const prev = await res.json();
      if (prev && typeof prev === 'object') {
        return { url, prev };
      }
      throw new Error('previous latest.json is not a JSON object');
    } catch (e) {
      lastErr = new Error(`${url}: ${e.message}`);
      console.warn(`Failed to fetch previous manifest from ${url}: ${e.message}`);
    }
  }
  throw lastErr || new Error('No previous manifest URL available');
}

async function buildManifest() {
  requireEnv('TAG', tag);
  requireEnv('GITHUB_REPO', githubRepo);
  // Read the same snapshot when inheriting both PC and Android on a Mac-only release.
  let previous;
  const getPrevious = () => (previous ??= fetchPreviousManifest());

  let manifest;
  if (exePath) {
    requireEnv('UPDATE_SIGNING_KEY', signingKeyHex);
    const buf = fs.readFileSync(exePath);
    const sha256 = digest(buf);
    const sig = crypto.sign(null, payload(version, sha256, null), privateKey(signingKeyHex)).toString('hex');

    const urls = [];
    if (cnbRepo) {
      urls.push(`https://cnb.cool/${cnbRepo}/-/releases/download/${tag}/remote-control.exe`);
    }
    urls.push(`https://github.com/${githubRepo}/releases/download/${tag}/remote-control.exe`);

    manifest = { version, sha256, notes, urls, sig };
  } else if (inheritPc) {
    const { url, prev } = await getPrevious();
    if (!prev.version || !prev.sha256 || !prev.sig || !Array.isArray(prev.urls)) {
      throw new Error(`Previous manifest from ${url} is missing required top-level PC fields`);
    }
    manifest = {
      version: prev.version,
      sha256: prev.sha256,
      notes: prev.notes || '',
      urls: prev.urls,
      sig: prev.sig,
    };
    console.log(`Inherited PC manifest from ${url}: version=${manifest.version}`);
  } else {
    throw new Error('Missing EXE_PATH (set INHERIT_PC=1 for Android-only releases)');
  }

  // Phone section. Android checks the APK's own signing certificate, so it needs no manifest
  // signature; the PC signature above covers only version + exe sha256, so this section can sit
  // beside it. versionCode must match apps/rc-android/app/build.gradle.kts.
  if (apkPath) {
    const apk = fs.readFileSync(apkPath);
    const noBuild = version.split('+')[0];
    const dashIdx = noBuild.indexOf('-');
    const parts = (dashIdx >= 0 ? noBuild.slice(0, dashIdx) : noBuild)
      .split('.').map((p) => parseInt(p, 10) || 0);
    const base = (parts[0] || 0) * 1_000_000 + (parts[1] || 0) * 1_000 + (parts[2] || 0);
    const preMatch = dashIdx >= 0 ? noBuild.slice(dashIdx + 1).match(/(\d+)$/) : null;
    const stage = dashIdx < 0 ? 99 : Math.min(98, Math.max(1, preMatch ? parseInt(preMatch[1], 10) : 1));
    const code = Math.max(1, base * 100 + stage);
    const name = path.basename(apkPath);
    const apkUrls = [];
    if (cnbRepo) apkUrls.push(`https://cnb.cool/${cnbRepo}/-/releases/download/${tag}/${name}`);
    apkUrls.push(`https://github.com/${githubRepo}/releases/download/${tag}/${name}`);
    manifest.android = {
      version,
      notes,
      code,
      sha256: crypto.createHash('sha256').update(apk).digest('hex'),
      size: apk.length,
      urls: apkUrls,
    };
  } else if (inheritAndroid) {
    const { url, prev } = await getPrevious();
    if (!prev.android || typeof prev.android !== 'object') {
      throw new Error(`Previous manifest from ${url} has no android section`);
    }
    const android = { ...prev.android };
    if (!android.version && prev.version) {
      android.version = stripTagPrefix(String(prev.version));
    }
    if (!android.notes && prev.notes) {
      android.notes = prev.notes;
    }
    manifest.android = android;
    console.log(
      `Inherited android manifest from ${url}: version=${android.version || '?'}, code=${android.code || '?'}`,
    );
  }
  fs.writeFileSync(manifestOut, JSON.stringify(manifest, null, 2) + '\n', 'utf8');
  console.log(
    `Generated ${manifestOut}: pc=${manifest.version}, android=${manifest.android ? `${manifest.android.version} (${manifest.android.code})` : 'none'}`,
  );
}

async function cnbFetch(urlPath, opts = {}) {
  const url = urlPath.startsWith('http') ? urlPath : `https://api.cnb.cool${urlPath}`;
  const headers = {
    Accept: 'application/vnd.cnb.api+json',
    Authorization: `Bearer ${cnbToken}`,
    ...(opts.headers || {}),
  };
  const res = await fetch(url, { ...opts, headers });
  const text = await res.text();
  if (!res.ok) {
    const err = new Error(`CNB ${opts.method || 'GET'} ${url} -> ${res.status}: ${text}`);
    err.status = res.status;
    throw err;
  }
  return text ? JSON.parse(text) : null;
}

async function defaultBranch() {
  const branches = await cnbFetch(`/${cnbRepo}/-/git/branches`);
  if (!Array.isArray(branches) || branches.length === 0) {
    throw new Error(`CNB repo ${cnbRepo} has no branches; initialize it with at least one commit (e.g. README)`);
  }
  const names = branches.map((b) => b.name);
  return names.includes('main') ? 'main' : names.includes('master') ? 'master' : names[0];
}

async function ensureRelease(relTag, title, branch, makeLatest, prerelease = false) {
  try {
    return await cnbFetch(`/${cnbRepo}/-/releases/tags/${encodeURIComponent(relTag)}`);
  } catch (e) {
    if (e.status !== 404) throw e;
  }
  return await cnbFetch(`/${cnbRepo}/-/releases`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      tag_name: relTag,
      name: title,
      body: relTag === 'latest' ? 'Latest update manifest pointer' : notes || `Release ${relTag}`,
      target_commitish: branch,
      make_latest: makeLatest ? 'true' : 'false',
      draft: false,
      prerelease,
    }),
  });
}

async function uploadAsset(releaseId, filePath, assetName) {
  const data = fs.readFileSync(filePath);
  const info = await cnbFetch(`/${cnbRepo}/-/releases/${releaseId}/asset-upload-url`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      asset_name: assetName,
      size: data.length,
      overwrite: true,
    }),
  });

  const putRes = await fetch(info.upload_url, {
    method: 'PUT',
    body: data,
  });
  if (!putRes.ok) {
    throw new Error(`PUT asset ${assetName} failed: ${putRes.status} ${await putRes.text()}`);
  }

  await cnbFetch(info.verify_url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ ttl: 0 }),
  });
  console.log(`Uploaded ${assetName} (${data.length} bytes) to CNB release ${releaseId}`);
}

async function syncCnb() {
  if (!cnbRepo || !cnbToken) {
    console.log('Skipping CNB sync (CNB_REPO or CNB_TOKEN not set).');
    return;
  }
  requireEnv('TAG', tag);

  const branch = await defaultBranch();
  const manifests = [['latest.json', manifestOut], ['latest-macos.json', macOut]]
    .filter(([, file]) => file && fs.existsSync(file));
  const assets = new Map();
  if (assetsDir && fs.existsSync(assetsDir)) {
    for (const entry of fs.readdirSync(assetsDir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (!entry.isFile() || ['latest.json', 'latest-macos.json'].includes(entry.name)) continue;
      assets.set(entry.name, path.join(assetsDir, entry.name));
    }
  }
  for (const p of [exePath, apkPath, ipaPath, hapPath, ...Object.values(zipPaths)]) {
    if (p) assets.set(path.basename(p), p);
  }
  const rel = await ensureRelease(tag, tag, branch,
    !isPrerelease && (manifests.length > 0 || Boolean(exePath || apkPath || Object.values(zipPaths).some(Boolean))),
    isPrerelease);
  for (const [assetName, filePath] of assets) {
    await uploadAsset(rel.id, filePath, assetName);
  }
  if (manifests.length) {
    const latestRel = isPrerelease ? null : await ensureRelease('latest', 'latest', branch, false);
    for (const [name, file] of manifests) {
      await uploadAsset(rel.id, file, name);
      if (latestRel) await uploadAsset(latestRel.id, file, name);
    }
  }
}

// Release endpoints must serve the exact bytes verified locally, not just equivalent JSON.
export async function checkPublishedMac(url, expected, get = fetch) {
  const res = await get(url, { cache: 'no-store', signal: AbortSignal.timeout(15_000) });
  if (res.status !== 200 || !Buffer.from(await res.arrayBuffer()).equals(expected))
    throw new Error('Published macOS manifest does not match at ' + url + ' (HTTP ' + res.status + ')');
}

async function verifyRemote() {
  const bytes = fs.readFileSync(macOut);
  const expected = JSON.parse(bytes.toString('utf8'));
  const exactTag = process.env.REQUIRE_EXACT_TAG_VERSION !== '0';
  if ((exactTag && expected.version !== version) || !ARCHES.every(a => expected.platforms?.[a]))
    throw new Error('Local macOS manifest does not match release plan');
  const base = 'https://github.com/' + requireEnv('GITHUB_REPO', githubRepo) + '/releases/';
  const tagPath = 'download/' + encodeURIComponent(tag) + '/latest-macos.json';
  const urls = isPrerelease ? [base + tagPath] : [base + 'latest/download/latest-macos.json'];
  if (!isPrerelease && exactTag) urls.unshift(base + tagPath);
  if (process.env.CHECK_CNB === '1') {
    const cnbSegment = isPrerelease ? encodeURIComponent(tag) : 'latest';
    urls.push('https://cnb.cool/' + requireEnv('CNB_REPO', cnbRepo) + '/-/releases/download/' + cnbSegment + '/latest-macos.json');
  }
  await Promise.all(urls.map(async url => {
    for (let attempt = 1; ; attempt++) {
      try { await checkPublishedMac(url, bytes); console.log('Verified ' + url); return; }
      catch (e) {
        if (attempt === 8) throw e;
        console.warn('Attempt ' + attempt + ': ' + url + ': ' + e.message);
        await new Promise(resolve => setTimeout(resolve, 10_000));
      }
    }
  }));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const args = new Set(process.argv.slice(2));
  if (args.has('--manifest')) {
    requireEnv('TAG', tag);
    requireEnv('GITHUB_REPO', githubRepo);
    if (exePath || apkPath || inheritPc || inheritAndroid) await buildManifest();
    else if (!Object.values(zipPaths).some(Boolean) && !inheritMac) throw new Error('No update inputs');
    await buildMac();
  }
  if (args.has('--verify-manifests')) verifyFiles();
  if (args.has('--sync-cnb')) await syncCnb();
  if (args.has('--verify-remote-macos')) await verifyRemote();
}
