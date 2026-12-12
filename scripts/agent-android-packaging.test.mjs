import {test, expect} from 'bun:test';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {chmodSync, copyFileSync, cpSync, existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync} from 'node:fs';
import {homedir, tmpdir} from 'node:os';
import {basename, join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {androidJavaEnv, androidSdk, androidSdkPackages, extensionArgs, composeArgs, gradleWrapper, loadAlignment, mavenGraph} from './agent-android.mjs';
import {assembleWithManifestPermissions, manifestFragment} from './android-manifest.mjs';
import {ANDROID_TARGET, androidBakeLibraryName, androidLocaleFilterArgs, androidLocaleFilters, androidSeparateBake, androidToolchainEnv, assertAndroidReleaseReceipt, stageAndroidBake} from './android-abi.mjs';

test('Gradle receives one permission across the app, a grant and a bound package', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-apk-permission-'));
  try {
    const foreground = 'android.permission.FOREGROUND_SERVICE', capture = 'android.permission.DETECT_SCREEN_CAPTURE';
    const app = { dir, name: 'capture', target: dir, manifest: { app: { id: 'dev.exact.capture' }, host: { android: { permissions: [foreground, capture] } } } };
    const bound = [{ extension: 'fixture', className: 'fixture.Module', dirs: [dir], manifest: { permissions: [foreground] } }];
    writeFileSync(resolve(dir, 'compat.json'), JSON.stringify({ reach: { android: [foreground] } }));
    const args = extensionArgs(app, dir, [], bound, null, true);
    expect(args.filter(arg => arg.startsWith('-Ppermissions='))).toEqual([`-Ppermissions=${capture},${foreground}`]);
    expect(args.filter(arg => arg.startsWith('-PlocaleFilters='))).toEqual([]);
    writeFileSync(resolve(dir, 'compat.json'), JSON.stringify({ reach: { android: [foreground], locales: ['fr', 'zh'] } }));
    expect(extensionArgs(app, dir, [], bound, null, true).filter(arg => arg.startsWith('-PlocaleFilters=')))
      .toEqual(['-PlocaleFilters=en,fr,zh,b+zh+CN,b+zh+HK,b+zh+TW']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Android locale filters derive from strings/ plus en, map legacy/Chinese AAPT2 configs, and honour host.android.locales', () => {
  expect(androidLocaleFilters('en')).toEqual(['en']);
  expect(androidLocaleFilters('pt-br')).toEqual(['b+pt+BR']);
  expect(androidLocaleFilters('id')).toEqual(['id', 'in']);
  expect(androidLocaleFilters('he')).toEqual(['he', 'iw']);
  expect(androidLocaleFilters('zh')).toEqual(['zh', 'b+zh+CN', 'b+zh+HK', 'b+zh+TW']);
  expect(androidLocaleFilters('zh-hans')).toEqual(['b+zh+Hans', 'b+zh+CN']);
  expect(androidLocaleFilters('zh-hant')).toEqual(['b+zh+Hant', 'b+zh+TW', 'b+zh+HK']);
  expect(androidLocaleFilters('zh-Hans-CN')).toEqual(['b+zh+Hans+CN', 'b+zh+CN']);
  expect(androidLocaleFilterArgs({}, null)).toEqual([]);
  expect(androidLocaleFilterArgs({}, { locales: ['en'] })).toEqual(['-PlocaleFilters=en']);
  expect(androidLocaleFilterArgs({}, { locales: ['en', 'es', 'pt-BR'] })).toEqual(['-PlocaleFilters=en,es,b+pt+BR']);
  expect(androidLocaleFilterArgs({ host: { android: { locales: ['en', 'zh-CN'] } } }, { locales: ['en', 'fr'] }))
    .toEqual(['-PlocaleFilters=en,b+zh+CN']);
  expect(androidLocaleFilterArgs({ host: { android: { locales: [] } } }, { locales: ['en', 'fr'] })).toEqual([]);
});

test('Compose follows the plan and the Kotlin source directories Gradle compiles', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-compose-'));
  const app = resolve(root, 'app'), module = resolve(app, 'modules/android'), pkg = resolve(root, 'pkg');
  const bound = [{ dirs: [pkg] }];
  try {
    mkdirSync(pkg);
    expect(composeArgs([], app, bound, {})).toEqual([]);
    expect(composeArgs(['dates'], app, bound, {})).toEqual(['-Pcompose=1']);
    expect(composeArgs(['dates'], app, bound, { ORG_GRADLE_PROJECT_compose: '0' })).toEqual(['-Pcompose=1']);
    mkdirSync(resolve(module, 'ui'), { recursive: true });
    const source = resolve(module, 'ui/Hello.kt');
    writeFileSync(source, 'import /* UI */ androidx.compose.ui.platform.ComposeView as Host');
    expect(composeArgs([], app, bound, {})).toEqual(['-Pcompose=1']);
    expect(composeArgs([], app, bound, { ORG_GRADLE_PROJECT_compose: '0' })).toEqual([]);
    expect(composeArgs([], app, bound, { ORG_GRADLE_PROJECT_compose: '' })).toEqual(['-Pcompose=1']);
    expect(composeArgs([], app, bound, { ORG_GRADLE_PROJECT_modulesDir: pkg })).toEqual([]);
    writeFileSync(source, 'import androidx.composeish.Widget');
    writeFileSync(resolve(pkg, 'README.md'), '@Composable');
    expect(composeArgs([], app, bound, {})).toEqual([]);
    writeFileSync(resolve(pkg, 'Panel.kt'), '@Composable fun Panel() {}');
    expect(composeArgs([], app, bound, {})).toEqual(['-Pcompose=1']);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('only development-trust APKs at the dev profile request shrink-only packaging', async () => {
  const {developmentApkArgs, androidProduction} = await import('./agent-android.mjs');
  expect(developmentApkArgs(true, 'host-dev', false)).toEqual(['-PdevelopmentApk=1']);
  for (const profile of ['release', 'balanced', 'size']) expect(developmentApkArgs(true, profile, false)).toEqual([]);
  expect(developmentApkArgs(false, 'host-dev', false)).toEqual([]);
  expect(developmentApkArgs(true, 'host-dev', true)).toEqual([]);

  expect(androidProduction({manifest: {}})).toEqual({optimize: 'balanced', profile: 'balanced'});
  expect(androidProduction({manifest: {host: {android: {optimize: 'speed'}}}})).toEqual({optimize: 'speed', profile: 'release'});
  expect(androidProduction({manifest: {host: {android: {optimize: 'size'}}}})).toEqual({optimize: 'size', profile: 'size'});
  expect(androidProduction({manifest: {host: {android: {optimize: 'size'}}}}, 'speed')).toEqual({optimize: 'speed', profile: 'release'});
  expect(androidProduction({manifest: {game: {entry: 'game.rs'}}})).toEqual({optimize: 'speed', profile: 'release'});
  expect(() => androidProduction({manifest: {game: {entry: 'game.rs'}}}, 'balanced')).toThrow(/games cannot optimize for balanced/);
  expect(() => androidProduction({manifest: {game: {entry: 'game.rs'}, host: {android: {optimize: 'size'}}}})).toThrow(/games cannot optimize for size/);
  expect(() => androidProduction({manifest: {}}, 'fast')).toThrow(/--optimize is speed, size or balanced/);
});

test('a signed release embeds the bake unless this build requests --split-bake', () => {
  const release = { EXACT_UPDATE_TRUST: 'production', EXACT_KEYSTORE: 'upload.jks' };
  for (const profile of ['release', 'balanced', 'size']) {
    expect(androidSeparateBake(release, profile)).toBe(false);
    expect(androidSeparateBake(release, profile, true)).toBe(true);
  }
  expect(() => androidSeparateBake({ ...release, EXACT_KEYSTORE: undefined }, 'balanced', true)).toThrow('--split-bake');
  expect(() => androidSeparateBake({ ...release, EXACT_UPDATE_TRUST: 'development' }, 'balanced', true)).toThrow('--split-bake');
  expect(() => androidSeparateBake(release, 'host-dev', true)).toThrow('--split-bake');
  expect(androidSeparateBake({}, 'host-dev')).toBe(true);
});

test('production signing requires a published sequence or explicit genesis after manifest analysis', () => {
  const analysis = {trust:'production', analysis:true, seq:null, genesis:false, entryDigest:null};
  const check = (embedded, preliminary = false, level = 'A') => assertAndroidReleaseReceipt({inputs:{store:{L:level}}, embedded}, preliminary);
  expect(() => check(analysis, true)).not.toThrow();
  expect(() => check(analysis)).toThrow('authenticated publisher receipt');
  expect(() => check({...analysis, analysis:false, seq:1})).toThrow('authenticated publisher receipt');
  expect(() => check({trust:'production', seq:1, entryDigest:'a'.repeat(64)})).not.toThrow();
  for (const level of ['0', 'A']) expect(() => check({trust:'production', seq:0, genesis:true}, false, level)).not.toThrow();
  expect(() => check({trust:'production', seq:0, genesis:true, entryDigest:'invalid'})).toThrow('authenticated publisher receipt');
  expect(() => check({trust:'development', seq:0, genesis:true}, true)).toThrow('production bake');
});

test('Gradle signs only when every ABI agrees with the manifest and checks the final merge', () => {
  const manifest = ':app:writeReleaseManifestPermissions', sign = ':app:bundleRelease', calls = [];
  const gradle = tasks => { calls.push(tasks); return true; };
  const receipt = (target, permissions) => ({compat:{target, inputs:{androidLinked:{permissions}}}});
  const internet = ['android.permission.INTERNET'], names = JSON.stringify(internet);
  const options = { names, mergedPermissions:() => names, bakes:[receipt(ANDROID_TARGET, internet), receipt('x86_64-linux-android', [])] };
  expect(() => assembleWithManifestPermissions(gradle, sign, options)).toThrow('x86_64-linux-android');
  expect(calls.splice(0)).toEqual([[manifest]]);

  options.bakes[1] = receipt('x86_64-linux-android', internet);
  expect(assembleWithManifestPermissions(gradle, sign, {...options, analysis:true})).toBeUndefined();
  expect(calls.splice(0)).toEqual([[manifest]]);
  expect(assembleWithManifestPermissions(gradle, sign, options)).toBe(true);
  expect(calls.splice(0)).toEqual([[manifest], [manifest, sign]]);
  const merges = [names, '[]'];
  expect(() => assembleWithManifestPermissions(gradle, sign, {...options, mergedPermissions:() => merges.shift()})).toThrow('changed during packaging');
});

test('an APK carries each GPU library the bake built, by the name Cargo gave it, unstripped (#306)', async () => {
  const { bakeGpuLibraries, stageGpuLibraries } = await import('./agent-android.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-apk-gpu-'));
  try {
    const app = { hasGpu: true, manifest: { gpu: { modules: { extra: ['extra'] } } } };
    // The module's [lib] name is also the preferred name of the data image.
    const products = ['libfiddl_gpu.so', 'libExactBaked.so'].map((file) => resolve(dir, file));
    let asked, image, packagedImage;
    const bake = (...args) => {
      asked = args;
      for (const product of products) expect(args[3].prepareGpu(product)).toBe(product);
      image = args[3].androidPayload();
      args[3].capture({});
    };
    const libraries = bakeGpuLibraries(app, {
      profile: 'host-dev', env: { A: '1' }, androidPayload: true,
      capture: (_, name) => { packagedImage = name; },
    }, bake);
    expect(libraries).toEqual(products);
    expect(asked.slice(0, 3)).toEqual([app, 'android', 'aarch64-linux-android']);
    expect(asked[3]).toMatchObject({ profile: 'host-dev', env: { A: '1' }, kind: 'android' });
    expect(image).toBe('libexactbaked_1.so');
    expect(packagedImage).toBe(image);
    for (const library of libraries) writeFileSync(library, library);
    const jniLibs = resolve(dir, 'jniLibs/arm64-v8a');
    mkdirSync(jniLibs, { recursive: true });
    expect(stageGpuLibraries(libraries, jniLibs)).toEqual(['-PgpuModules=libfiddl_gpu.so,libExactBaked.so']);
    for (const library of libraries) expect(readFileSync(resolve(jniLibs, basename(library)), 'utf8')).toBe(library);
    expect(stageGpuLibraries([], jniLibs)).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

const releaseJavaEnv = androidJavaEnv(process.env);
const releaseSdk = androidSdk(process.env);
test.skipIf(!(process.env.ANDROID_NDK_HOME && existsSync(process.env.ANDROID_NDK_HOME)) && !existsSync(resolve(releaseSdk, 'ndk')))('an Android data image maps each verified blob at 16-byte alignment and refuses stale files', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-data-'));
  try {
    mkdirSync(resolve(dir, 'plans'));
    const widget = 'plans/Some-Widget.plan';
    const blobs = {'app.plan': 'initial contract', 'app.hbc': 'initial module', [widget]: 'widget plan'};
    const gpuName = 'libExactBaked.so', gpu = resolve(dir, gpuName);
    const card = text => ({bytes:Buffer.byteLength(text), sha256:createHash('sha256').update(text).digest('hex')});
    let compat;
    const link = () => stageAndroidBake(dir, dir, androidToolchainEnv(), ANDROID_TARGET, [{ kind: 'Some-Widget' }],
      androidBakeLibraryName(existsSync(gpu) ? [gpuName] : []), compat);
    const stage = () => {
      blobs['app.module.json'] = JSON.stringify({module:{file:'app.hbc', ...card(blobs['app.hbc'])}});
      const assets = [widget, 'app.hbc', 'app.module.json'].map(file => ({
        name:file === widget ? file : 'typescript/' + file, ...card(blobs[file]),
      }));
      compat = {inputs:{hermesBytecode:99}, embedded:{plan:card(blobs['app.plan']), assets}};
      blobs['compat.json'] = JSON.stringify(compat);
      for (const [file, bytes] of Object.entries(blobs)) writeFileSync(resolve(dir, file), bytes);
      return link();
    };
    stage();
    writeFileSync(gpu, 'gpu library');
    blobs['app.plan'] = 'edited contract';
    blobs['app.hbc'] = 'edited module';
    const path = stage(), image = readFileSync(path);
    expect(readFileSync(gpu, 'utf8')).toBe('gpu library');
    expect(loadAlignment(path)).toBeGreaterThanOrEqual(16384);
    for (const bytes of Object.values(blobs)) {
      const at = image.indexOf(bytes);
      expect(at).toBeGreaterThanOrEqual(16);
      expect(at % 16).toBe(0);
      expect(image.readBigUInt64LE(at - 16)).toBe(BigInt(bytes.length));
    }
    expect(image.includes('initial contract')).toBe(false);
    expect(image.includes('initial module')).toBe(false);
    for (const file of ['app.plan', widget, 'app.module.json']) {
      const stale = file === 'app.module.json' ? JSON.stringify({...JSON.parse(blobs[file]), appId:'older'}) : 'x'.repeat(blobs[file].length);
      writeFileSync(resolve(dir, file), stale);
      expect(link).toThrow(file + ' differs from the final bake receipt');
      writeFileSync(resolve(dir, file), blobs[file]);
    }
    rmSync(resolve(dir, 'app.hbc'));
    expect(link).toThrow('app.hbc');
    rmSync(resolve(dir, 'app.module.json'));
    expect(link).toThrow('app.module.json');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.skipIf(process.platform === 'win32' || !releaseJavaEnv || !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))(
  'the release accepts a package POI session and refuses initialization or an allow-all validator on its service', () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-car-service-')), source = resolve(dir, 'car');
    try {
      mkdirSync(source);
      const appSource = resolve(dir, 'modules/android');
      mkdirSync(appSource, {recursive:true});
      writeFileSync(resolve(appSource, 'Poi.kt'), 'package fixture.car; class Museum');
      writeFileSync(resolve(dir, 'package.json'), JSON.stringify({name:'car-fixture'}));
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({app:{id:'dev.exact.ci', name:'CI'}}));
      const name = 'fixture.car.Poi', declaration = {carAppService:{name, category:'POI', minCarApiLevel:1}};
      writeFileSync(resolve(source, 'exact.json'), JSON.stringify({manifest:declaration}));
      const fragment = manifestFragment([{extension:'fixture', className:'fixture.car.Module', manifest:declaration}]);
      writeFileSync(resolve(dir, 'fragment.xml'), fragment);
      const compile = (body, flags = []) => {
        writeFileSync(resolve(source, 'Poi.kt'), `package fixture.car
import androidx.car.app.*
class Poi : dev.exact.car.PoiCarAppService() {
    override fun onCreateSession(info: SessionInfo): Session = object : Session() {
        override fun onCreateScreen(intent: android.content.Intent): Screen = error("fixture")
    }
    ${body}
}
`);
        return spawnSync(resolve(import.meta.dir, '../host/android/gradlew'), [':app:checkReleaseCarManifest', '--console=plain',
          '-PapplicationId=dev.exact.ci', '-PappName=CI', '-Papp=ci', `-PappDir=${dir}`, `-PappBuildDir=${dir}/app`,
          `-PcanvasBuildDir=${dir}/canvas`, '--project-cache-dir', `${dir}/cache`, `-PextensionDirs=${source}`,
          `-PcarDeclaration=${source}/exact.json`, `-PcarSourceDirs=${source}`, `-PcarAppService=${name}`, `-PmanifestFragment=${dir}/fragment.xml`,
          '-Pmaven=androidx.car.app:app:1.7.0', `-PmavenLock=${dir}/gradle.lockfile`, ...flags],
        {cwd:resolve(import.meta.dir, '../host/android'), encoding:'utf8', timeout:180000, env:{...releaseJavaEnv, ANDROID_HOME:releaseSdk}});
      };
      const valid = compile('', ['--write-locks']);
      expect(valid.status, valid.stdout + valid.stderr).toBe(0);
      for (const [body, error] of [
        ['init { android.util.Log.i("Fixture", "initialization") }', 'must have an empty constructor'],
        ['override fun createHostValidator() = androidx.car.app.validation.HostValidator.ALLOW_ALL_HOSTS_VALIDATOR', 'final and cannot be overridden'],
      ]) {
        const refused = compile(body);
        expect(refused.status).toBe(1);
        expect(refused.stdout + refused.stderr).toContain(error);
      }
      writeFileSync(resolve(dir, 'fragment.xml'), fragment.replace('</application>',
        '<provider android:name="fixture.car.Init" android:authorities="dev.exact.ci.init" android:exported="false" /></application>'));
      const startup = compile('');
      expect(startup.status).toBe(1);
      expect(startup.stdout + startup.stderr).toContain('cannot start provider fixture.car.Init');
    } finally { rmSync(dir, {recursive:true, force:true}); }
  }, 550000);

for (const [id, minimumOS, development = false] of [[undefined, '12'], [undefined, '12', true], ['com.example.android_app', '11'], ['com.example.android_app', '12']]) test.skipIf(process.platform !== 'darwin' || !releaseJavaEnv ||
  !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))(`Android release metadata and signing reach Gradle with ${id ?? 'the default package'} on Android ${minimumOS}, development=${development}`, async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-release-'));
  const packageId = id ?? 'dev.exact.ci';
  const permissions = id ? ['android.permission.BLUETOOTH maxSdkVersion=30', 'android.permission.BLUETOOTH_CONNECT'] : [];
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ app: { id: 'dev.exact.ci', name: 'CI' },
      host: { android: { id, minimumOS } },
      shortcuts: [{ name: 'Open', url: '/open' }] }));
    writeFileSync(resolve(dir, 'upload.jks'), 'configuration fixture');
    const init = resolve(dir, 'inspect.gradle');
    writeFileSync(init, `allprojects { repositories { maven { url = uri('https://127.0.0.1:9/unused-ci-mirror') } } }
    gradle.projectsEvaluated {
      def app = gradle.rootProject.project(':app')
      app.tasks.register('inspectRelease') {
        doLast {
          def android = app.extensions.getByName('android')
          def signing = android.buildTypes.release.signingConfig
          println('EXACT_RELEASE=' + groovy.json.JsonOutput.toJson([
            id: android.defaultConfig.applicationId, suffix: android.defaultConfig.applicationIdSuffix,
            code: android.defaultConfig.versionCode, version: android.defaultConfig.versionName,
            signing: signing.name, store: signing.storeFile.name,
            passwords: signing.storePassword == 'store-secret' && signing.keyPassword == 'key-secret',
            alias: signing.keyAlias]))
        }
      }
    }`);
    const result = spawnSync(resolve(import.meta.dir, '../host/android/gradlew'), ['--no-daemon', '--console=plain', '-I', init,
      ':app:writeReleaseManifestPermissions', ':app:inspectRelease', ...(development ? ['-PdevelopmentApk=1', '-PexactDevelopment=1'] : []), `-PapplicationId=${packageId}.dev`, '-PappName=CI Dev', '-Papp=ci', `-Ppermissions=${permissions.join(',')}`,
      ...(id ? ['-PandroidFeatures=android.hardware.bluetooth_le required=false,android.software.companion_device_setup'] : []), `-PappDir=${dir}`, `-PappBuildDir=${dir}/app`, `-PcanvasBuildDir=${dir}/canvas`, '--project-cache-dir', `${dir}/cache`],
    { cwd: resolve(import.meta.dir, '../host/android'), encoding: 'utf8', timeout: 180000,
      env: { ...releaseJavaEnv, ANDROID_HOME: releaseSdk,
        EXACT_BUILD_NUMBER: '42', EXACT_VERSION: '2.3.4', EXACT_KEYSTORE: resolve(dir, 'upload.jks'),
        EXACT_KEYSTORE_PASSWORD: 'store-secret', EXACT_KEY_ALIAS: 'upload', EXACT_KEY_PASSWORD: 'key-secret' } });
    expect(result.status, result.stdout + result.stderr).toBe(0);
    const line = result.stdout.split('\n').find(line => line.startsWith('EXACT_RELEASE='));
    expect(JSON.parse(line.slice('EXACT_RELEASE='.length))).toEqual({ id: `${packageId}.dev`, suffix: null, code: 42, version: '2.3.4', signing: 'upload', store: 'upload.jks', passwords: true, alias: 'upload' });
    const { readdirSync } = await import('node:fs');
    const manifests = readdirSync(resolve(dir, 'app/intermediates'), { recursive: true })
      .filter(path => /merged_manifest.*AndroidManifest.xml$/.test(path));
    expect(manifests.length).toBeGreaterThan(0);
    const merged = readFileSync(resolve(dir, 'app/intermediates', manifests[0]), 'utf8');
    const names = JSON.parse(readFileSync(resolve(dir, 'app/manifest-permissions.json'), 'utf8'));
    const manifestNames = [...merged.matchAll(/<uses-permission\s[^>]*?android:name="([^"]+)"/g)].map(match => match[1]);
    expect(names).toEqual([...new Set(manifestNames)].sort());
    expect(names).toContain('android.permission.INTERNET');
    expect(merged).toContain(`package="${packageId}.dev"`);
    expect(merged).toContain('android:label="CI Dev"');
    expect(merged).not.toContain('android:debuggable="true"');
    expect(merged).toContain(`android:authorities="${packageId}.dev.exact.files"`);
    if (id) {
      if (minimumOS === '11') expect(merged).toMatch(/android:name="android.permission.BLUETOOTH"\s+android:maxSdkVersion="30"/);
      else expect(merged).not.toContain('android:name="android.permission.BLUETOOTH"');
      expect(merged).not.toContain('android.permission.BLUETOOTH_ADMIN');
      expect(merged).toContain('android:name="android.permission.BLUETOOTH_CONNECT"');
      expect(merged).not.toContain('android.permission.BLUETOOTH_SCAN');
      expect(merged).not.toContain('neverForLocation');
      expect(merged).toMatch(/android:name="android.hardware.bluetooth_le"\s+android:required="false"/);
      expect(merged).toMatch(/android:name="android.software.companion_device_setup"\s+android:required="true"/);
      expect(merged).not.toContain('android.hardware.android.');
      expect(merged).not.toContain('android.permission.ACCESS_FINE_LOCATION');
    } else expect(merged).not.toContain('android.permission.BLUETOOTH');
    const shortcuts = readFileSync(resolve(dir, 'app/shortcuts/res/xml/exact_shortcuts.xml'), 'utf8');
    expect(shortcuts).toContain(`android:targetPackage="${packageId}.dev"`);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 200000);

test.skipIf(process.platform !== 'darwin' || !releaseJavaEnv ||
  !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))('development APKs keep shrinking and release artifacts; production keeps full R8 and lint vital', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-packaging-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({app:{id:'dev.exact.ci', name:'CI'}}));
    const init = resolve(dir, 'inspect.gradle');
    writeFileSync(init, `gradle.projectsEvaluated {
      def android = gradle.rootProject.project(':app').extensions.getByName('android')
      def release = android.buildTypes.release
      println('EXACT_PACKAGING=' + groovy.json.JsonOutput.toJson([
        minify: release.minifyEnabled, shrinkResources: release.shrinkResources, debuggable: release.debuggable,
        lint: android.lint.checkReleaseBuilds, locales: android.androidResources.localeFilters.toList().sort(),
        rules: release.proguardFiles.collect { it.name }]))
    }`);
    const graph = (development, extra = []) => spawnSync(resolve(import.meta.dir, '../host/android/gradlew'), [
      '--no-daemon', '--console=plain', '-I', init, '-m', ':app:assembleRelease',
      ...(development ? ['-PdevelopmentApk=1', '-PexactDevelopment=1'] : ['-PexactDevelopment=0']),
      '-PapplicationId=dev.exact.ci', '-PappName=CI', '-Papp=ci', `-PappDir=${dir}`,
      `-PappBuildDir=${dir}/app`, `-PcanvasBuildDir=${dir}/canvas`, '--project-cache-dir', `${dir}/cache`, ...extra,
    ], {cwd:resolve(import.meta.dir, '../host/android'), encoding:'utf8', timeout:180000,
      env:{...releaseJavaEnv, ANDROID_HOME:releaseSdk}});
    for (const development of [false, true]) {
      const result = graph(development, development ? [] : ['-PlocaleFilters=en,b+zh+CN']);
      expect(result.status, result.stdout + result.stderr).toBe(0);
      expect(result.stdout).toContain(':app:minifyReleaseWithR8');
      expect(result.stdout).toContain(':canvas:compileReleaseKotlin');
      if (development) expect(result.stdout).not.toContain('lintVital');
      else expect(result.stdout).toContain(':app:lintVitalRelease');
      const line = result.stdout.split('\n').find(line => line.startsWith('EXACT_PACKAGING='));
      const config = JSON.parse(line.slice('EXACT_PACKAGING='.length));
      expect(config).toEqual({minify:true, shrinkResources:true, debuggable:false, lint:!development,
        locales: development ? [] : ['b+zh+CN', 'en'],
        rules:[...(development ? ['proguard-development.pro'] : []), expect.stringMatching(/^proguard-android-optimize\.txt(?:-.*)?$/), 'proguard-rules.pro']});
    }
    expect(readFileSync(resolve(import.meta.dir, '../host/android/app/proguard-development.pro'), 'utf8').trim())
      .toBe('-dontoptimize\n-dontobfuscate');
    const keep = readFileSync(resolve(import.meta.dir, '../host/android/app/src/main/res/raw/exact_keep.xml'), 'utf8');
    for (const res of ['@drawable/exact_notification', '@drawable/exact_playback_icon', '@raw/exact_activities', '@raw/exact_widgets', '@xml/exact_channels', '@string/exact_channel_*', '@raw/exact_channel_*', '@string/google_app_id']) {
      expect(keep).toContain(res);
    }
  } finally { rmSync(dir, {recursive:true, force:true}); }
}, 600000);

