// What an Apple app links: the capabilities its composition names, the deployment
// targets it compiles and links for, and the SDK its executable records, with the
// device launch link of LLP 1047.001.001.
import { experimental, spawnSync } from './toolchain.mjs';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync, mkdirSync, renameSync, rmSync, cpSync, statSync } from 'node:fs';
import { basename, dirname, resolve } from 'node:path';
import { compatHasTypescript, scanEmbeddedCompat, singleEmbeddedCompat } from '../../js/bake/src/__exact_env.mjs';

/** Save a distributed image's symbols before removing its local symbol table.
 * `strip` keeps the image's UUID; `strip: false` writes the dSYM alone.
 * A direct Swift link supplies its dSYM: the driver's temporary objects are already gone. */
export function stripForDistribution(executable, dsym, { strip = true, sourceDsym = null } = {}) {
  // dsymutil reports each symbol it could not find in an object file on stderr; only a failure is said.
  const run = (cmd, args) => { const r = spawnSync(cmd, args, { stdio: ['ignore', 'ignore', 'pipe'] }); if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed (${r.status ?? r.signal}): ${r.stderr ?? ''}`); };
  mkdirSync(dirname(dsym), { recursive: true });
  rmSync(dsym, { recursive: true, force: true });
  if (sourceDsym) {
    cpSync(sourceDsym, dsym, { recursive: true });
    rmSync(sourceDsym, { recursive: true });
  } else run('dsymutil', [executable, '-o', dsym]);
  if (!strip) return { dsym, saved: 0 };
  const before = statSync(executable).size;
  run('strip', ['-x', executable]);
  return { dsym, saved: before - statSync(executable).size };
}
/** Embedded products name a dSYM outside their shipped bundle. */
export function stripProductionExecutable(executable, { production, ipa = null, dsym = ipa ? `${ipa.replace(/\.ipa$/, '')}.dSYM` : `${executable}.dSYM`, sourceDsym = null, strip = true }) {
  if (!production) return null;
  return stripForDistribution(executable, dsym, { sourceDsym, strip });
}

/** Production compiler policy (LLP 1047.001 D9). tvOS shares host.ios. */
export function appleProduction(app, platform, args = []) {
  const game = !!app.manifest.game;
  const at = args.indexOf('--optimize');
  const optimize = at >= 0 ? args[at + 1]
    : app.manifest.host?.[platform === 'macos' ? 'macos' : 'ios']?.optimize
      ?? (game ? 'speed' : args.includes('--embed') ? 'size' : platform !== 'macos' ? 'balanced' : 'speed');
  if (!['speed', 'size', 'balanced'].includes(optimize)) throw new Error(`host/apple: --optimize is speed, size or balanced, not ${optimize}`);
  if (game && optimize !== 'speed') throw new Error(`host/apple: games cannot optimize for ${optimize} because their generated Cargo workspace has no ${optimize} profile; use speed`);
  return { optimize, profile: optimize === 'speed' ? 'release' : optimize };
}

/** Whether an Apple face needs the file bridge and its supportedContentTypes initializer. */
export const hasFileParameters = intents => Object.values(intents?.tools ?? {}).some(f => (!f.doors || f.doors.includes('apple')) && Object.values(f.parameters ?? {}).some(p => p.type === 'file'));

/** A Linux builder can target an ARM simulator on another machine, independently of its host CPU. */
export function iosSimulatorTarget(arch = process.env.EXACT_IOS_SIM_ARCH ?? (process.platform === 'linux' ? 'arm64' : process.arch)) {
  const cpu = arch === 'arm64' ? 'arm64' : ['x64', 'x86_64'].includes(arch) ? 'x86_64' : null;
  if (!cpu) throw new Error(`host/apple: unsupported iOS simulator architecture ${arch}; EXACT_IOS_SIM_ARCH is arm64 or x86_64`);
  return { target: cpu === 'arm64' ? 'aarch64-apple-ios-sim' : 'x86_64-apple-ios', triple: `${cpu}-apple-ios17.0-simulator` };
}

/** A dotted version as major.minor, with a patch only when it is not 0: `18` and `18.0.0` are `18.0`. One spelling
 * per version keeps the Swift scratch and triple, which these name, shared between apps that write it differently. */
const majorMinor = version => {
  const parts = String(version).trim().split('.');
  while (parts.length > 2 && Number(parts.at(-1)) === 0) parts.pop();
  return parts.length === 1 ? `${parts[0]}.0` : parts.join('.');
};
const newer = (a, b) => (a.split('.').map(Number).reduce((x, n, i) => x || n - (b.split('.').map(Number)[i] ?? 0), 0) > 0 ? a : b);
/** The deployment targets an app builds for: its manifest's `minimumOS`, never
 * below the host's own floor (Package.swift's). They are what its Info.plist
 * declares, what its executable links for, and what its own Swift modules and
 * packages compile for (Swift refuses an API newer than the target at compile
 * time); `compiledTargets` is what the rest compiles for. */
export function deploymentTargets(app) {
  return {
    ios: newer(majorMinor(app.manifest.host?.ios?.minimumOS ?? '17.0'), '17.0'),
    macos: newer(majorMinor(app.manifest.host?.macos?.minimumOS ?? '14.0'), '14.0'),
  };
}
/** The deployment targets the SDK's units compile for: its Rust and C (the
 * app's crate with them, in one Cargo build), the Swift host, its arms and
 * extensions, and the filter kernels. Outside production trust they compile
 * for iOS's floor whatever the app's `minimumOS`, so every app shares one
 * compile of each, which a minimum of its own compiled cold (about 440 s).
 * Code built for 17.0 runs on every later iOS, and the app installs only where
 * its Info.plist says. Rust and C check no availability as they compile, so the
 * app's crate loses nothing at the floor. An app's `launch` modules compile
 * inside the host's package (`ExactLaunchParts`), where Swift checks
 * availability. Under SwiftPM's native build system (the Linux cross build,
 * toolchain.mjs) they and the executable that imports them take the app's own
 * triple by a target flag of their own (Package.swift's
 * `EXACT_LAUNCH_PARTS_TARGET`), and the rest keeps the floor. Swift Build (a
 * Mac) puts its generated `-target` after a target's flags, so there the whole
 * package compiles at the app's minimum. File faces also use the app's minimum:
 * their supportedContentTypes initializer requires iOS 18. */
export const compiledTargets = (app, trust = process.env.EXACT_UPDATE_TRUST ?? 'development', platform = process.platform) =>
  trust === 'production' || hasFileParameters(app.manifest.intents) || app.manifest.launch?.length && platform !== 'linux' ? deploymentTargets(app) : { ...deploymentTargets(app), ios: '17.0' };

/** The capabilities with a Swift half, by name, and the product each is: the rows of `Package.swift`'s
 * `allCapabilities`, the one list a family's move adds to. */
const SWIFT_CAPABILITIES = (() => {
  const table = readFileSync(new URL('./Package.swift', import.meta.url), 'utf8').match(/^let allCapabilities[^\n]*\n([\s\S]*?)^\]/m)?.[1] ?? '';
  const rows = [...table.matchAll(/^\s*\("([a-z_]+)", "(Exact\w+)"\),$/gm)].map(([, name, product]) => [name, product]);
  if (!rows.length) throw new Error('host/apple: Package.swift has no allCapabilities rows');
  return rows;
})();

/** What links ExactAnimations (Package.swift's `played`): the host plays a
 * box's transitions, drags and motion through the same `animations` op as its
 * CSS animations. */
const PLAYED = ['animations', 'motion', 'drag', 'timelines', 'transitions'];

/** The capabilities a development build links only as production would
 * (LLP 1047.001.000 F): each links a framework that costs every iOS launch
 * its images (QuickLook ~588; PhotosUI, AuthenticationServices ~300 each;
 * SwiftUI; TipKit), and the agent's substitutes answer without them. */
const BY_USE_IN_DEVELOPMENT = ['media_picker', 'auth_session', 'numerals', 'tips', 'show_file', 'calls'];

/** What the archive links (LLP 1047.001 D2, D4, D6; LLP 1047 D8): for a
 * production build, the bake's `inputs.linked`, which the Rust entry also
 * reads, including every capability when the grants are unknown; every
 * capability for every other build, but those of `BY_USE_IN_DEVELOPMENT`,
 * which follow the graph's use-set, the manifest's `link` and auth grants.
 * `link` is `EXACT_APPLE_LINK` for SwiftPM (the names, `none`, or `all`);
 * `products` the Swift capability products the composition links and
 * installs, and an embedder links beside
 * ExactKit. Cargo is told `plan` or `all` before the bake; the Rust entry
 * reads that bake's linked set through `exact_bake::apple_link`.
 * Experimental (`EXACT_EXPERIMENTAL=1`): a `--development` archive links those
 * too, so every app's archive has one composition and shares one ExactKit
 * compile, where each combination of them compiles ExactKit anew; the archive
 * pays their launch time and size. */
export function appleComposition(graph, production, ahead = [], compat = null, developmentArchive = false) {
  const uses = developmentArchive && experimental() ? null : graph?.uses;
  const callsGranted = compat?.reach?.flags?.includes('ExactCalls')
    || String(compat?.inputs?.grantCeiling ?? '').split('\n').some((line) => /^device\.calls(?:-push)?(?:\s|$)/.test(line.trim()));
  const byUse = production ? compat?.inputs?.linked
    : Array.isArray(uses) ? [...uses, ...ahead, ...(compat?.reach?.auth?.sessions === true ? ['auth_session'] : []), ...(callsGranted ? ['calls'] : [])] : null;
  // Frame health follows the bake's set in development too, which leaves it out where app.json says `"mode": "off"`
  // (LLP 1079.000 §5.1)
  const off = compat?.inputs?.linked?.includes('frame_health') === false;
  const names = SWIFT_CAPABILITIES.map(([name]) => name).filter((name) => !off || name !== 'frame_health');
  const link = !Array.isArray(byUse) ? (off ? names.join(',') : 'all')
    : production ? [...new Set(byUse)].join(',') || 'none'
    : names.filter((name) => !BY_USE_IN_DEVELOPMENT.includes(name) || byUse.includes(name)).join(',');
  const linked = (name) => link === 'all' || link.split(',').includes(name);
  const products = SWIFT_CAPABILITIES.filter(([name]) => name === 'animations' ? PLAYED.some(linked) : linked(name)).map(([, product]) => product);
  return { link, products };
}

/** The system frameworks only a capability's Swift half brings, each with
 * the products that may bring it, and so absent from an executable whose
 * composition links none of them (LLP 1047.001.000 §6, the check's first
 * form). SafariServices belongs to @exact/in-app-browser in ExactAppModules,
 * not a SwiftPM capability product. */
const CAPABILITY_FRAMEWORKS = [['SafariServices', ['@exact/in-app-browser']], ['PhotosUI', ['ExactMediaPicker']], ['AuthenticationServices', ['ExactAuthSession']], ['SwiftUI', ['ExactNumerals', 'ExactTips']], ['TipKit', ['ExactTips']], ['QuickLook', ['ExactShowFile']], ['QuickLookUI', ['ExactShowFile']], ['WidgetKit', ['ExactSnapshot']], ['ActivityKit', ['ExactSnapshot']], ['CallKit', ['ExactCalls']], ['PushKit', ['ExactCalls']]];

export function appleLaunchFrameworks(destination, product) {
  return destination === 'ios' && ['ExactIOS', 'ExactHostIOS'].includes(product) ? ['SafariServices'] : [];
}

/** Every Swift product's link, a development one too, drops the code nothing reaches. Swift Build
 * links a debug product with `-dead_strip`; SwiftPM's native build system, which the Linux cross build
 * uses (toolchain.mjs), does not, and an unreached function then keeps its imports in the executable:
 * Hermes's llvh `disk_space` and `is_local`, whose `statfs` and `fstatfs` the required-reason check
 * refuses (privacy.mjs). A release link already passes it. */
export const appleDeadStrip = ['-Xlinker', '-dead_strip'];

export function appleLaunchLinkArgs(destination, product) {
  // UIKit's -[UIApplication _accessibilityInit] loads this closure at every launch;
  // dyld loads it cheaper (LLP 1047.001.001). Keep the link even with dylib dead stripping.
  return appleLaunchFrameworks(destination, product).flatMap(name => ['-Xlinker', '-needed_framework', '-Xlinker', name]);
}

/** The dylibs an executable's load commands name (`LC_LOAD_DYLIB` and its
 * weak, re-export, lazy and upward forms), every slice of a universal one.
 * Read from the file, since `otool` takes a path ending in `name(member)`
 * for an archive's member. */
export function loadedDylibs(executable) {
  return [...new Set(machoCommands(executable).flatMap(commands => commands.flatMap(({ cmd, bytes }) => {
    if (![0xc, 0x80000018, 0x8000001f, 0x20, 0x80000023].includes(cmd)) return [];
    return [dylibName(executable, bytes)];
  })))];
}

function dylibName(executable, bytes) {
  const at = bytes.length >= 24 ? bytes.readUInt32LE(8) : -1, end = bytes.indexOf(0, at);
  if (at < 24 || at >= bytes.length || end < at) throw new Error(`host/apple: ${basename(executable)} has an invalid dylib load command`);
  return bytes.toString('utf8', at, end);
}

/** Read the baked compatibility records embedded in an Apple executable or its linked ExactCore framework. */
export function embeddedAppleCompat(executable, shared = null) {
  const linked = loadedDylibs(executable).some(name => /@rpath\/ExactCore\.framework\/(?:Versions\/A\/)?ExactCore/.test(name));
  const runtime = shared ?? resolve(dirname(executable), existsSync(resolve(dirname(executable), 'Frameworks')) ? 'Frameworks/ExactCore.framework/ExactCore' : '../Frameworks/ExactCore.framework/ExactCore');
  return scanEmbeddedCompat(readFileSync(linked ? runtime : executable));
}

/** Select receipt metadata only when it agrees with the executable's baked identity. */
export function selectedAppleBuild(executable, receipts, appId) {
  let compat;
  try { ({ compat } = singleEmbeddedCompat(embeddedAppleCompat(executable), appId)); }
  catch { return null; }
  if (!compat) return null;
  const typescript = compatHasTypescript(compat);
  for (const receipt of receipts) {
    if (!receipt || !existsSync(receipt)) continue;
    try {
      const doc = JSON.parse(readFileSync(receipt, 'utf8'));
      const build = doc.build ?? doc;
      const recorded = build.compat ?? build;
      if (recorded.id === compat.id && (!recorded.inputs?.app || recorded.inputs.app === appId)) {
        return { ...build, compat, ...(typescript === undefined ? {} : { typescript }) };
      }
    } catch { /* the embedded record can stand on its own */ }
  }
  return { compat };
}

/** One LC_ID_DYLIB per slice; null means that slice is not a dynamic library. */
export function dylibInstallNames(executable) {
  return machoCommands(executable).map(commands => {
    const ids = commands.filter(({ cmd }) => cmd === 0xd);
    return ids.length === 1 ? dylibName(executable, ids[0].bytes) : null;
  });
}

/** Load commands bounded by their own slice, so build checks need no host's Mach-O tools. */
function machoCommands(executable, bytes = null) {
  if (!bytes) try { bytes = readFileSync(executable); } catch (e) { throw new Error(`host/apple: cannot read ${executable}: ${e.message}`); }
  const invalid = () => { throw new Error(`host/apple: ${basename(executable)} has an invalid 64-bit Mach-O`); };
  const slice = (at, size) => {
    if (!Number.isSafeInteger(at) || !Number.isSafeInteger(size) || at < 0 || size < 32 || at + size > bytes.length) invalid();
    if (bytes.readUInt32LE(at) !== 0xfeedfacf) invalid();
    const count = bytes.readUInt32LE(at + 16), end = at + 32 + bytes.readUInt32LE(at + 20), commands = [];
    if (end > at + size || count > (end - at - 32) / 8) invalid();
    let cursor = at + 32;
    for (let i = 0; i < count; i++) {
      if (cursor + 8 > end) invalid();
      const cmd = bytes.readUInt32LE(cursor), length = bytes.readUInt32LE(cursor + 4);
      if (length < 8 || length % 4 || cursor + length > end) invalid();
      commands.push({ cmd, bytes: bytes.subarray(cursor, cursor + length) });
      cursor += length;
    }
    if (cursor !== end) invalid();
    return commands;
  };
  if (bytes.length < 4) invalid();
  const magic = bytes.readUInt32BE(0);
  if (magic !== 0xcafebabe && magic !== 0xcafebabf) return [slice(0, bytes.length)];
  if (bytes.length < 8) invalid();
  const count = bytes.readUInt32BE(4), width = magic === 0xcafebabf ? 32 : 20;
  if (!count || count > (bytes.length - 8) / width) invalid();
  return Array.from({ length: count }, (_, i) => {
    const at = 8 + i * width;
    const offset = width === 32 ? Number(bytes.readBigUInt64BE(at + 8)) : bytes.readUInt32BE(at + 8);
    const size = width === 32 ? Number(bytes.readBigUInt64BE(at + 16)) : bytes.readUInt32BE(at + 12);
    if (offset < 8 + count * width) invalid();
    return slice(offset, size);
  });
}

/** An executable links no framework that only an unlinked capability
 * brings: the next import of one into the core fails the build by name
 * instead of costing every launch silently. */
export function assertCapabilityFrameworks(executable, products, allowedFrameworks = [], frameworks = CAPABILITY_FRAMEWORKS) {
  const loaded = loadedDylibs(executable);
  const stray = frameworks.filter(([framework, owners]) => !owners.some((owner) => products.includes(owner)) && !allowedFrameworks.includes(framework) && loaded.some((path) => path.includes(`/${framework}.framework/`) && path.endsWith(`/${framework}`)));
  if (stray.length) throw new Error(`host/apple: ${basename(executable)} links ${stray.map(([framework, owners]) => `${framework} (only ${owners.join(' or ')} may)`).join(', ')}, which its composition does not link: an import outside the capability's module brings it to every launch`);
}

/** Whether a build links by its plan (LLP 1047.001 D6): production always;
 * a development build with `--link plan`, so a smoke runs what ships
 * (development otherwise links everything, for the agent's whole vocabulary
 * and plan restarts). */
export function linksByPlan(production, args) {
  return production || (args.includes('--link') && args[args.indexOf('--link') + 1] === 'plan');
}

/** Write the app's `minimumOS` into every slice's `LC_BUILD_VERSION` (its `minos`), after a link for the SDK's floor
 * (`compiledTargets`). Passing it to SwiftPM as a `-platform_version` link flag instead made SwiftPM compile the whole
 * Swift host again for every app whose minimum differed from the previous build's (about 33 s, expo/exact-build#176);
 * the compiles are the floor's either way, and the linker records nothing else from it. */
export function recordMinimumOS(executable, version) {
  const [major, minor = 0, patch = 0] = String(version).split('.').map(Number);
  if (![major, minor, patch].every(n => Number.isInteger(n) && n >= 0 && n < 256) || major > 65535) throw new Error(`host/apple: ${version} is not a minimum OS version`);
  const bytes = readFileSync(executable);
  for (const commands of machoCommands(executable, bytes)) {
    const versions = commands.filter(({ cmd }) => cmd === 0x32);
    if (versions.length !== 1 || versions[0].bytes.length < 24) throw new Error(`host/apple: ${basename(executable)} has no single LC_BUILD_VERSION to record minimumOS ${version} in`);
    versions[0].bytes.writeUInt32LE((major << 16 | minor << 8 | patch) >>> 0, 12);
  }
  writeFileSync(executable, bytes);
}

/** The SDK the linker recorded in an executable (`LC_BUILD_VERSION`) is the
 * one asked for: AppKit draws its design by that number, so a link that
 * records another (as SwiftPM's did, LLP 1069.011 §7) changes every app's
 * look without a word. Compare major.minor in every slice, reading the file
 * directly so the same check runs on Linux and accepts names ending in parentheses. */
export function assertLinkedSdk(executable, expected) {
  const majorMinor = (v) => String(v).split('.').slice(0, 2).map(Number).join('.');
  for (const commands of machoCommands(executable)) {
    const versions = commands.filter(({ cmd }) => cmd === 0x32);
    const command = versions.length === 1 ? versions[0].bytes : null;
    const sdk = command?.length >= 24 ? command.readUInt32LE(16) : null;
    // As vtool prints it: the patch only when it is not 0.
    const recorded = sdk == null ? null : `${sdk >>> 16}.${(sdk >>> 8) & 255}${sdk & 255 ? `.${sdk & 255}` : ''}`;
    if (!recorded || majorMinor(recorded) !== majorMinor(expected)) {
      throw new Error(`host/apple: ${basename(executable)} records SDK ${recorded ?? '(none)'}, not ${expected}: AppKit would draw it in another design`);
    }
  }
}

/** This build's command, to run it again: an `exact new` app's `exact.mjs` verb (EXACT_APP_DIR, which that
 * sets), else this script's. */
export function rebuildArgs(args, dir = process.env.EXACT_APP_DIR) {
  const quote = (a) => /^[\w@%+=:,./-]+$/.test(a) ? a : `'${a.replaceAll("'", "'\\''")}'`;
  if (!dir) return `bun host/apple/build.mjs ${args.map(quote).join(' ')}`;
  const ios = ['--ios', '--device', '--tvos'].some((flag) => args.includes(flag));
  const rest = args.filter((a) => a !== '--ios' && !(a.endsWith('-apple') && !a.startsWith('-')));
  return [`(cd ${quote(dir)} && bun exact.mjs ${ios ? 'ios' : 'mac'}`, ...rest.map(quote)].join(' ') + ')';
}

// Libraries and frameworks Darwin's linker driver and Package.swift's ExactCore
// always link; omitting them avoids redundant linker flags while keeping every
// extra system framework or dynamic library a Rust staticlib requires (#3921).
const BASE_NATIVE_LIBS = new Set(['System', 'c', 'm', 'objc', 'c++']);
const BASE_NATIVE_FRAMEWORKS = new Set(['CoreFoundation', 'Foundation', 'CoreGraphics', 'ImageIO']);
const SAFE_NATIVE_NAME = /^[A-Za-z0-9_.+-]+$/;

function tokenizeNativeStaticLibs(text) {
  const tokens = [];
  let token = '', quote = null, started = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quote) {
      if (ch === '\\' && quote === '"' && i + 1 < text.length) { token += text[++i]; continue; }
      if (ch === quote) { quote = null; continue; }
      token += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch; started = true;
    } else if (/\s/.test(ch)) {
      if (started) { tokens.push(token); token = ''; started = false; }
    } else {
      token += ch; started = true;
    }
  }
  if (started) tokens.push(token);
  return tokens;
}

