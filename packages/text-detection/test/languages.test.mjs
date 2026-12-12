import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

// LLP 1133.027 D6: an explicit BCP 47 script is preserved when matching against Vision's
// supported recognition languages, so `ms-zsm-Arab` never truncates to Latin `ms-MY`.
test.skipIf(process.platform !== 'darwin')('Apple text detection preserves explicit script during language matching', () => {
  const root = resolve(import.meta.dir, '../../..');
  mkdirSync(join(root, 'target'), { recursive: true });
  const out = mkdtempSync(join(root, 'target/text-detection-languages-'));
  const run = (command, args) => {
    const result = spawnSync(command, args, { cwd: root, encoding: 'utf8', timeout: 120_000 });
    assert.equal(result.status, 0, `${command}: ${result.error ?? result.signal ?? ''}\n${result.stdout}\n${result.stderr}`);
    return result.stdout;
  };
  try {
    run('xcrun', ['swiftc', '-parse-as-library', '-emit-library', '-static', '-module-name', 'ExactPackage',
      '-emit-module', '-emit-module-path', join(out, 'ExactPackage.swiftmodule'),
      'host/apple/modules/ExactPackage.swift', '-o', join(out, 'libExactPackage.a')]);
    writeFileSync(join(out, 'Main.swift'), [
      'import ExactPackage',
      'import Foundation',
      '',
      '@main',
      'struct TextDetectionLanguageTests {',
      '    static func main() {',
      '        var failures: [String] = []',
      '        func check(_ name: String, _ ok: Bool, _ got: Any = "") {',
      '            if !ok { failures.append("\\(name): got \\(got)") }',
      '        }',
      '        // Against Vision on this Mac, ms-MY is Latin; Arabic-script Malay must be refused.',
      '        for tag in ["ms-zsm-Arab", "ms-Arab", "en-Cyrl", "ru-Latn", "zh-Latn"] {',
      '            let m = TextDetectionModule.match(tag)',
      '            check("\\(tag) refused by match", m == nil, m as Any)',
      '            let a = TextDetectionModule.availability([tag])',
      '            check("\\(tag) unavailable/unsupported-options",',
      '                  (a["availability"] as? String) == "unavailable" && (a["reason"] as? String) == "unsupported-options", a)',
      '        }',
      '        // Same-script requests, private-use subtags, and Chinese region defaults still match.',
      '        for (tag, prefix) in [("ms-zsm-Latn", "ms-"), ("ms-MY", "ms-"), ("en-Latn", "en-"), ("en-x-Arab", "en-"), ("zh-TW", "zh-Hant"), ("zh-CN", "zh-Hans"), ("zh", "zh-Hans")] {',
      '            let m = TextDetectionModule.match(tag)',
      '            check("\\(tag) matches \\(prefix)", m?.hasPrefix(prefix) == true, m as Any)',
      '        }',
      '        // Synthetic supported table without zh-Hant and with sr-Latn only.',
      '        let table = ["en-US", "ms-MY", "zh-Hans", "sr-Latn"]',
      '        check("table sr-Latn-RS", TextDetectionModule.match("sr-Latn-RS", supported: table) == "sr-Latn")',
      '        check("table sr-Cyrl refused", TextDetectionModule.match("sr-Cyrl", supported: table) == nil)',
      '        check("table zh-Hant refused without Hant model", TextDetectionModule.match("zh-Hant", supported: table) == nil)',
      '        check("table ms-zsm-Arab refused", TextDetectionModule.match("ms-zsm-Arab", supported: table) == nil)',
      '        check("table ms-zsm-Latn matches ms-MY", TextDetectionModule.match("ms-zsm-Latn", supported: table) == "ms-MY")',
      '        // detectText refuses ms-zsm-Arab with NotSupportedError before reading any file.',
      '        let ctx = ExactPackageContext(agent: true, session: "td", changed: { _ in }, log: { _ in }, now: { 0 })',
      '        let mod = TextDetectionModule(context: ctx)',
      '        var reply: [String: Any] = [:]',
      '        mod.later("detectText", ["image": "app:/tmp/missing.jpg", "languages": ["ms-zsm-Arab"]], preferred: nil) { reply = $0 }',
      '        check("detectText ms-zsm-Arab NotSupportedError", (reply["error"] as? String) == "NotSupportedError", reply)',
      '        for f in failures { print("FAIL: \\(f)") }',
      '        print("text-detection languages: \\(failures.count) failures")',
      '        exit(failures.isEmpty ? 0 : 1)',
      '    }',
      '}',
      '',
    ].join('\n'));
    const apple = resolve(import.meta.dir, '../apple');
    run('xcrun', ['swiftc', '-parse-as-library', '-I', out, '-L', out, '-lExactPackage',
      join(apple, 'TextDetection.swift'), join(out, 'Main.swift'), '-o', join(out, 'languages')]);
    run(join(out, 'languages'), []);
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
}, 240_000);