test.skipIf(process.platform !== 'darwin' || !releaseJavaEnv ||
  !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))('a written Maven lock accepts the reader it was made for and refuses a newer shell dependency', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-locks-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({app:{id:'dev.exact.locks', name:'Locks'}}));
    const init = resolve(dir, 'resolve.gradle');
    writeFileSync(init, `gradle.projectsEvaluated {
      def app = gradle.rootProject.project(':app')
      app.tasks.register('resolveRuntime') {
        doLast {
          app.configurations.releaseRuntimeClasspath.incoming.resolutionResult.allDependencies.each {
            if (it instanceof org.gradle.api.artifacts.result.UnresolvedDependencyResult) throw it.failure
          }
        }
      }
    }
    gradle.afterProject { p ->
      if (p.path == ':app' && p.hasProperty('keepBeforeFold')) p.configurations.configureEach {
        resolutionStrategy.force('androidx.window:window:1.3.0')
      }
      if (p.path == ':canvas' && p.hasProperty('unavailableWindow')) {
        p.configurations.implementation.dependencies.removeIf { it.group == 'androidx.window' && it.name == 'window' }
        p.dependencies.add('implementation', 'androidx.window:window:999.0.0')
      }
      if (p.path == ':canvas' && p.hasProperty('beforeFold')) {
        p.configurations.implementation.dependencies.removeIf {
          it.group == 'androidx.window' || it.name == 'kotlinx-coroutines-android'
        }
      }
    }`);
    // Push brings older Kotlin transitives into a graph whose reader selects the current stdlib.
    const {maven} = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/push/android/exact.json'), 'utf8'));
    // window-java brought Window and coroutines before the reader used either.
    maven.push('androidx.window:window-java:1.3.0');
    const args = ['--no-watch-fs', '--no-daemon', '--console=plain', '-I', init,
      '-Papp=locks', '-PapplicationId=dev.exact.locks', '-PappName=Locks', `-PappDir=${dir}`,
      `-PappBuildDir=${dir}/app`, `-PcanvasBuildDir=${dir}/canvas`, '--project-cache-dir', `${dir}/cache`,
      `-Pmaven=${maven.join(',')}`, `-PmavenLock=${dir}/gradle.lockfile`];
    const run = tasks => spawnSync(resolve(import.meta.dir, '../host/android/gradlew'), [...args, ...tasks], {
      cwd: resolve(import.meta.dir, '../host/android'), encoding:'utf8', timeout:180000, maxBuffer: 1 << 28,
      env:{...releaseJavaEnv, ANDROID_HOME:releaseSdk},
    });
    const written = run(['-PbeforeFold', ':app:dependencies', ':app:resolveRuntime', '--write-locks']);
    expect(written.status, written.stdout + written.stderr).toBe(0);
    const strict = run(['-PbeforeFold', ':app:resolveRuntime']);
    expect(strict.status, strict.stdout + strict.stderr).toBe(0);
    const forced = run(['-PkeepBeforeFold', ':app:resolveRuntime']);
    expect(forced.status, forced.stdout + forced.stderr).toBe(0);
    const stale = run([':app:resolveRuntime']);
    expect(stale.status).toBe(1);
    expect(stale.stderr).toMatch(/androidx.window:window.*1\.5\.0.*locked.*1\.3\.0/);
    expect(stale.stderr).toContain('--write-locks');
    const report = run([':app:checkMavenLock']);
    expect(report.status).toBe(1);
    expect(report.stderr).toContain('androidx.window:window');
    const rewrite = run([':app:dependencies', ':app:resolveRuntime', '--write-locks']);
    expect(rewrite.status, rewrite.stdout + rewrite.stderr).toBe(0);
    const current = run([':app:checkMavenLock']);
    expect(current.status, current.stdout + current.stderr).toBe(0);
    const unchecked = run(['--offline', '-PunavailableWindow', ':app:checkMavenLock']);
    expect(unchecked.status).toBe(1);
    expect(unchecked.stderr).toContain('androidx.window:window:999.0.0');
    // Writing locks with backgroundPlayback (androidTestImplementation androidx.test:runner:1.5.0) must keep
    // debugAndroidTestRuntimeClasspath consistent with debugRuntimeClasspath so strict checkMavenLock accepts it.
    const playbackManifest = resolve(dir, 'playback.json'), playbackLockPath = resolve(dir, 'playback.lockfile');
    writeFileSync(playbackManifest, JSON.stringify({ app: { id: 'dev.exact.locks', name: 'Locks' }, audio_session: 'playback' }));
    const playbackArgs = ['-Pvideo=1', `-PvideoBuildDir=${dir}/video`, `-PappManifest=${playbackManifest}`, `-PmavenLock=${playbackLockPath}`];
    const playbackWrite = run([...playbackArgs, ':app:checkMavenLock', '--write-locks']);
    expect(playbackWrite.status, playbackWrite.stdout + playbackWrite.stderr).toBe(0);
    const playbackLock = readFileSync(playbackLockPath, 'utf8');
    expect(playbackLock).not.toContain('androidx.annotation:annotation:1.2.0=');
    expect(playbackLock).toMatch(/androidx\.annotation:annotation:1\.9\.1=.*debugAndroidTestRuntimeClasspath/);
    const playbackCheck = run([...playbackArgs, ':app:checkMavenLock']);
    expect(playbackCheck.status, playbackCheck.stdout + playbackCheck.stderr).toBe(0);
  } finally { rmSync(dir, {recursive:true, force:true}); }
}, 400000);

