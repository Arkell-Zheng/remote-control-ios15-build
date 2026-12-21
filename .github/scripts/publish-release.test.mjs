import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { checkPublishedMac, makeMacManifest, previousMac, verifyMac, verifyPC } from './publish-release.mjs';

const script = fileURLToPath(new URL('./publish-release.mjs', import.meta.url));
const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519'); // disposable test identity
const toHex = s => Buffer.from(s, 'base64url').toString('hex');
const seed = toHex(privateKey.export({format: 'jwk'}).d);
const pub = toHex(publicKey.export({format: 'jwk'}).x);
const arches = ['arm64', 'x86_64'];
const artifact = arch => ({ bytes: Buffer.from('test package: ' + arch),
  urls: ['https://downloads.example.test/' + arch + '.zip'] });
const artifacts = Object.fromEntries(arches.map(a => [a, artifact(a)]));
const version = '2.3.4';
const sha = data => crypto.createHash('sha256').update(data).digest('hex');
const make = () => makeMacManifest(version, 'test notes', artifacts, privateKey);

test('Mac manifest has only version/notes/platforms; signatures match the Rust wire contract', () => {
  const m = make();
  assert.deepEqual(Object.keys(m).sort(), ['notes','platforms','version']);
  assert.deepEqual(Object.keys(m.platforms), arches);
  for (const a of arches) {
    const item = m.platforms[a];
    const { bytes, urls } = artifacts[a];
    assert.deepEqual(Object.keys(item).sort(), ['sha256','sig','size','urls']);
    assert.deepEqual([item.sha256, item.size, item.urls], [sha(bytes), bytes.length, urls]);
    const wire = Buffer.from(['remote-control-update-macos-v1', a, version, sha(bytes), ''].join('\n'));
    assert.ok(crypto.verify(null, wire, publicKey, Buffer.from(item.sig, 'hex')));
  }
});

test('verification rejects changed versions, digests, signature and swapped architecture records', () => {
  for (const mutate of [
    m => { m.version = '2.3.5'; }, m => { m.platforms.arm64.sha256 = '0'.repeat(64); },
    m => { m.platforms.x86_64.sig = '0'.repeat(128); },
    m => { [m.platforms.arm64, m.platforms.x86_64] = [m.platforms.x86_64, m.platforms.arm64]; },
  ]) {
    const m = make(); mutate(m); assert.throws(() => verifyMac(m, publicKey), /signature/);
  }
});

test('strict shape, semver, hex, required arches, positive sizes and HTTPS URLs', () => {
  for (const mutate of [
    m => { delete m.platforms.x86_64; }, m => { m.sha256 = m.platforms.arm64.sha256; },
    m => { m.platforms.arm64.urls = []; }, m => { m.platforms.arm64.size = -1; },
    m => { m.platforms.arm64.sig = 'xx'; }, m => { m.version = 'v1.0.0'; },
    m => { m.version = '01.0.0'; }, m => { m.version = '1.0.0-01'; },
    ...['http://test.invalid/a', '../relative', 'https:///test.invalid', 'https://user@example.test/x']
      .map(s => m => { m.platforms.arm64.urls = [s]; }),
  ]) {
    const m = make(); mutate(m); assert.throws(() => verifyMac(m, publicKey));
  }
  verifyMac(makeMacManifest('2.0.0-rc.1+mac.0', '', artifacts, privateKey), publicKey);
});

test('post-publication check requires HTTP 200 and exact local content', async () => {
  const m = make();
  const response = (status, data) => async () => new Response(JSON.stringify(data), {status});
  const bytes = Buffer.from(JSON.stringify(m));
  await checkPublishedMac('fixture', bytes, response(200, m));
  await assert.rejects(checkPublishedMac('fixture', bytes, response(200, {...m, version: '1.0.0'})));
  await assert.rejects(checkPublishedMac('fixture', bytes, response(206, m)));
  await assert.rejects(checkPublishedMac('fixture', bytes, async () => new Response('bad json')));
  await assert.rejects(checkPublishedMac('fixture', bytes, async () => new Response(JSON.stringify(m, null, 2))));
});

