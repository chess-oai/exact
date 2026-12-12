// Group-scoped HTTPS Maven repositories for Android builds (LLP 1133.001 D9, LLP 1030.003 D8, #2720).
// Enforces the same invariants as `host/android/settings.gradle.kts`: HTTPS only without credentials,
// query, or fragment; exact groups or `.*` subgroup prefixes with at least two dot-separated segments;
// bidirectional reserved-group denylist; no overlapping groups across distinct repository URLs; and
// non-empty merged `maven` coordinates.

import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { checkoutGit } from './paths.mjs';

export const APP_ANDROID_LOCK_COMMAND = 'bun exact.mjs android --write-locks';

// Every checkout file that declares Android Gradle/Maven dependencies or selects which dependencies an APK links:
// Gradle build, settings, version catalog, and properties files under host/android/; bundled package Android manifests
// (`packages/**/android/exact.json`); and Exact's Android packager and dependency-selection scripts.
const ANDROID_DEPENDENCY_PATH = /^(?:host\/android\/(?:.*\/)?(?:[^/]+\.(?:gradle(?:\.kts)?|toml)|gradle(?:-wrapper)?\.properties)|packages\/.+\/android\/exact\.json|scripts\/(?:agent-android|android-manifest|android-maven)\.mjs)$/;
const COMMIT_SHA = /^[0-9a-f]{40}$/;

export const isAndroidDependencyPath = path => typeof path === 'string' && ANDROID_DEPENDENCY_PATH.test(path);

export function androidDependencyNotice(dir, checkout, previous, current) {
  const validPrevious = typeof previous === 'string' && COMMIT_SHA.test(previous);
  const validCurrent = typeof current === 'string' && COMMIT_SHA.test(current);
  if ((validPrevious && previous === current) || !existsSync(resolve(dir, 'gradle.lockfile'))) return null;
  let manifest;
  try { manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8')); }
  catch { return null; } // An unreadable manifest cannot establish Android eligibility.
  if (!manifest?.host || typeof manifest.host !== 'object' || !Object.hasOwn(manifest.host, 'android')) return null;

  let changed = null;
  if (validPrevious && validCurrent) {
    // Plumbing `diff-tree` compares commit trees by OID without pathspecs or porcelain diff drivers,
    // and `--git-dir=.git` keeps an SDK copy without `.git` from silently reading an enclosing repo.
    const diff = checkoutGit(
      checkout,
      ['--git-dir=.git', '--no-replace-objects', 'diff-tree', '-r', '--no-renames', '--name-only', '-z', `${previous}^{commit}`, `${current}^{commit}`],
      { timeout: 5_000, maxBuffer: 64 << 20, extraEnv: { GIT_NO_LAZY_FETCH: '1' } },
    );
    if (diff.status === 0) changed = diff.stdout.split('\0').some(isAndroidDependencyPath);
  }
  if (changed === false) return null;
  const reason = changed === true ? "Exact's Android dependency files changed" : 'Exact could not compare Android dependency files with the previous checkout';
  return `${reason}, so run \`${APP_ANDROID_LOCK_COMMAND}\` to refresh the app's Gradle lock.`;
}

/** Platform and host Maven groups that custom repositories can never match or cover as a super-prefix. */
export const RESERVED_MAVEN_GROUPS = [
  'dev.exact',
  'androidx',
  'com.android',
  'com.google.android',
  'org.jetbrains.kotlin',
  'org.jetbrains.kotlinx',
  'junit',
  'org.robolectric',
];

const GROUP_PATTERN = /^[A-Za-z0-9_]+(?:\.[A-Za-z0-9_-]+)+(?:\.\*)?$/;

function parseGroup(spec) {
  const wildcard = spec.endsWith('.*');
  return { raw: spec, prefix: wildcard ? spec.slice(0, -2) : spec, wildcard };
}

function groupsOverlap(a, b) {
  if (a.prefix === b.prefix) return true;
  if (a.wildcard && b.prefix.startsWith(`${a.prefix}.`)) return true;
  if (b.wildcard && a.prefix.startsWith(`${b.prefix}.`)) return true;
  return false;
}

function reservedConflict(parsed) {
  return RESERVED_MAVEN_GROUPS.find(r => groupsOverlap(parsed, { prefix: r, wildcard: true })) ?? null;
}

/** Validate and canonicalize a custom Maven repository URL (HTTPS only, no credentials/query/fragment). */
export function normalizeMavenRepoUrl(raw) {
  if (typeof raw !== 'string' || !raw.length || /[\x00-\x20\x7f]/.test(raw) || raw.includes('?') || raw.includes('#')) {
    return null;
  }
  let url;
  try { url = new URL(raw); } catch { return null; }
  if (url.protocol !== 'https:' || !url.hostname || url.username || url.password || url.search || url.hash) return null;
  // Reject empty `@` userinfo that URL() normalizes away (`https://@host/path`).
  const afterScheme = raw.slice('https://'.length), authority = afterScheme.split('/')[0];
  if (authority.includes('@')) return null;
  const path = url.pathname.replace(/\/+$/, '');
  return `${url.origin}${path}`;
}

/** Validate one `mavenRepositories` declaration array (`app.json` or package `exact.json`). */
export function mavenRepositoryProblems(list, source = 'app.json host.android.mavenRepositories') {
  if (list === undefined) return [];
  if (!Array.isArray(list)) return [`${source}: expected an array of { url, groups } entries`];
  const problems = [];
  const seen = [];
  for (let i = 0; i < list.length; i++) {
    const entry = list[i], at = `${source}[${i}]`;
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
      problems.push(`${at}: expected an object with url and groups`);
      continue;
    }
    const keys = Object.keys(entry).sort().join();
    if (keys !== 'groups,url' || !Object.hasOwn(entry, 'url') || !Object.hasOwn(entry, 'groups')) {
      problems.push(`${at}: each entry must have only url and groups`);
      continue;
    }
    const canonical = normalizeMavenRepoUrl(entry.url);
    if (!canonical) {
      problems.push(`${at}.url: ${JSON.stringify(entry.url)} must be an https:// URL without embedded credentials, query, fragment or whitespace`);
    }
    if (!Array.isArray(entry.groups) || !entry.groups.length) {
      problems.push(`${at}.groups: expected a non-empty array of Maven group patterns (exact group like "com.example.sdk" or subgroup prefix like "com.example.*")`);
      continue;
    }
    for (const raw of entry.groups) {
      if (typeof raw !== 'string' || !GROUP_PATTERN.test(raw)) {
        problems.push(`${at}.groups: ${JSON.stringify(raw)} must be an exact Maven group ("com.example.sdk") or subgroup prefix with at least two dot-separated segments ("com.example.*")`);
        continue;
      }
      const parsed = parseGroup(raw);
      const reserved = reservedConflict(parsed);
      if (reserved) {
        problems.push(`${at}.groups: ${JSON.stringify(raw)} overlaps reserved platform/host group "${reserved}"`);
        continue;
      }
      if (canonical) {
        for (const prev of seen) {
          if (prev.url !== canonical && groupsOverlap(prev.parsed, parsed)) {
            problems.push(`${at}.groups: ${JSON.stringify(raw)} (${canonical}) overlaps ${JSON.stringify(prev.parsed.raw)} (${prev.url})`);
          }
        }
        seen.push({ url: canonical, parsed });
      }
    }
  }
  return problems;
}