/** Parse `rustc --print native-static-libs` output into deduplicated Apple linker flags.
 * Only validated system framework and `-l` library flags pass through; baseline
 * Darwin/ExactCore libraries are dropped, and strong references supersede weak ones. */
export function parseNativeStaticLibs(raw) {
  const lines = Array.isArray(raw) ? raw : [raw];
  const entries = [], seen = new Map();
  const record = (kind, name, weak) => {
    if (!name || !SAFE_NATIVE_NAME.test(name)) return;
    if (kind === 'framework' ? BASE_NATIVE_FRAMEWORKS.has(name) : BASE_NATIVE_LIBS.has(name)) return;
    const key = `${kind}:${name}`, existing = seen.get(key);
    if (existing !== undefined) {
      if (!weak) entries[existing].weak = false;
      return;
    }
    seen.set(key, entries.length);
    entries.push({ kind, name, weak });
  };
  for (const line of lines) {
    if (typeof line !== 'string' || !line.trim()) continue;
    const tokens = tokenizeNativeStaticLibs(line);
    for (let i = 0; i < tokens.length; i++) {
      const t = tokens[i];
      if ((t === '-framework' || t === '-weak_framework') && i + 1 < tokens.length) {
        record('framework', tokens[++i], t === '-weak_framework');
      } else if (t === '-l' && i + 1 < tokens.length) {
        record('lib', tokens[++i], false);
      } else if (t === '-weak-l' && i + 1 < tokens.length) {
        record('lib', tokens[++i], true);
      } else if (t.startsWith('-weak-l') && t.length > 7) {
        record('lib', t.slice(7), true);
      } else if (t.startsWith('-l') && t.length > 2) {
        record('lib', t.slice(2), false);
      }
    }
  }
  return entries.flatMap(({ kind, name, weak }) =>
    kind === 'framework' ? [weak ? '-weak_framework' : '-framework', name] : [`${weak ? '-weak-l' : '-l'}${name}`]);
}