const checkoutAndroidDir = resolve(import.meta.dir, '../host/android');
const isDir = path => { try { return statSync(path).isDirectory(); } catch { return false; } };
const isFile = path => { try { return statSync(path).isFile(); } catch { return false; } };
const snapshotTree = root => {
  const entries = [];
  const walk = (dir, rel = '') => {
    for (const name of readdirSync(dir).sort()) {
      const full = join(dir, name), key = rel ? `${rel}/${name}` : name;
      const st = lstatSync(full);
      if (st.isDirectory()) {
        entries.push(`d:${key}`);
        walk(full, key);
      } else if (st.isSymbolicLink()) {
        entries.push(`l:${key}->${readlinkSync(full)}`);
      } else {
        const hash = createHash('sha256').update(readFileSync(full)).digest('hex');
        entries.push(`f:${key}:${st.size}:${hash}`);
      }
    }
  };
  walk(root);
  return entries;
};
// Copy the Android Gradle source tree into a test-owned directory and stage a separate temporary Gradle project root
// from it so tests neither touch the checkout nor fail if a concurrent build changes the checkout.
const stageIsolatedAndroidProject = dir => {
  const repoRoot = resolve(import.meta.dir, '..');
  const sourceRoot = resolve(dir, 'source/host/android');
  const projectWorkspace = resolve(dir, 'project');
  const projectRoot = resolve(projectWorkspace, 'host/android');
  mkdirSync(resolve(sourceRoot, 'gradle/wrapper'), { recursive: true });
  for (const file of ['build.gradle.kts', 'settings.gradle.kts', 'gradle.properties', 'gradlew']) {
    const src = resolve(checkoutAndroidDir, file), dst = resolve(sourceRoot, file);
    copyFileSync(src, dst);
    if (process.platform !== 'win32' && file === 'gradlew') chmodSync(dst, statSync(src).mode & 0o777);
  }
  for (const file of ['gradle/libs.versions.toml', 'gradle/wrapper/gradle-wrapper.jar', 'gradle/wrapper/gradle-wrapper.properties']) {
    copyFileSync(resolve(checkoutAndroidDir, file), resolve(sourceRoot, file));
  }
  writeFileSync(resolve(sourceRoot, 'gradle/verification-metadata.xml'), '<!-- sentinel -->\n');
  for (const sub of ['app', 'canvas', 'video', 'widgets', 'reference']) {
    const srcSub = resolve(checkoutAndroidDir, sub), dstSub = resolve(sourceRoot, sub);
    mkdirSync(dstSub, { recursive: true });
    for (const entry of readdirSync(srcSub)) {
      if (entry === 'build' || entry.startsWith('.')) continue;
      cpSync(resolve(srcSub, entry), resolve(dstSub, entry), { recursive: true });
    }
  }
  mkdirSync(resolve(projectRoot, 'gradle'), { recursive: true });
  for (const top of ['kernel', 'packages', 'vendor']) {
    symlinkSync(resolve(repoRoot, top), resolve(projectWorkspace, top), 'junction');
  }
  for (const file of ['build.gradle.kts', 'settings.gradle.kts', 'gradle.properties']) {
    copyFileSync(resolve(sourceRoot, file), resolve(projectRoot, file));
  }
  copyFileSync(resolve(sourceRoot, 'gradle/libs.versions.toml'), resolve(projectRoot, 'gradle/libs.versions.toml'));
  for (const sub of ['app', 'canvas', 'video', 'widgets', 'reference']) {
    const srcSub = resolve(sourceRoot, sub), dstSub = resolve(projectRoot, sub);
    mkdirSync(dstSub, { recursive: true });
    for (const entry of readdirSync(srcSub)) {
      const srcPath = resolve(srcSub, entry), dstPath = resolve(dstSub, entry);
      if (statSync(srcPath).isDirectory()) symlinkSync(srcPath, dstPath, 'junction');
      else copyFileSync(srcPath, dstPath);
    }
  }
  return { sourceRoot, projectRoot };
};
// Stage a private writable wrapper cache under `destDists`, reading only verified unpacked distributions from
// `srcDists` so `gradlew` never creates directories or acquires `.lck` files inside the inherited Gradle home.
const seedPrivateWrapperDists = (destDists, srcDists) => {
  mkdirSync(destDists, { recursive: true });
  if (!isDir(srcDists)) return;
  for (const distName of readdirSync(srcDists)) {
    const distDir = join(srcDists, distName);
    if (!isDir(distDir)) continue;
    for (const hash of readdirSync(distDir)) {
      const srcHashDir = join(distDir, hash);
      if (!isDir(srcHashDir)) continue;
      const okFile = `${distName}.zip.ok`;
      const entries = readdirSync(srcHashDir);
      const subdirs = entries.filter(e => isDir(join(srcHashDir, e)));
      if (!isFile(join(srcHashDir, okFile)) || subdirs.length !== 1) continue;
      const unpacked = join(srcHashDir, subdirs[0]), libDir = join(unpacked, 'lib');
      if (!isDir(libDir)) continue;
      if (readdirSync(libDir).filter(f => /^gradle-launcher-.*\.jar$/.test(f)).length !== 1) continue;
      const dstHashDir = join(destDists, distName, hash);
      mkdirSync(dstHashDir, { recursive: true });
      writeFileSync(join(dstHashDir, okFile), '');
      symlinkSync(unpacked, join(dstHashDir, subdirs[0]), 'junction');
    }
  }
};