test('only all-404 is an optional absence; an unavailable mirror cannot masquerade as first release', async () => {
  const urls = ['one','two'];
  const m = make();
  assert.equal(await previousMac(urls, async () => new Response('', {status:404})), undefined);
  assert.deepEqual(await previousMac(urls, async url => url === 'one' ? new Response('', {status:404}) :
    Response.json(m)), m);
  await assert.rejects(previousMac(urls, async url => new Response('', {status: url === 'one' ? 503 : 404})), /503/);
});

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rc-manifest-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = name => path.join(dir, name);
  const read = name => JSON.parse(fs.readFileSync(file(name), 'utf8'));
  const write = (name, data) => { fs.writeFileSync(file(name), data); return file(name); };
  const zipEnv = Object.fromEntries(arches.map(a => ['MACOS_' + a.toUpperCase() + '_PATH',
    write('remote-control-macos-' + a + '.zip', artifacts[a].bytes)]));
  const pc = 'latest.json', mac = 'latest-macos.json';
  const run = (args, extra = {}, responses = {}) => {
    // Mock all transports, including inheritance. No network, credentials or real releases.
    const init = typeof responses === 'function' ? '(' + responses.toString() + ')()' :
      'const fixtures = ' + JSON.stringify(responses) + ';globalThis.fetch = async url => {' +
      'if (!Object.hasOwn(fixtures,url)) throw new Error("Unexpected request: "+url);' +
      'const [status,obj]=fixtures[url]; return new Response(JSON.stringify(obj),{status}); };';
    const r = spawnSync(process.execPath, ['--import', 'data:text/javascript,' + encodeURIComponent(init), script, ...args], {
      env: { TAG:'macos-v' + version, GITHUB_REPO:'example/test', CNB_REPO:'example/test',
        NOTES:'test notes', OUT_MANIFEST:file(pc), OUT_MACOS_MANIFEST:file(mac), ...extra },
      encoding:'utf8', cwd:dir, timeout:10_000,
    });
    assert.ifError(r.error);
    return { status:r.status, log:r.stdout + r.stderr };
  };
  return { dir, file, read, write, run, zipEnv, pc, mac };
}

const ok = r => assert.equal(r.status, 0, r.log);
const fails = (r, why) => { assert.notEqual(r.status, 0); assert.match(r.log, why); };

test('CLI generates and verifies two architectures; explicit zip or key errors fail the release', t => {
  const { run, read, zipEnv, mac, file } = fixture(t);
  ok(run(['--manifest'], {...zipEnv, UPDATE_SIGNING_KEY:seed}));
  const m = read(mac); verifyMac(m, publicKey);
  for (const a of arches) {
    assert.deepEqual(m.platforms[a].urls, [
      'https://cnb.cool/example/test/-/releases/download/macos-v2.3.4/remote-control-macos-' + a + '.zip',
      'https://github.com/example/test/releases/download/macos-v2.3.4/remote-control-macos-' + a + '.zip',
    ]);
  }
  ok(run(['--verify-manifests'], {UPDATE_PUBLIC_KEY:pub, REQUIRE_MACOS_ARCHES:arches.join(',')}));
  ok(run(['--verify-manifests'], {UPDATE_SIGNING_KEY:seed}));
  fails(run(['--manifest'], zipEnv), /UPDATE_SIGNING_KEY/);
  fails(run(['--manifest'], {...zipEnv, INHERIT_MACOS:'1', UPDATE_SIGNING_KEY:seed, MACOS_ARM64_PATH:file('missing.zip')}), /ENOENT/);
  fails(run(['--manifest'], {...zipEnv, UPDATE_SIGNING_KEY:seed, MACOS_X86_64_PATH:''}), /MACOS_X86_64_PATH/);
});

