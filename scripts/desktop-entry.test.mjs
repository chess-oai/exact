// The Linux desktop entry (LLP 1133.023 D17): the manifest's shortcuts as Actions, Exec quoted as the
// Desktop Entry Specification says, and checked by desktop-file-validate where it is installed.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { desktopEntry, execArgument } from './desktop-entry.mjs';

const shelf = { id: 'com.exact.shelf', displayName: 'Shelf', manifest: { shortcuts: [{ name: 'Add Book', url: '/add' }, { name: 'Add Book', url: '/add?from=menu&x=1' }] } };

test('each shortcut is an action running the app with its location', () => {
  const entry = desktopEntry(shelf, '/opt/shelf/shelf');
  expect(entry).toBe([
    '[Desktop Entry]', 'Type=Application', 'Name=Shelf', 'Exec=/opt/shelf/shelf', 'Terminal=false', 'StartupNotify=true', 'StartupWMClass=com.exact.shelf', 'Actions=add-book;add-book-2;',
    '', '[Desktop Action add-book]', 'Name=Add Book', 'Exec=/opt/shelf/shelf /add',
    '', '[Desktop Action add-book-2]', 'Name=Add Book', 'Exec=/opt/shelf/shelf "/add?from=menu&x=1"', ''].join('\n'));
});

test('an argument with a reserved character is quoted, `%` doubled, and the line escaped as a string', () => {
  expect(execArgument('/a/b')).toBe('/a/b');
  expect(execArgument('/My Apps/shelf')).toBe('"/My Apps/shelf"');
  expect(execArgument('/x?p=50%')).toBe('"/x?p=50%%"');
  expect(execArgument('/a"$`\\b')).toBe('"/a\\"\\$\\`\\\\b"');
  // A literal backslash in a quoted argument is four in the file (the spec's "The Exec key").
  expect(desktopEntry({ id: 'x', displayName: 'X', manifest: {} }, '/a b\\c')).toContain('Exec="/a b\\\\\\\\c"\n');
});

test('the working directory is the app\'s, where the host finds its assets', () => {
  const entry = desktopEntry({ id: 'x', displayName: 'X', dir: '/src/my app', manifest: { shortcuts: [{ name: 'Add', url: '/add' }] } }, '/x');
  // A string key, so not quoted as an Exec argument is (the spec's "Recognized desktop entry keys").
  expect(entry.split('\n\n')[0]).toContain('\nPath=/src/my app\n');
  expect(entry.match(/^Path=/gm)).toHaveLength(1);
  // Trailing spaces are escaped with `\s` so parsers like KDE's KConfigIni do not trim them.
  const trailing = desktopEntry({ id: 'x', displayName: 'X', dir: '/src/my app ', manifest: {} }, '/x');
  expect(trailing).toContain('\nPath=/src/my app\\s\n');
});

test('no shortcuts, no Actions key', () => {
  expect(desktopEntry({ id: 'x', displayName: 'X', manifest: {} }, '/x')).not.toContain('Actions=');
});

test('file_handlers add %U to the main Exec line and emit unique MimeType entries', () => {
  const reader = {
    id: 'com.exact.markdown',
    displayName: 'Markdown',
    manifest: {
      file_handlers: [
        { action: '/', accept: { 'text/markdown': ['.md'], 'text/plain': ['.txt'] } },
        { action: '/dir', accept: { 'text/markdown': ['.markdown'], 'inode/directory': [] } },
      ],
      shortcuts: [{ name: 'New Note', url: '/new' }],
    },
  };
  const entry = desktopEntry(reader, '/opt/my apps/markdown');
  expect(entry).toBe([
    '[Desktop Entry]',
    'Type=Application',
    'Name=Markdown',
    'Exec="/opt/my apps/markdown" %U',
    'Terminal=false',
    'StartupNotify=true',
    'StartupWMClass=com.exact.markdown',
    'MimeType=text/markdown;text/plain;inode/directory;',
    'Actions=new-note;',
    '',
    '[Desktop Action new-note]',
    'Name=New Note',
    'Exec="/opt/my apps/markdown" /new',
    '',
  ].join('\n'));
  // Empty file_handlers or handlers with empty accept omit %U and MimeType.
  for (const file_handlers of [[], [{ action: '/', accept: {} }]]) {
    const plain = desktopEntry({ id: 'x', displayName: 'X', manifest: { file_handlers } }, '/x');
    expect(plain).toContain('\nExec=/x\n');
    expect(plain).not.toContain('MimeType=');
  }
});

test('desktop-file-validate accepts it, where installed', () => {
  if (spawnSync('desktop-file-validate', ['--help']).error) return;
  const dir = mkdtempSync(resolve(tmpdir(), 'desktop-entry-')), file = resolve(dir, 'com.exact.shelf.desktop');
  writeFileSync(file, desktopEntry({ ...shelf, dir: '/opt/shelf' }, '/opt/shelf/shelf'));
  const r = spawnSync('desktop-file-validate', [file], { encoding: 'utf8' });
  expect(r.stdout + r.stderr).toBe('');
  expect(r.status).toBe(0);

  const readerFile = resolve(dir, 'com.exact.reader.desktop');
  writeFileSync(readerFile, desktopEntry({
    id: 'com.exact.reader',
    displayName: 'Reader',
    dir: '/opt/reader',
    manifest: { file_handlers: [{ action: '/', accept: { 'text/markdown': ['.md'], 'inode/directory': [] } }] },
  }, '/opt/reader/reader'));
  const r2 = spawnSync('desktop-file-validate', [readerFile], { encoding: 'utf8' });
  expect(r2.stdout + r2.stderr).toBe('');
  expect(r2.status).toBe(0);
});

test('host.linux.window accepts size bounds and keepRunning, and refuses invalid types (#2660)', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-linux-window-'));
  const read = window => {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Tray', app: { id: 'test.tray', name: 'Tray' }, host: { linux: { window } } }));
    return readManifest(dir, 'fixture');
  };
  expect(() => read({ width: 960, height: 640, minWidth: 400, minHeight: 300, keepRunning: true })).not.toThrow();
  expect(() => read({ keepRunning: 'yes' })).toThrow(/host\.linux\.window\.keepRunning/);
  expect(() => read({ width: 0 })).toThrow(/host\.linux\.window\.width/);
});