test('mavenGraph.kept normalizes CRLF to LF in gradle-verification.xml', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-maven-lf-'));
  let graph;
  try {
    const { sourceRoot, projectRoot } = stageIsolatedAndroidProject(dir);
    const before = snapshotTree(sourceRoot);
    const appDir = resolve(dir, 'app');
    mkdirSync(appDir, { recursive: true });
    const placed = resolve(projectRoot, 'gradle/verification-metadata.xml');
    const env = { ...process.env, GRADLE_USER_HOME: resolve(dir, 'gradle-user-home') };
    graph = mavenGraph({ dir: appDir, name: 'lf' }, true, ['org.apache.commons:commons-lang3:3.17.0'], env, [], projectRoot);
    const coldHome = graph.env.GRADLE_USER_HOME;
    expect(existsSync(resolve(projectRoot, '.gradle/verification.lock'))).toBe(true);
    writeFileSync(placed, '<?xml version="1.0" encoding="UTF-8"?>\r\n<verification-metadata/>\r\n');
    graph.kept();
    expect(readFileSync(resolve(appDir, 'gradle-verification.xml'), 'utf8'))
      .toBe('<?xml version="1.0" encoding="UTF-8"?>\n<verification-metadata/>\n');
    graph.done();
    graph = null;
    expect(existsSync(placed)).toBe(false);
    expect(existsSync(coldHome)).toBe(false);
    expect(snapshotTree(sourceRoot)).toEqual(before);
  } finally {
    graph?.done();
    rmSync(dir, { recursive: true, force: true });
  }
});