/** Fallback extraction from Cargo `build-script-executed` `linked_libs` when rustc did not emit `native-static-libs`. */
export function nativeStaticLibsFromBuilders(builders = []) {
  const tokens = [];
  for (const builder of builders) {
    for (const raw of builder?.libraries ?? []) {
      const entry = String(raw).trim();
      if (!entry) continue;
      const eq = entry.indexOf('=');
      if (eq < 0) { tokens.push(`-l${entry}`); continue; }
      const spec = entry.slice(0, eq), name = entry.slice(eq + 1);
      const [kind, mods = ''] = spec.split(':');
      if (kind === 'framework') tokens.push(mods.includes('+weak') ? '-weak_framework' : '-framework', name);
      else if (kind === 'dylib' || (kind === 'static' && mods.includes('-bundle'))) tokens.push(`-l${name}`);
    }
  }
  return parseNativeStaticLibs(tokens.join(' '));
}

/** Extract `native-static-libs` from Cargo JSON messages (streamed or `--message-format=json`) and optional stderr. */
export function extractNativeStaticLibs(messages = [], stderr = '') {
  const lines = [];
  for (const m of messages) {
    if (m?.reason === 'exact-native-static-libs' && typeof m.libs === 'string') lines.push(m.libs);
    else if (m?.reason === 'compiler-message' && m.message?.level === 'note' && typeof m.message?.message === 'string' && m.message.message.startsWith('native-static-libs:')) {
      lines.push(m.message.message.slice('native-static-libs:'.length));
    }
  }
  if (typeof stderr === 'string' && stderr) {
    for (const raw of stderr.split(/\r?\n/)) {
      const plain = raw.replace(/\x1b\[[0-9;]*m/g, '').trim();
      const match = /^note:\s*native-static-libs:\s*(.*)$/.exec(plain);
      if (match) lines.push(match[1]);
    }
  }
  return { found: lines.length > 0, flags: parseNativeStaticLibs(lines) };
}

export const nativeStaticLibsPath = archive => `${archive}.native-libs.json`;
const archiveDigest = archive => existsSync(archive) ? createHash('sha256').update(readFileSync(archive)).digest('hex') : null;

/** Read cached `native-static-libs` for `archive` when its sidecar matches the archive's SHA-256. */
export function readNativeStaticLibs(archive, sha256 = null) {
  const path = nativeStaticLibsPath(archive);
  if (!existsSync(path)) return null;
  try {
    const doc = JSON.parse(readFileSync(path, 'utf8'));
    if (!Array.isArray(doc?.flags) || typeof doc?.sha256 !== 'string') return null;
    const expected = sha256 ?? archiveDigest(archive);
    return expected && doc.sha256 === expected ? parseNativeStaticLibs(doc.flags.join(' ')) : null;
  } catch { return null; }
}

/** Persist `flags` beside `archive`, keyed by the archive's SHA-256. */
export function writeNativeStaticLibs(archive, sha256, flags) {
  if (!archive || !sha256) return;
  const path = nativeStaticLibsPath(archive), tmp = `${path}.${process.pid}.tmp`;
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(tmp, JSON.stringify({ sha256, flags }) + '\n');
  renameSync(tmp, path);
}

/** Resolve and cache an Apple staticlib archive's native linker flags. */
export function resolveArchiveNativeLibs({ archive, sha256 = null, messages = [], stderr = '', builders = [] }) {
  const digest = sha256 ?? archiveDigest(archive);
  const extracted = extractNativeStaticLibs(messages, stderr);
  if (extracted.found) {
    writeNativeStaticLibs(archive, digest, extracted.flags);
    return extracted.flags;
  }
  const cached = readNativeStaticLibs(archive, digest);
  if (cached !== null) return cached;
  return nativeStaticLibsFromBuilders(builders);
}

/** Run a staticlib Cargo compile and return its cached/extracted Apple native linker flags.
 * Re-links the staticlib once if a cached archive has no diagnostic replay and no matching sidecar. */
export function captureArchiveNativeLibs(archive, runCompile) {
  const parse = result => (result.stdout ?? '').split('\n').filter(Boolean).flatMap(line => {
    try { return [JSON.parse(line)]; } catch { return []; }
  });
  let result = runCompile(), messages = parse(result);
  let extracted = extractNativeStaticLibs(messages, result.stderr ?? '');
  let digest = archiveDigest(archive);
  if (!extracted.found && digest && readNativeStaticLibs(archive, digest) === null && messages.some(m => m.reason === 'compiler-artifact' && m.fresh && m.filenames?.some(f => basename(f) === basename(archive)))) {
    rmSync(archive, { force: true });
    result = runCompile();
    messages = parse(result);
    extracted = extractNativeStaticLibs(messages, result.stderr ?? '');
    digest = archiveDigest(archive);
  }
  if (extracted.found) {
    writeNativeStaticLibs(archive, digest, extracted.flags);
    return extracted.flags;
  }
  return readNativeStaticLibs(archive, digest) ?? nativeStaticLibsFromBuilders(messages.filter(m => m.reason === 'build-script-executed').map(m => ({ libraries: m.linked_libs })));
}

/** Drop a package library's own link name (`appleLinkArgs` supplies its framework separately) and
 * clang's compiler runtime (`clang_rt.*`): a `cc` build script names it for the C compiler's own
 * link, it lives in clang's resource directory, which is not on the linker's search path, and the
 * Swift driver already links the runtime the target needs. */
export function filterAppleRustLinkFlags(flags = [], library = null) {
  const skip = library?.link ?? null;
  const keep = (name) => name !== skip && !name.startsWith('clang_rt.');
  const out = [];
  for (let i = 0; i < flags.length; i++) {
    const flag = flags[i];
    if ((flag === '-framework' || flag === '-weak_framework') && i + 1 < flags.length) {
      const name = flags[++i];
      if (name !== skip) out.push(flag, name);
    } else if (flag.startsWith('-weak-l')) {
      if (keep(flag.slice(7))) out.push(flag);
    } else if (flag.startsWith('-l')) {
      if (keep(flag.slice(2))) out.push(flag);
    }
  }
  return out;
}

/** Linker arguments for `swift build` / `swiftc` from an Apple staticlib's native requirements. */
export function appleRustLinkArgs(flags = [], library = null) {
  return filterAppleRustLinkFlags(flags, library).flatMap(flag => ['-Xlinker', flag]);
}

/** `OTHER_LDFLAGS` override for `xcodebuild build-for-testing` when a Rust staticlib needs extra Apple libraries. */
export function appleXcodeLinkSetting(flags = [], library = null) {
  const filtered = filterAppleRustLinkFlags(flags, library);
  return filtered.length ? [`OTHER_LDFLAGS=$(inherited) ${filtered.join(' ')}`] : [];
}