/** Deterministic metadata form for `androidHostMetadata`. */
export function normalizeMavenRepositories(list = []) {
  const byUrl = new Map();
  for (const entry of list ?? []) {
    const url = normalizeMavenRepoUrl(entry?.url);
    if (!url || !Array.isArray(entry.groups)) continue;
    const set = byUrl.get(url) ?? new Set();
    for (const g of entry.groups) if (typeof g === 'string') set.add(g);
    byUrl.set(url, set);
  }
  return [...byUrl.entries()]
    .map(([url, groups]) => ({ url, groups: [...groups].sort() }))
    .sort((a, b) => a.url.localeCompare(b.url));
}

/** Combine, validate, and check cross-source overlaps for app and bound package `mavenRepositories`. */
export function mavenRepositories(app, bound, maven = []) {
  const declarations = [
    { source: `${resolve(app.dir, 'app.json')} host.android.mavenRepositories`, values: app.manifest?.host?.android?.mavenRepositories },
    ...bound.map(b => ({ source: `${b.mavenSource} mavenRepositories`, values: b.mavenRepositories })),
  ];
  const merged = new Map();
  const claims = [];
  for (const { source, values } of declarations) {
    if (values === undefined || (Array.isArray(values) && !values.length)) continue;
    const problems = mavenRepositoryProblems(values, source);
    if (problems.length) throw new Error(problems.join('\n'));
    for (const entry of values) {
      const url = normalizeMavenRepoUrl(entry.url);
      const set = merged.get(url) ?? new Set();
      for (const raw of entry.groups) {
        const parsed = parseGroup(raw);
        for (const prev of claims) {
          if (prev.url !== url && groupsOverlap(prev.parsed, parsed)) {
            throw new Error(`Maven repository group overlap: ${prev.source} maps ${JSON.stringify(prev.parsed.raw)} to ${prev.url}; ${source} maps ${JSON.stringify(raw)} to ${url}.`);
          }
        }
        claims.push({ url, parsed, source });
        set.add(raw);
      }
      merged.set(url, set);
    }
  }
  const repos = [...merged.entries()]
    .map(([url, groups]) => ({ url, groups: [...groups].sort() }))
    .sort((a, b) => a.url.localeCompare(b.url));
  if (repos.length && !maven.length) {
    throw new Error('mavenRepositories requires at least one pinned coordinate in host.android.maven or a bound package maven array');
  }
  return repos;
}

/** Human-readable provenance summary printed when `--write-locks` resolves non-default repositories. */
export function mavenRepositoryProvenance(repos) {
  if (!repos.length) return '';
  return `Resolving Android Maven libraries with custom repositories (pinned by gradle.lockfile and gradle-verification.xml):\n${repos.map(r => `  - ${r.url} (groups: ${r.groups.join(', ')})`).join('\n')}`;
}