test.skipIf(!releaseJavaEnv || !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))(
  'writing Maven verification metadata records all three aapt2 host classifiers deterministically and verifies strictly', async () => {
    const buildTools = androidSdkPackages().find(pkg => pkg.id.startsWith('build-tools;')).version;
    const localAapt2 = resolve(releaseSdk, 'build-tools', buildTools, process.platform === 'win32' ? 'aapt2.exe' : 'aapt2');
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-aapt2-locks-'));
    const homes = [];
    try {
      const { sourceRoot, projectRoot } = stageIsolatedAndroidProject(dir);
      const before = snapshotTree(sourceRoot);
      const [gradleCmd, ...gradlePrefix] = gradleWrapper(process.platform, releaseJavaEnv, sourceRoot);
      const placed = resolve(projectRoot, 'gradle/verification-metadata.xml');
      // Export a Gradle cache's files-2.1 tree into a local file:// Maven repository, including `.module`
      // file URL aliases (e.g. `window-core.aar` -> `window-core-android-1.5.0.aar`).
      const linkOrCopy = (src, dest) => {
        rmSync(dest, { force: true });
        if (process.platform !== 'win32') { symlinkSync(src, dest); return; }
        try { linkSync(src, dest); } catch { copyFileSync(src, dest); }
      };
      const exportFiles21 = (files21, repoDir) => {
        if (!existsSync(files21)) return;
        for (const group of readdirSync(files21)) {
          const gd = join(files21, group);
          if (!statSync(gd).isDirectory()) continue;
          for (const art of readdirSync(gd)) {
            const ad = join(gd, art);
            if (!statSync(ad).isDirectory()) continue;
            for (const ver of readdirSync(ad)) {
              const vd = join(ad, ver);
              if (!statSync(vd).isDirectory()) continue;
              const byName = new Map();
              for (const hash of readdirSync(vd)) {
                const hd = join(vd, hash);
                if (!statSync(hd).isDirectory()) continue;
                for (const file of readdirSync(hd)) {
                  const list = byName.get(file) ?? [];
                  list.push(join(hd, file));
                  byName.set(file, list);
                }
              }
              const destDir = join(repoDir, ...group.split('.'), art, ver);
              const single = new Map();
              for (const [file, list] of byName) {
                if (list.length !== 1) continue;
                mkdirSync(destDir, { recursive: true });
                single.set(file, list[0]);
                linkOrCopy(list[0], join(destDir, file));
              }
              for (const [file, src] of single) {
                if (!file.endsWith('.module')) continue;
                let meta;
                try { meta = JSON.parse(readFileSync(src, 'utf8')); } catch { continue; }
                for (const variant of meta.variants ?? []) {
                  for (const entry of variant.files ?? []) {
                    if (!entry?.name || !entry?.url || entry.url === entry.name || entry.url.includes('/') || entry.url.includes('\\')) continue;
                    const target = single.get(entry.name);
                    if (target && !single.has(entry.url)) linkOrCopy(target, join(destDir, entry.url));
                  }
                }
              }
            }
          }
        }
      };

      const fixtureRepo = resolve(dir, 'fixture-repo');
      const fixtureRepoUri = pathToFileURL(fixtureRepo).href.replaceAll("'", '%27');
      const writeRepoInit = (file, depUris) => writeFileSync(file, `beforeSettings { s ->
        s.pluginManagement.repositories.clear()
        s.pluginManagement.repositories.maven { url = uri('${fixtureRepoUri}') }
        // Register after all init.d scripts load so test-owned repositories run after any inherited settingsEvaluated mirror.
        gradle.settingsEvaluated { evaluated ->
          evaluated.dependencyResolutionManagement.repositories.clear()
          ${depUris.map(u => `evaluated.dependencyResolutionManagement.repositories.maven { url = uri('${u}') }`).join('\n          ')}
        }
      }`);
      const fixtureRepoInit = resolve(dir, 'fixture-repo.gradle');
      writeRepoInit(fixtureRepoInit, [fixtureRepoUri]);
      const warmHome = releaseJavaEnv.GRADLE_USER_HOME || resolve(homedir(), '.gradle');
      const privateWrapperDists = resolve(dir, 'wrapper-dists');
      seedPrivateWrapperDists(privateWrapperDists, resolve(warmHome, 'wrapper/dists'));
      const freshHome = ({ inheritInit = false } = {}) => {
        const home = mkdtempSync(resolve(tmpdir(), 'exact-gradle-locks-'));
        const keptFiles = inheritInit ? ['gradle.properties', 'init.gradle', 'init.gradle.kts', 'init.d'] : ['gradle.properties'];
        for (const kept of keptFiles) {
          const src = resolve(warmHome, kept);
          if (existsSync(src)) cpSync(src, resolve(home, kept), { recursive: true });
        }
        mkdirSync(resolve(home, 'wrapper'));
        symlinkSync(privateWrapperDists, resolve(home, 'wrapper/dists'), 'junction');
        homes.push(home);
        return home;
      };
      const appendGradleProperty = (home, line) => {
        const props = resolve(home, 'gradle.properties');
        const existing = existsSync(props) ? readFileSync(props, 'utf8') : '';
        // Replace any symlink copied from the inherited Gradle home with a private regular file before writing.
        rmSync(props, { force: true });
        writeFileSync(props, `${existing}${existing && !existing.endsWith('\n') ? '\n' : ''}${line}\n`);
      };
      const makeApp = label => {
        const appDir = resolve(dir, label);
        mkdirSync(appDir, { recursive: true });
        writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ app: { id: 'dev.exact.locks', name: 'Locks' } }));
        return appDir;
      };
      const runGradle = async (appDir, gradleHome, tasks, { offline = true, repoInit = fixtureRepoInit, aapt2Version = '', aapt2Override = '' } = {}) => {
        const proc = Bun.spawn([
          gradleCmd, ...gradlePrefix, '--gradle-user-home', gradleHome, `-Dgradle.user.home=${gradleHome}`,
          '--no-watch-fs', '--no-daemon', '--console=plain',
          ...(offline ? ['--offline', ...(existsSync(fixtureRepo) ? ['-I', repoInit] : [])] : []),
          '-Papp=locks', '-PapplicationId=dev.exact.locks', '-PappName=Locks', `-PappDir=${appDir}`,
          `-PappBuildDir=${appDir}/app`, `-PcanvasBuildDir=${appDir}/canvas`,
          `-PvideoBuildDir=${appDir}/video`, `-PwidgetsBuildDir=${appDir}/widgets`,
          '--project-cache-dir', `${appDir}/cache`, `-Pkotlin.project.persistent.dir=${appDir}/kotlin`,
          '-Pmaven=org.apache.commons:commons-lang3:3.17.0', `-PmavenLock=${appDir}/gradle.lockfile`,
          `-Pandroid.aapt2Version=${aapt2Version}`, `-Pandroid.aapt2FromMavenOverride=${aapt2Override}`,
          '-Pandroid.aapt2Platform=',
          ...tasks,
        ], {
          cwd: projectRoot, stdout: 'pipe', stderr: 'pipe',
          env: { ...releaseJavaEnv, ANDROID_HOME: releaseSdk, GRADLE_USER_HOME: gradleHome },
        });
        const timer = setTimeout(() => proc.kill(), 240000);
        try {
          const [status, stdout, stderr] = await Promise.all([
            proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text(),
          ]);
          return { status, stdout, stderr };
        } finally {
          clearTimeout(timer);
        }
      };
      const aapt2Components = xml => [...xml.matchAll(/<component group="com\.android\.tools\.build" name="aapt2" version="([^"]+)">([\s\S]*?)<\/component>/g)]
        .map(([, version, body]) => ({
          version,
          artifacts: [...body.matchAll(/<artifact name="([^"]+)">\s*<sha256 value="([0-9a-f]{64})"/g)]
            .map(([, name, sha256]) => ({ name, sha256 })),
        }));

      const warmFiles21 = resolve(warmHome, 'caches/modules-2/files-2.1');
      let home1 = freshHome(), app1 = makeApp('first'), first;
      if (existsSync(warmFiles21)) {
        exportFiles21(warmFiles21, fixtureRepo);
        rmSync(placed, { force: true });
        first = await runGradle(app1, home1, [':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256']);
      }
      if (!first || first.status !== 0) {
        // Seed the local Maven fixture through Gradle so proxies and mirrors in gradle.properties or init
        // scripts are honoured, then run every compared write offline against it with no live upstream requests.
        const seedHome = freshHome({ inheritInit: true });
        const appSeed = makeApp('seed');
        rmSync(placed, { force: true });
        const seed = await runGradle(appSeed, seedHome, [':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256'], { offline: false });
        expect(seed.status, seed.stdout + seed.stderr).toBe(0);
        rmSync(fixtureRepo, { recursive: true, force: true });
        exportFiles21(resolve(seedHome, 'caches/modules-2/files-2.1'), fixtureRepo);
        home1 = freshHome();
        app1 = makeApp('first-seeded');
        rmSync(placed, { force: true });
        first = await runGradle(app1, home1, [':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256']);
      }
      expect(first.status, first.stdout + first.stderr).toBe(0);
      expect(existsSync(resolve(home1, 'caches'))).toBe(true);
      const xml1 = readFileSync(placed, 'utf8').replaceAll('\r\n', '\n');
      const lock1 = readFileSync(resolve(app1, 'gradle.lockfile'), 'utf8');
      expect(lock1).not.toContain('com.android.tools.build:aapt2:');

      const comps1 = aapt2Components(xml1);
      expect(comps1.length).toBe(1);
      const { version, artifacts } = comps1[0];
      expect(artifacts.map(a => a.name)).toEqual([
        `aapt2-${version}-linux.jar`,
        `aapt2-${version}-osx.jar`,
        `aapt2-${version}-windows.jar`,
        `aapt2-${version}.pom`,
      ]);
      expect(new Set(artifacts.slice(0, 3).map(a => a.sha256)).size).toBe(3);

      // Shuffle resolution order in a second cold Gradle home: output must match byte for byte.
      const shuffleInit = resolve(dir, 'shuffle.gradle');
      writeFileSync(shuffleInit, `gradle.beforeProject { p ->
        if (p.path == ':app') {
          for (c in ['windows', 'osx', 'linux']) {
            def cfg = p.configurations.detachedConfiguration(
              p.dependencies.create("com.android.tools.build:aapt2:${version}:\${c}@jar")
            )
            cfg.canBeConsumed = false
            cfg.canBeResolved = true
            cfg.resolutionStrategy.deactivateDependencyLocking()
            cfg.resolve()
          }
        }
      }`);
      const home2 = freshHome();
      const app2 = makeApp('second');
      rmSync(placed, { force: true });
      const second = await runGradle(app2, home2, ['-I', shuffleInit, ':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256']);
      expect(second.status, second.stdout + second.stderr).toBe(0);
      expect(existsSync(resolve(home2, 'caches'))).toBe(true);
      const xml2 = readFileSync(placed, 'utf8').replaceAll('\r\n', '\n');
      expect(xml2).toBe(xml1);

      // Every host classifier and its POM verify under strict dependency verification using the written metadata;
      // record the files Gradle resolved so staging the alternate version works with file:// mirrors too.
      const resolvedAapt2Json = resolve(dir, 'resolved-aapt2.json');
      const resolvedAapt2Uri = pathToFileURL(resolvedAapt2Json).href.replaceAll("'", '%27');
      const verifyInit = resolve(dir, 'verify.gradle');
      writeFileSync(verifyInit, `gradle.afterProject { p ->
        if (p.path == ':app') {
          p.tasks.register('verifyAllAapt2Hosts') {
            doLast {
              def paths = [:]
              for (c in ['osx', 'windows', 'linux']) {
                def cfg = p.configurations.detachedConfiguration(
                  p.dependencies.create("com.android.tools.build:aapt2:${version}:\${c}@jar")
                )
                cfg.canBeConsumed = false
                cfg.canBeResolved = true
                cfg.resolutionStrategy.deactivateDependencyLocking()
                def files = cfg.resolve()
                if (files.size() != 1 || files[0].name != "aapt2-${version}-\${c}.jar") {
                  throw new GradleException("Unexpected aapt2 artifact for \${c}: \${files}")
                }
                paths[c] = files[0].absolutePath
              }
              def pomCfg = p.configurations.detachedConfiguration(
                p.dependencies.create("com.android.tools.build:aapt2:${version}@pom")
              )
              pomCfg.canBeConsumed = false
              pomCfg.canBeResolved = true
              pomCfg.resolutionStrategy.deactivateDependencyLocking()
              def pomFiles = pomCfg.resolve()
              if (pomFiles.size() != 1 || pomFiles[0].name != "aapt2-${version}.pom") {
                throw new GradleException("Unexpected aapt2 pom: \${pomFiles}")
              }
              paths['pom'] = pomFiles[0].absolutePath
              new File(new java.net.URI('${resolvedAapt2Uri}')).text = groovy.json.JsonOutput.toJson(paths)
            }
          }
        }
      }`);
      writeFileSync(placed, xml1);
      const strict = await runGradle(app1, home1, [
        '--no-configuration-cache', '-I', verifyInit, ':app:verifyAllAapt2Hosts', '--dependency-verification=strict',
      ]);
      expect(strict.status, strict.stdout + strict.stderr).toBe(0);

      // A local aapt2 executable override in its own cold Gradle home produces byte-for-byte identical metadata,
      // even when the home's gradle.properties sets an inherited android.aapt2Version.
      expect(existsSync(localAapt2), `missing SDK aapt2 at ${localAapt2}`).toBe(true);
      const home3 = freshHome();
      appendGradleProperty(home3, 'android.aapt2Version=9.4.1-inherited-bogus');
      const appLocal = makeApp('local-override');
      rmSync(placed, { force: true });
      const localWrite = await runGradle(
        appLocal, home3,
        [':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256'],
        { aapt2Override: localAapt2 },
      );
      expect(localWrite.status, localWrite.stdout + localWrite.stderr).toBe(0);
      expect(existsSync(resolve(home3, 'caches'))).toBe(true);
      const xmlLocal = readFileSync(placed, 'utf8').replaceAll('\r\n', '\n');
      expect(xmlLocal).toBe(xml1);

      // A nondefault android.aapt2Version (exact or bracketed selector) records all three classifiers for that
      // resolved version and omits the default, even with an inherited android.aapt2FromMavenOverride.
      const altVersion = `${version}-alt`;
      const altRepo = resolve(dir, 'alt-aapt2-repo');
      const altModDir = resolve(altRepo, 'com/android/tools/build/aapt2', altVersion);
      mkdirSync(altModDir, { recursive: true });
      const resolvedAapt2 = JSON.parse(readFileSync(resolvedAapt2Json, 'utf8'));
      for (const c of ['linux', 'osx', 'windows']) {
        copyFileSync(resolvedAapt2[c], resolve(altModDir, `aapt2-${altVersion}-${c}.jar`));
      }
      writeFileSync(
        resolve(altModDir, `aapt2-${altVersion}.pom`),
        readFileSync(resolvedAapt2.pom, 'utf8').replaceAll(version, altVersion),
      );
      const altRepoInit = resolve(dir, 'alt-repo.gradle');
      const altRepoUri = pathToFileURL(altRepo).href.replaceAll("'", '%27');
      writeRepoInit(altRepoInit, [altRepoUri, fixtureRepoUri]);
      // Simulate an inherited settingsEvaluated mirror init script clearing repositories; test-owned repoInit must win.
      mkdirSync(resolve(home1, 'init.d'), { recursive: true });
      writeFileSync(resolve(home1, 'init.d/mirror.gradle'), `settingsEvaluated { s ->
        s.dependencyResolutionManagement.repositories.clear()
        s.dependencyResolutionManagement.repositories.maven { url = uri('https://mirror.invalid/maven') }
      }`);
      appendGradleProperty(home1, 'android.aapt2FromMavenOverride=/nonexistent/aapt2');
      for (const [label, selector] of [['alt-version', altVersion], ['bracketed-version', `[${altVersion}]`]]) {
        const appAlt = makeApp(label);
        rmSync(placed, { force: true });
        const altWrite = await runGradle(
          appAlt, home1,
          [':app:processReleaseResources', '--write-locks', '--write-verification-metadata', 'sha256'],
          { repoInit: altRepoInit, aapt2Version: selector },
        );
        expect(altWrite.status, altWrite.stdout + altWrite.stderr).toBe(0);
        const compsAlt = aapt2Components(readFileSync(placed, 'utf8'));
        expect(compsAlt.length).toBe(1);
        expect(compsAlt[0].version).toBe(altVersion);
        expect(compsAlt[0].artifacts.map(a => a.name)).toEqual([
          `aapt2-${altVersion}-linux.jar`,
          `aapt2-${altVersion}-osx.jar`,
          `aapt2-${altVersion}-windows.jar`,
          `aapt2-${altVersion}.pom`,
        ]);
        expect(compsAlt[0].artifacts.slice(0, 3).map(a => a.sha256)).toEqual(artifacts.slice(0, 3).map(a => a.sha256));
      }
      expect(snapshotTree(sourceRoot)).toEqual(before);
    } finally {
      for (const home of homes) rmSync(home, { recursive: true, force: true });
      rmSync(dir, { recursive: true, force: true });
    }
  }, 400000);

