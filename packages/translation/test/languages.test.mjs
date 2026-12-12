import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

// D7: a tag that is not structurally valid BCP 47 is refused, as the web's Translator and LanguageDetector refuse it
// with a RangeError, so `zh_tw` is no tag on Apple either (Android: TranslationTest.canonicalisesAsBcp47).
test.skipIf(process.platform !== 'darwin')('Apple canonicalises a tag as BCP 47 and refuses an underscored one', () => {
  const root = resolve(import.meta.dir, '../../..');
  mkdirSync(join(root, 'target'), { recursive: true });
  const out = mkdtempSync(join(root, 'target/translation-languages-'));
  const run = (command, args) => {
    const result = spawnSync(command, args, { cwd: root, encoding: 'utf8', timeout: 120_000 });
    assert.equal(result.status, 0, `${command}: ${result.error ?? result.signal ?? ''}\n${result.stdout}\n${result.stderr}`);
    return result.stdout;
  };
  try {
    writeFileSync(join(out, 'main.swift'), [
      'import Foundation',
      'for tag in ["zh-tw", "SR-latn-rs", "zh_tw", "en_US", "sr-Latn_RS", "en--US", "", "en-a", "en-u", "en-x", "en-a-b", "en-a-bc", "en-a-bc-a-de", "en-u-ca-buddhist", "en-x-a", "en-001", "en-1996", "en-US-valencia-valencia"] {',
      '    let canonical = Languages.canonical(tag) ?? "nil"',
      '    print(tag + "=" + canonical)',
      '}',
      'for sample in ["・", "゠", "ー", "ｰ", "", "あ", "ア", "明日です", "안녕", "明日"] {',
      '    print("ruled:" + sample + "=" + (Languages.ruled(sample) ?? "und"))',
      '}',
      'for (name, hyps) in [("ja04-und06", ["ja": 0.4, "und": 0.6]), ("ja07-und03", ["ja": 0.7, "und": 0.3]), ("zero", ["ja": 0.0, "und": 0.0])] {',
      '    let rows = Languages.results(hyps).map { "\\($0["detectedLanguage"]!):\\($0["confidence"]!)" }.joined(separator: ",")',
      '    print("results:" + name + "=" + rows)',
      '}',
      '',
    ].join('\n'));
    run('xcrun', ['swiftc', resolve(import.meta.dir, '../apple/Languages.swift'), join(out, 'main.swift'), '-o', join(out, 'languages')]);
    assert.equal(run(join(out, 'languages'), []), [
      'zh-tw=zh-TW', 'SR-latn-rs=sr-Latn-RS', 'zh_tw=nil', 'en_US=nil', 'sr-Latn_RS=nil', 'en--US=nil', '=nil',
      'en-a=nil', 'en-u=nil', 'en-x=nil', 'en-a-b=nil', 'en-a-bc=en-a-bc', 'en-a-bc-a-de=nil',
      'en-u-ca-buddhist=en-u-ca-buddhist', 'en-x-a=en-x-a', 'en-001=en-001', 'en-1996=en-1996', 'en-US-valencia-valencia=nil',
      'ruled:・=und', 'ruled:゠=und', 'ruled:ー=und', 'ruled:ｰ=und', 'ruled:=und',
      'ruled:あ=ja', 'ruled:ア=ja', 'ruled:明日です=ja', 'ruled:안녕=ko', 'ruled:明日=zh',
      'results:ja04-und06=und:0.6',
      'results:ja07-und03=ja:0.7,und:0.3',
      'results:zero=und:0.0',
      '',
    ].join('\n'));
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
}, 240_000);