test('CLI preserves Windows fields, legacy signed bytes, and Android section on Mac-only release', t => {
  const { run, read, write, zipEnv, pc, mac } = fixture(t);
  ok(run(['--manifest'], {TAG:'pc-v1.2.3', EXE_PATH:write('remote-control.exe','test exe'),
    APK_PATH:write('remote-control.apk','test apk'), UPDATE_SIGNING_KEY:seed}));
  const old = read(pc);
  const hash = sha('test exe');
  const wire = Buffer.from('remote-control-update-v1\n1.2.3\n' + hash + '\n');
  assert.deepEqual(old, {version:'1.2.3', sha256:hash, notes:'test notes',
    urls:['https://cnb.cool/example/test/-/releases/download/pc-v1.2.3/remote-control.exe',
      'https://github.com/example/test/releases/download/pc-v1.2.3/remote-control.exe'],
    sig:crypto.sign(null, wire, privateKey).toString('hex'),
    android:{version:'1.2.3', notes:'test notes', code:100200399, sha256:sha('test apk'), size:8,
      urls:['https://cnb.cool/example/test/-/releases/download/pc-v1.2.3/remote-control.apk',
        'https://github.com/example/test/releases/download/pc-v1.2.3/remote-control.apk']}});
  verifyPC(old, publicKey);
  assert.throws(() => verifyPC({...old, sig:make().platforms.arm64.sig}, publicKey), /signature/);
  ok(run(['--manifest'], {...zipEnv, INHERIT_PC:'1', INHERIT_ANDROID:'1', PREV_MANIFEST_URL:'https://fixture/pc',
    UPDATE_SIGNING_KEY:seed}, {'https://fixture/pc':[200,old]}));
  assert.deepEqual(read(pc), old);
  assert.equal(read(mac).version, version);
  ok(run(['--verify-manifests'], {UPDATE_PUBLIC_KEY:pub, REQUIRE_MACOS_ARCHES:'arm64,x86_64'}));
  write(pc, JSON.stringify({...old, urls:['http://insecure.invalid/x']}));
  fails(run(['--verify-manifests'], {UPDATE_PUBLIC_KEY:pub}), /HTTPS/);
});

test('CLI INHERIT_MACOS copies a valid previous manifest, never relabels or resigns it', t => {
  const { run, read, mac } = fixture(t);
  const prev = makeMacManifest('1.0.0', 'older', artifacts, privateKey);
  const env = {TAG:'pc-v3.0.0', INHERIT_MACOS:'1', PREV_MACOS_MANIFEST_URL:'https://fixture/mac', UPDATE_PUBLIC_KEY:pub};
  ok(run(['--manifest'], env, {'https://fixture/mac':[200,prev]}));
  assert.deepEqual(read(mac), prev);
  fails(run(['--manifest'], env, {'https://fixture/mac':[200,{...prev, version:'3.0.0'}]}), /signature/);
});

test('CLI missing historical macOS manifest warns and produces no Mac pointer on a PC release', t => {
  const { run, write, file, pc, mac } = fixture(t);
  write(mac, JSON.stringify(make())); // leftover from an earlier release
  const r = run(['--manifest'], {TAG:'pc-v2.3.4', EXE_PATH:write('remote-control.exe','exe'), INHERIT_MACOS:'1',
    PREV_MACOS_MANIFEST_URL:'https://fixture/mac', UPDATE_SIGNING_KEY:seed}, {'https://fixture/mac':[404,{}]});
  ok(r); assert.match(r.log, /404/);
  assert.ok(fs.existsSync(file(pc))); assert.ok(!fs.existsSync(file(mac)));
  ok(run(['--verify-manifests'], {UPDATE_PUBLIC_KEY:pub}));
  fails(run(['--verify-manifests'], {UPDATE_PUBLIC_KEY:pub, REQUIRE_MACOS_ARCHES:'arm64,x86_64'}), /Missing required/);
});

// Runs in the isolated CLI process; every request is recorded and nothing leaves the fixture.
function mockCnb() {
  globalThis.fetch = async (url, opts = {}) => {
    const p = new URL(url).pathname;
    console.log('request ' + p);
    if (p.endsWith('/git/branches')) return Response.json([{name:'main'}]);
    if (p.includes('/releases/tags/')) return new Response('not present', {status:404});
    if (p.endsWith('/releases')) {
      const body = JSON.parse(opts.body);
      console.log('release ' + body.tag_name + ' ' + body.make_latest);
      return Response.json({id:body.tag_name});
    }
    if (p.endsWith('/asset-upload-url')) {
      const { asset_name } = JSON.parse(opts.body);
      const id = p.split('/').at(-2);
      console.log('asset ' + id + ' ' + asset_name);
      return Response.json({upload_url:'https://fixture/data', verify_url:'/fixture/verify'});
    }
    if (p === '/data' && opts.method === 'PUT') return new Response();
    if (p === '/fixture/verify' && opts.method === 'POST') return Response.json({});
    throw Error('Unexpected CNB request ' + p);
  };
}