test('an APK with a separate bake detects a Contract edit after baking', async () => {
  const { apkChanges } = await import('./agent-stdio.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-apk-bake-inputs-'));
  try {
    const apk = resolve(dir, 'app-release.apk'), library = resolve(dir, 'canvas.so');
    const contract = resolve(dir, 'view.contract'), product = resolve(dir, 'gpu.so'), rust = resolve(dir, 'host.rs');
    const surfaces = resolve(dir, 'surfaces.json');
    const bakeStarted = new Date(10_000), afterBake = new Date(20_000), started = new Date(30_000);
    for (const file of [contract, product, rust, surfaces]) writeFileSync(file, 'input');
    utimesSync(rust, bakeStarted, bakeStarted);
    utimesSync(contract, bakeStarted, bakeStarted);
    utimesSync(product, afterBake, afterBake);
    utimesSync(surfaces, afterBake, afterBake);
    writeFileSync(resolve(dir, 'canvas.d'), `${library}: ${rust}\n`);
    writeFileSync(resolve(dir, 'exact-build.json'), JSON.stringify({
      bakeStarted, started, libraries: [library], workspace: dir, sources: [],
      bakes: [{ paths: [contract, product, surfaces], missing: [], watchedDirectories: [],
        products: [product, surfaces].map(path => ({path, sha256:createHash('sha256').update('input').digest('hex')})) }],
    }));
    expect(apkChanges({ target: resolve(dir, 'target') }, apk)).toEqual([]);
    utimesSync(contract, afterBake, afterBake);
    writeFileSync(surfaces, 'changed');
    utimesSync(surfaces, afterBake, afterBake);
    const changes = apkChanges({ target: resolve(dir, 'target') }, apk);
    expect(changes.map(path => basename(path)).sort()).toEqual(['surfaces.json', 'view.contract']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.skipIf(process.platform === 'win32' || !releaseJavaEnv || !androidSdkPackages().every(pkg => existsSync(resolve(releaseSdk, pkg.path))))(
  'package-private Android ComponentActivity compiles with ActivityResultLauncher, resolves ExactTranslucent/ExactLaunch, and fails on merged-manifest or theme tampering (LLP 1133.030 D9)', () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-private-activity-')), source = resolve(dir, 'sheet');
    try {
      mkdirSync(source);
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ app: { id: 'dev.exact.ci', name: 'CI' } }));
      writeFileSync(resolve(source, 'SheetActivity.kt'), `package fixture.sheet
import android.app.Activity
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import dev.exact.canvas.ExtensionContext

class SheetActivity : ComponentActivity() {
    private val launcher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        setResult(result.resultCode, result.data)
        finish()
    }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null && intent.getBooleanExtra("launch", false)) {
            launcher.launch(Intent(this, ScreenActivity::class.java))
        }
    }
}

class ScreenActivity : ComponentActivity()

class SheetLauncher(private val context: ExtensionContext) {
    fun open(done: (Int, Intent?) -> Unit) {
        context.startActivityForResult(Intent(context.application, SheetActivity::class.java), done)
    }
}
`);
      const fragment = manifestFragment([{
        extension: 'sheet', className: 'fixture.sheet.SheetLauncher',
        manifest: {
          activities: [
            { name: 'fixture.sheet.SheetActivity', private: true },
            { name: 'fixture.sheet.ScreenActivity', private: true, theme: 'opaque' },
          ],
        },
      }]);
      writeFileSync(resolve(dir, 'fragment.xml'), fragment);
      const run = (tasks, extra = []) => spawnSync(resolve(import.meta.dir, '../host/android/gradlew'), [
        '--no-daemon', '--console=plain', ...tasks,
        '-PapplicationId=dev.exact.ci', '-PappName=CI', '-Papp=ci', `-PappDir=${dir}`,
        `-PappBuildDir=${dir}/app`, `-PcanvasBuildDir=${dir}/canvas`, '--project-cache-dir', `${dir}/cache`,
        `-PextensionDirs=${source}`, `-PmanifestFragment=${dir}/fragment.xml`,
        '-Pmaven=androidx.activity:activity:1.9.0', `-PmavenLock=${dir}/gradle.lockfile`, ...extra,
      ], { cwd: resolve(import.meta.dir, '../host/android'), encoding: 'utf8', timeout: 180000, env: { ...releaseJavaEnv, ANDROID_HOME: releaseSdk } });
      const ok = run([':app:compileReleaseKotlin', ':app:checkReleaseCarManifest', ':app:processReleaseResources'], ['--write-locks']);
      expect(ok.status, ok.stdout + ok.stderr).toBe(0);
      // Verify a conflicting manifest entry that widens a private activity is rejected.
      const widenInit = resolve(dir, 'widen.gradle');
      writeFileSync(widenInit, `gradle.afterProject { p ->
        if (p.path == ':app') p.tasks.matching { it.name == 'processReleaseMainManifest' }.configureEach {
          doLast {
            outputs.files.asFileTree.matching { include '**/AndroidManifest.xml' }.forEach { f ->
              def updated = f.text.replaceAll(/(?s)(android:name="fixture\\.sheet\\.SheetActivity"[^>]*android:exported=")false(")/, '\$1true\$2')
              if (updated == f.text) throw new GradleException("expected SheetActivity exported=false in " + f)
              f.write(updated)
            }
          }
        }
      }`);
      const widened = run([':app:checkReleaseCarManifest', '--rerun-tasks'], ['-I', widenInit]);
      expect(widened.status).toBe(1);
      expect(widened.stdout + widened.stderr).toContain('Merged fixture.sheet.SheetActivity differs from the approved manifest entry');
      // Verify an `<activity-alias>` targeting a package-private activity (directly or via resource reference) is rejected.
      const aliasInit = resolve(dir, 'alias.gradle');
      writeFileSync(aliasInit, `gradle.afterProject { p ->
        if (p.path == ':app') p.tasks.matching { it.name == 'processReleaseMainManifest' }.configureEach {
          doLast {
            outputs.files.asFileTree.matching { include '**/AndroidManifest.xml' }.forEach { f ->
              def alias = '        <activity-alias android:name="fixture.sheet.LeakAlias" android:exported="true" android:targetActivity="fixture.sheet.SheetActivity" />\\n    </application>'
              def updated = f.text.replace('</application>', alias)
              if (updated == f.text) throw new GradleException("expected </application> in " + f)
              f.write(updated)
            }
          }
        }
      }`);
      const aliased = run([':app:checkReleaseCarManifest', '--rerun-tasks'], ['-I', aliasInit]);
      expect(aliased.status).toBe(1);
      expect(aliased.stdout + aliased.stderr).toContain('cannot target package-private activity fixture.sheet.SheetActivity');
      const resAliasInit = resolve(dir, 'res-alias.gradle');
      writeFileSync(resAliasInit, `gradle.afterProject { p ->
        if (p.path == ':app') p.tasks.matching { it.name == 'processReleaseMainManifest' }.configureEach {
          doLast {
            outputs.files.asFileTree.matching { include '**/AndroidManifest.xml' }.forEach { f ->
              def alias = '        <activity-alias android:name="fixture.sheet.IndirectAlias" android:exported="true" android:targetActivity="@string/alias_target" />\\n    </application>'
              def updated = f.text.replace('</application>', alias)
              if (updated == f.text) throw new GradleException("expected </application> in " + f)
              f.write(updated)
            }
          }
        }
      }`);
      const resAliased = run([':app:checkReleaseCarManifest', '--rerun-tasks'], ['-I', resAliasInit]);
      expect(resAliased.status).toBe(1);
      expect(resAliased.stdout + resAliased.stderr).toContain('must use a literal android:targetActivity');
      // Verify an external AAR style overriding @style/ExactTranslucent (including via XML character references) is rejected.
      const fakeAarValues = resolve(dir, 'fake-aar/values');
      mkdirSync(fakeAarValues, { recursive: true });
      writeFileSync(resolve(fakeAarValues, 'themes.xml'), '<resources><style name="&#x45;xactTranslucent" parent="android:Theme.DeviceDefault" /></resources>');
      const themeInit = resolve(dir, 'theme.gradle');
      writeFileSync(themeInit, `gradle.afterProject { p ->
        if (p.path == ':app') p.tasks.matching { it.name == 'checkReleaseCarManifest' }.configureEach {
          externalThemeResources.from('${resolve(fakeAarValues, 'themes.xml')}')
        }
      }`);
      const themeTampered = run([':app:checkReleaseCarManifest', '--rerun-tasks'], ['-I', themeInit]);
      expect(themeTampered.status).toBe(1);
      expect(themeTampered.stdout + themeTampered.stderr).toContain('reserve @style/ExactTranslucent for Exact');
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }, 300000);