test('offline CNB sync publishes each manifest once per tag/latest and ZIPs only once to the tag', t => {
  const { run, dir, zipEnv, write } = fixture(t);
  ok(run(['--manifest'], {...zipEnv, EXE_PATH:write('remote-control.exe','test'), UPDATE_SIGNING_KEY:seed}));
  const r = run(['--sync-cnb'], {ASSETS_DIR:dir, CNB_TOKEN:'test-placeholder'}, mockCnb);
  ok(r);
  const tag = 'macos-v2.3.4';
  const lines = r.log.split(/\r?\n/);
  assert.deepEqual(lines.filter(s => s.startsWith('release ')), ['release ' + tag + ' true', 'release latest false']);
  const assets = lines.filter(s => s.startsWith('asset ')).sort();
  const expected = ['remote-control.exe', ...arches.map(a => 'remote-control-macos-' + a + '.zip'),
    'latest.json','latest-macos.json'].map(n => 'asset ' + tag + ' ' + n);
  assert.deepEqual(assets, [...expected,'asset latest latest.json','asset latest latest-macos.json'].sort());
});

for (const [platform, assets] of [['linux', ['linux.deb','linux.tar.gz']], ['ios', ['ios.ipa']]]) {
  test(platform + '-only sync uploads assets to the tag, never touches latest', t => {
    const { run, file } = fixture(t);
    const dir = file('assets');
    fs.mkdirSync(dir);
    for (const name of assets) fs.writeFileSync(path.join(dir, name), 'offline fixture');
    const tag = platform + '-v' + version;
    const r = run(['--sync-cnb'], {TAG:tag, ASSETS_DIR:dir, OUT_MANIFEST:'', OUT_MACOS_MANIFEST:'',
      IPA_PATH:platform === 'ios' ? path.join(dir, 'ios.ipa') : '', CNB_TOKEN:'test-placeholder'}, mockCnb);
    ok(r);
    const lines = r.log.split(/\r?\n/);
    assert.deepEqual(lines.filter(s => s.startsWith('release ')), ['release ' + tag + ' false']);
    assert.deepEqual(lines.filter(s => s.startsWith('asset ')).sort(), assets.map(n => 'asset ' + tag + ' ' + n).sort());
    assert.ok(!lines.some(s => s.startsWith('request ') && s.includes('/latest')));
  });
}

test('native post-publication check fails before fetching on missing file or tag/version mismatch', t => {
  const { run, write, mac } = fixture(t);
  const noFetch = () => { globalThis.fetch = () => { throw Error('unexpected network request'); }; };
  fails(run(['--verify-remote-macos'], {}, noFetch), /ENOENT/);
  write(mac, JSON.stringify(make()));
  const r = run(['--verify-remote-macos'], {TAG:'macos-v9.9.9'}, noFetch);
  fails(r, /Local macOS manifest does not match release plan/);
  assert.doesNotMatch(r.log, /Attempt 1:/);
});

test('post-publication CLI requires both GitHub endpoints, with optional CNB', t => {
  const { run, write, mac } = fixture(t);
  const m = make();
  write(mac, JSON.stringify(m));
  const tagUrl = 'https://github.com/example/test/releases/download/macos-v2.3.4/latest-macos.json';
  const latestUrl = 'https://github.com/example/test/releases/latest/download/latest-macos.json';
  const cnbUrl = 'https://cnb.cool/example/test/-/releases/download/latest/latest-macos.json';
  const responses = {[tagUrl]:[200,m], [latestUrl]:[200,m]};
  const gh = run(['--verify-remote-macos'], {}, responses);
  ok(gh);
  assert.ok(gh.log.includes(tagUrl) && gh.log.includes(latestUrl) && !gh.log.includes(cnbUrl));
  const cnb = run(['--verify-remote-macos'], {CHECK_CNB:'1'}, {...responses, [cnbUrl]:[200,m]});
  ok(cnb);
  assert.ok(cnb.log.includes(tagUrl) && cnb.log.includes(latestUrl) && cnb.log.includes(cnbUrl));
});

test('inherited historical manifest checks only the latest pointers, optionally including CNB', t => {
  const { run, write, mac } = fixture(t);
  const m = make();
  write(mac, JSON.stringify(m));
  const env = {TAG:'pc-v3.0.0', REQUIRE_EXACT_TAG_VERSION:'0'};
  const gh = 'https://github.com/example/test/releases/latest/download/latest-macos.json';
  const cnb = 'https://cnb.cool/example/test/-/releases/download/latest/latest-macos.json';
  for (const [check, urls] of [['0', [gh]], ['1', [gh, cnb]]]) {
    const responses = Object.fromEntries(urls.map(url => [url, [200,m]]));
    const r = run(['--verify-remote-macos'], {...env, CHECK_CNB:check}, responses);
    ok(r);
    assert.deepEqual(r.log.trim().split(/\r?\n/).sort(), urls.map(u => 'Verified ' + u).sort());
  }
});
