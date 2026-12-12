import { test, expect } from 'bun:test';
import { createHash } from 'node:crypto';
import { closeSync, cpSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { deflateSync } from 'node:zlib';
import { assetCatalog, assetCatalogInfo, catalogRecords, compileCatalogCommand } from './car.mjs';
import { appleCommand } from './toolchain.mjs';
import { appIcon, iconFiles, plistFile } from './assets.mjs';
import { useXcode } from './devices.mjs';
import { encodePng } from '../../scripts/png.mjs';
import { pngPixels, pngBytes } from './image.mjs';

function fixture(run) {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-catalog-'));
  const catalog = resolve(root, 'Colors.xcassets'), bundle = resolve(root, 'Colors.bundle');
  mkdirSync(catalog); mkdirSync(bundle);
  const color = (rgba, dark = false) => ({ idiom: 'universal', ...(dark ? { appearances: [{ appearance: 'luminosity', value: 'dark' }] } : {}), color: {
    'color-space': 'srgb', components: Object.fromEntries(['red', 'green', 'blue', 'alpha'].map((name, i) => [name, rgba[i].toFixed(6)])),
  } });
  const put = (name, colors) => {
    const dir = resolve(catalog, `${name}.colorset`); mkdirSync(dir, { recursive: true });
    writeFileSync(resolve(dir, 'Contents.json'), JSON.stringify({ info: { version: 1, author: 'exact' }, colors }));
  };
  put('Demo', [color([0.1, 0.2, 0.3, 1]), color([0.6, 0.7, 0.8, 1], true)]);
  put('Other', [color([0.9, 0.2, 0.3, 1])]);
  put('AccentColor', [color([0, 0.5, 1, 0.75])]);
  const picture = resolve(catalog, 'Picture.imageset'); mkdirSync(picture);
  const images = [1, 2, 3].map(scale => {
    const filename = `picture@${scale}x.png`, width = scale * 2, data = Buffer.alloc(width * width * 4);
    for (let y = 0; y < width; y++) for (let x = 0; x < width; x++) data.set([[255,0,0,255], [0,255,0,128], [0,0,255,255], [255,255,255,0]][Math.floor(y / scale) * 2 + Math.floor(x / scale)], (y * width + x) * 4);
    writeFileSync(resolve(picture, filename), encodePng({ width, height: width, data }));
    return { idiom: 'universal', filename, scale: `${scale}x` };
  });
  writeFileSync(resolve(picture, 'Contents.json'), JSON.stringify({ images, info: { version: 1, author: 'exact' } }));
  const p3 = resolve(catalog, 'P3Picture.imageset'); mkdirSync(p3);
  const profile = pngPixels(readFileSync(new URL('../../apps/ui-gallery/assets/icon.png', import.meta.url))).profile;
  writeFileSync(resolve(p3, 'p3.png'), pngBytes({ width: 1, height: 1, data: Buffer.from([255, 0, 0, 255]), space: 3, profile }));
  writeFileSync(resolve(p3, 'Contents.json'), JSON.stringify({ images: [{ idiom: 'universal', filename: 'p3.png', scale: '1x' }], info: { version: 1, author: 'exact' } }));
  const args = [catalog, '--platform', 'iphonesimulator', '--compile', bundle, '--minimum-deployment-target', '17.0', '--accent-color', 'AccentColor', '--output-partial-info-plist', resolve(root, 'partial.plist')];
  writeFileSync(resolve(bundle, 'Info.plist'), plistFile({ CFBundleIdentifier: 'com.exact.catalog-tests', CFBundleName: 'Colors', CFBundlePackageType: 'BNDL', CFBundleVersion: '1' }));
  try { run({ root, catalog, bundle, args, color, put }); }
  finally { rmSync(root, { recursive: true, force: true }); }
}

test('catalog compilation preserves named color variants and produces deterministic bytes, refusing bad input before replacement', () => fixture(({ root, catalog, bundle, args, color, put }) => {
  const result = compileCatalogCommand(args);
  expect(result.keys).toEqual({ NSAccentColorName: 'AccentColor' });
  expect(result.records).toHaveLength(8);
  const before = readFileSync(resolve(bundle, 'Assets.car'));
  expect(assetCatalogInfo(before).filter(row => row.AssetType === 'Image')).toHaveLength(4);
  const inspected = spawnSync(...appleCommand('xcrun', ['assetutil', '--info', resolve(bundle, 'Assets.car')], { encoding: 'utf8' }, 'linux'));
  expect(inspected.status, inspected.stderr).toBe(0); expect(JSON.parse(inspected.stdout)).toEqual(assetCatalogInfo(before));
  const broken = Buffer.from(before); broken.writeUInt32BE(0xffffffff, 16);
  expect(() => assetCatalogInfo(broken)).toThrow('malformed');
  const mlecAt = before.indexOf('MLEC');
  const badMlec = Buffer.from(before); badMlec[mlecAt] = 0x58;
  expect(() => assetCatalogInfo(badMlec)).toThrow('malformed');
  const shortMlec = Buffer.from(before); shortMlec.writeUInt32LE(0xffffffff, mlecAt + 12);
  expect(() => assetCatalogInfo(shortMlec)).toThrow('malformed');
  compileCatalogCommand(args); expect(readFileSync(resolve(bundle, 'Assets.car'))).toEqual(before);
  expect(readFileSync(resolve(root, 'partial.plist'), 'utf8')).toContain('<key>NSAccentColorName</key>');
  expect(() => catalogRecords([catalog, catalog])).toThrow('duplicate named asset');
  put('Demo', [color([0.1, 0.2, 0.3, 2])]);
  expect(() => compileCatalogCommand(args)).toThrow('invalid color component');
  expect(readFileSync(resolve(bundle, 'Assets.car'))).toEqual(before);
}));

test.skipIf(process.platform !== 'darwin')('Apple reads the compiled color names, appearances, spaces and component values', () => fixture(({ catalog, bundle, args, color, put }) => {
  const p3 = color([0.1, 0.2, 0.3, 0.8]); p3.color['color-space'] = 'display-p3'; put('P3', [p3]);
  put('Gray', [{ idiom: 'universal', color: { 'color-space': 'gray-gamma-22', components: { white: '0.5', alpha: '0.8' } } }]);
  compileCatalogCommand(args);
  const result = spawnSync('xcrun', ['assetutil', '--info', resolve(bundle, 'Assets.car')], { encoding: 'utf8' });
  expect(result.status).toBe(0);
  const info = JSON.parse(result.stdout), colors = info.filter(row => row.AssetType === 'Color');
  expect(info[0].Appearances).toEqual({ UIAppearanceAny: 0, UIAppearanceDark: 1 });
  expect(colors.map(row => row.Name).sort()).toEqual(['AccentColor', 'Demo', 'Demo', 'Gray', 'Other', 'P3']);
  expect(colors.find(row => row.Name === 'Demo' && row.Appearance === 'UIAppearanceDark')['Color components']).toEqual([0.6, 0.7, 0.8, 1]);
  expect(colors.every(row => row.Idiom === 'universal')).toBe(true);
  expect(colors.find(row => row.Name === 'Other').Colorspace).toBe('srgb');
  expect(colors.find(row => row.Name === 'P3').Colorspace).toBe('p3');
  expect(colors.find(row => row.Name === 'Gray')['Color components']).toEqual([0.5, 0.8]);
  expect(catalogRecords([catalog]).find(row => row.name === 'P3').space).toBe(3);
  expect(info.find(row => row.Name === 'P3Picture').Colorspace).toBe('p3');
  const images = info.filter(row => row.AssetType === 'Image' && row.Name === 'Picture');
  expect(images.map(row => row.Scale).sort()).toEqual([1, 2, 3]);
  expect(images.every(row => row.Name === 'Picture' && row.PixelWidth === row.Scale * 2 && row.PixelHeight === row.Scale * 2)).toBe(true);
}));

test.skipIf(process.platform !== 'darwin' || !process.env.EXACT_CAR_SIM)('UIKit resolves colors and image scales with the portable and Apple catalog compilers', () => fixture(({ root, bundle, args }) => {
  compileCatalogCommand(args);
  const source = resolve(root, 'Check.swift'), executable = resolve(root, 'Check');
  writeFileSync(source, `import UIKit
import Foundation
let bundle = Bundle(url: URL(fileURLWithPath: CommandLine.arguments[1]))!
let cases: [(String, UIUserInterfaceStyle, [CGFloat])] = [
    ("Demo", .light, [0.1,0.2,0.3,1]), ("Demo", .dark, [0.6,0.7,0.8,1]),
    ("Other", .light, [0.9,0.2,0.3,1]), ("Other", .dark, [0.9,0.2,0.3,1]),
    ("AccentColor", .light, [0,0.5,1,0.75]), ("AccentColor", .dark, [0,0.5,1,0.75])]
for (name, style, expected) in cases {
    guard let asset = UIColor(named: name, in: bundle, compatibleWith: nil) else { print("missing \\(name)"); exit(2) }
    let color = asset.resolvedColor(with: UITraitCollection(userInterfaceStyle: style))
    var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
    guard color.getRed(&r, green: &g, blue: &b, alpha: &a), zip([r,g,b,a],expected).allSatisfy({ abs($0.0-$0.1)<0.0001 }) else { print("wrong color \\(name): \\([r,g,b,a])"); exit(3) }
}
print("UIKit catalog variants passed")
for scale in [1.0, 2.0, 3.0] {
    guard let image = UIImage(named: "Picture", in: bundle, compatibleWith: UITraitCollection(displayScale: scale)), let cg = image.cgImage else { print("missing picture"); exit(4) }
    guard image.scale == scale && image.size == CGSize(width: 2, height: 2) && cg.width == Int(scale * 2) && cg.height == Int(scale * 2) else { print("wrong image dimensions: requested \\(scale), got \\(image.scale) \\(image.size), pixels \\(cg.width)x\\(cg.height)"); exit(5) }
    var data = [UInt8](repeating: 0, count: cg.width * cg.height * 4)
    let ok = data.withUnsafeMutableBytes { bytes -> Bool in
        guard let context = CGContext(data: bytes.baseAddress, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: cg.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        context.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height)); return true
    }
    guard ok else { exit(6) }
    let expected: [[UInt8]] = [[255,0,0,255], [0,128,0,128], [0,0,255,255], [0,0,0,0]]
    for y in 0..<cg.height { for x in 0..<cg.width {
        let offset = (y * cg.width + x) * 4, quadrant = (y / Int(scale)) * 2 + (x / Int(scale))
        guard Array(data[offset..<offset+4]) == expected[quadrant] else { print("wrong image pixels"); exit(7) }
    } }
}
print("UIKit image scales and pixels passed")
guard let p3 = UIImage(named: "P3Picture", in: bundle, compatibleWith: nil)?.cgImage else { print("missing P3 image"); exit(8) }
var p3Pixels = [UInt8](repeating: 0, count: 4)
let p3OK = p3Pixels.withUnsafeMutableBytes { bytes -> Bool in
    guard let context = CGContext(data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpace(name: CGColorSpace.displayP3)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
    context.draw(p3, in: CGRect(x: 0, y: 0, width: 1, height: 1)); return true
}
guard p3OK && zip(p3Pixels, [255,0,0,255]).allSatisfy({ abs(Int($0.0)-$0.1)<=1 }) else { print("P3 color changed: \\(p3Pixels), \\(String(describing: p3.colorSpace))"); exit(8) }
`);
  const compiled = spawnSync('xcrun', ['--sdk', 'iphonesimulator', 'swiftc', '-target', 'arm64-apple-ios17.0-simulator', source, '-o', executable], { encoding: 'utf8' });
  expect(compiled.status).toBe(0);
  const ran = spawnSync('xcrun', ['simctl', 'spawn', process.env.EXACT_CAR_SIM, executable, bundle], { encoding: 'utf8' });
  expect(ran.stderr).toBe(''); expect(ran.status, ran.stdout).toBe(0); expect(ran.stdout).toContain('UIKit catalog variants passed'); expect(ran.stdout).toContain('UIKit image scales and pixels passed');
  const native = spawnSync('xcrun', ['actool', ...args], { encoding: 'utf8' });
  expect(native.status, native.stderr).toBe(0);
  const reference = spawnSync('xcrun', ['simctl', 'spawn', process.env.EXACT_CAR_SIM, executable, bundle], { encoding: 'utf8' });
  expect(reference.status, reference.stdout + reference.stderr).toBe(0);
  expect(reference.stdout).toBe(ran.stdout);
}), 30000);


test('primary and alternate icons retain phone and tablet renditions beside ordinary assets', () => fixture(({ root, catalog, bundle, args }) => {
  for (const [name, color] of [['Primary', [255, 0, 0, 255]], ['Alternate', [0, 0, 255, 255]]]) {
    const set = resolve(catalog, `${name}.appiconset`); mkdirSync(set);
    const data = Buffer.alloc(1024 * 1024 * 4);
    for (let i = 0; i < data.length; i += 4) data.set(color, i);
    writeFileSync(resolve(set, 'icon.png'), encodePng({ width: 1024, height: 1024, data }));
    writeFileSync(resolve(set, 'Contents.json'), JSON.stringify({ images: [{ filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }], info: { version: 1, author: 'exact' } }));
  }
  const command = [...args, '--app-icon', 'Primary', '--alternate-app-icon', 'Alternate'];
  const { keys } = compileCatalogCommand(command);
  expect(keys.CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName).toBe('Primary');
  expect(keys.CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconFiles).toEqual(['Primary60x60']);
  expect(readFileSync(resolve(bundle, 'Primary60x60@2x.png')).subarray(1, 4).toString()).toBe('PNG');
  // The files an App Clip, which takes these keys, copies from the app (expo/exact-build#7).
  expect(iconFiles(keys, bundle).sort()).toEqual(['Primary60x60@2x.png', 'Primary76x76@2x~ipad.png']);
  expect(keys['CFBundleIcons~ipad'].CFBundleAlternateIcons).toEqual({ Alternate: { CFBundleIconName: 'Alternate' } });
  const file = resolve(bundle, 'Assets.car'), rows = assetCatalogInfo(readFileSync(file));
  expect(rows.filter(row => row.AssetType === 'Icon Image')).toHaveLength(4);
  expect(rows.filter(row => row.AssetType === 'MultiSized Image')).toHaveLength(4);
  if (process.platform !== 'darwin' || !process.env.EXACT_CAR_SIM) return;
  const source = resolve(root, 'IconProbe.m'), executable = resolve(root, 'IconProbe');
  writeFileSync(source, readFileSync(new URL('../../scripts/fixtures/catalog-icon.m', import.meta.url), 'utf8').replaceAll('@"AppIcon"', '@"Primary"'));
  const compiled = spawnSync('xcrun', ['--sdk', 'iphonesimulator', 'clang', '-target', 'arm64-apple-ios17.0-simulator', '-fobjc-arc', '-framework', 'UIKit', '-framework', 'CoreGraphics', '-framework', 'Foundation', source, '-o', executable], { encoding: 'utf8' });
  expect(compiled.status, compiled.stderr).toBe(0);
  const inspect = () => {
    const ran = spawnSync('xcrun', ['simctl', 'spawn', process.env.EXACT_CAR_SIM, executable, file], { encoding: 'utf8' });
    expect(ran.status, ran.stdout + ran.stderr).toBe(0);
    expect(ran.stdout).toContain('Mixed catalog colors and image scales passed');
    return ran.stdout;
  };
  const ours = inspect();
  const native = spawnSync('xcrun', ['actool', ...command], { encoding: 'utf8' });
  expect(native.status, native.stderr).toBe(0);
  expect(inspect()).toBe(ours);
}), 30000);


test('large catalogs retain all names across internal and leaf index nodes', () => fixture(({ root, bundle }) => {
  const records = Array.from({ length: 700 }, (_, i) => ({ name: `Color${i}`, space: 1, rgba: [i / 700, 0.25, 0.8, 1] }));
  const file = resolve(bundle, 'Assets.car'); writeFileSync(file, assetCatalog(records));
  expect(assetCatalogInfo(readFileSync(file)).filter(row => row.AssetType === 'Color')).toHaveLength(700);
  if (process.platform !== 'darwin') return;
  const info = spawnSync('xcrun', ['assetutil', '--info', file], { encoding: 'utf8' });
  expect(info.status, info.stderr).toBe(0); expect(JSON.parse(info.stdout).filter(row => row.AssetType === 'Color')).toHaveLength(700);
  if (!process.env.EXACT_CAR_SIM) return;
  const source = resolve(root, 'Large.swift'), executable = resolve(root, 'Large');
  writeFileSync(source, `import UIKit
import Foundation
let bundle=Bundle(url: URL(fileURLWithPath: CommandLine.arguments[1]))!
for i in 0..<700 {
    let name=String(format: "Color%d",i)
    guard let color=UIColor(named:name,in:bundle,compatibleWith:nil) else { print("missing \\(name)"); exit(2) }
    var r:CGFloat=0,g:CGFloat=0,b:CGFloat=0,a:CGFloat=0
    guard color.getRed(&r,green:&g,blue:&b,alpha:&a), abs(r-CGFloat(i)/700)<0.0001, abs(g-0.25)<0.0001, abs(b-0.8)<0.0001, a==1 else { print("wrong \\(name)"); exit(3) }
}
print("700 named colors passed")
`);
  const compiled=spawnSync('xcrun',['--sdk','iphonesimulator','swiftc','-target','arm64-apple-ios17.0-simulator',source,'-o',executable],{encoding:'utf8'});
  expect(compiled.status,compiled.stderr).toBe(0);
  const ran=spawnSync('xcrun',['simctl','spawn',process.env.EXACT_CAR_SIM,executable,bundle],{encoding:'utf8'});
  expect(ran.status,ran.stdout+ran.stderr).toBe(0);expect(ran.stdout).toContain('700 named colors passed');
}),30000);


test('Icon Composer retains live SVG stacks and explicit legacy artwork beside ordinary assets', () => fixture(({ root, bundle, args }) => {
  const project = resolve(import.meta.dir, '../../apps/duo-lab/art/DuoLab.icon'), fallback = resolve(project, '../../assets/icon.png');
  const command = [...args, project, '--app-icon', 'DuoLab', '--exact-icon-fallback', `DuoLab=${fallback}`];
  compileCatalogCommand(command);
  const bytes = readFileSync(resolve(bundle, 'Assets.car')), info = assetCatalogInfo(bytes);
  expect(info.filter(row => row.Name === 'DuoLab' && row.AssetType === 'Icon Stack')).toHaveLength(3);
  expect(info.filter(row => row.Name === 'DuoLab' && row.AssetType === 'Icon Image')).toHaveLength(2);
  expect(info.filter(row => row.AssetType === 'Vector')).toHaveLength(2);
  expect(info.some(row => row.Name === 'AccentColor' && row.AssetType === 'Color')).toBe(true);
  expect(pngPixels(readFileSync(resolve(bundle, 'DuoLab60x60@2x.png')))).toMatchObject({ width: 120, height: 120 });
  compileCatalogCommand(command); expect(readFileSync(resolve(bundle, 'Assets.car'))).toEqual(bytes);
  expect(() => compileCatalogCommand([...args, project])).toThrow('PNG icons entry');
  expect(readFileSync(resolve(bundle, 'Assets.car'))).toEqual(bytes);
  if (process.platform === 'darwin') {
    const native = spawnSync('xcrun', ['assetutil', '--info', resolve(bundle, 'Assets.car')], { encoding: 'utf8' });
    expect(native.status, native.stderr).toBe(0);
    const inspected = JSON.parse(native.stdout);
    expect(inspected.some(row => row.Name === 'DuoLab')).toBe(true);
  }
}));

test('an Icon Composer alternate takes the fallback of its own name, and alternates are listed by name alone, as actool lists them', () => fixture(({ root, catalog, bundle, args }) => {
  const set = resolve(catalog, 'Primary.appiconset'); mkdirSync(set);
  const data = Buffer.alloc(1024 * 1024 * 4);
  for (let i = 0; i < data.length; i += 4) data.set([255, 0, 0, 255], i);
  writeFileSync(resolve(set, 'icon.png'), encodePng({ width: 1024, height: 1024, data }));
  writeFileSync(resolve(set, 'Contents.json'), JSON.stringify({ images: [{ filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }], info: { version: 1, author: 'exact' } }));
  // A project is compiled under its directory's stem, which the Apple build stages as the alternate's name.
  const project = resolve(root, 'Paper.icon');
  cpSync(resolve(import.meta.dir, '../../apps/duo-lab/art/DuoLab.icon'), project, { recursive: true });
  const fallback = resolve(import.meta.dir, '../../apps/duo-lab/assets/icon.png');
  const command = [...args, project, '--app-icon', 'Primary', '--alternate-app-icon', 'Paper'];
  expect(() => compileCatalogCommand(command)).toThrow('PNG icons entry');
  expect(() => compileCatalogCommand([...command, '--exact-icon-fallback', fallback])).toThrow('<icon name>=<png>');
  expect(() => compileCatalogCommand([...command, '--exact-icon-fallback', `Primary=${fallback}`])).toThrow('PNG icons entry');
  const { keys } = compileCatalogCommand([...command, '--exact-icon-fallback', `Paper=${fallback}`]);
  for (const idiom of ['CFBundleIcons', 'CFBundleIcons~ipad']) expect(keys[idiom].CFBundleAlternateIcons).toEqual({ Paper: { CFBundleIconName: 'Paper' } });
  expect(readdirSync(bundle).filter(file => file.endsWith('.png')).sort()).toEqual(['Primary60x60@2x.png', 'Primary76x76@2x~ipad.png']);
  const info = assetCatalogInfo(readFileSync(resolve(bundle, 'Assets.car')));
  expect(info.filter(row => row.Name === 'Paper' && row.AssetType === 'Icon Stack')).toHaveLength(3);
  expect(info.filter(row => row.Name === 'Primary' && row.AssetType === 'Icon Image')).toHaveLength(2);
  if (process.platform !== 'darwin') return;
  // Xcode's actool writes the same roster from the same inputs.
  const partial = resolve(root, 'native.plist'), native = resolve(root, 'Native.bundle'); mkdirSync(native);
  const ran = spawnSync('xcrun', ['actool', catalog, project, '--compile', native, '--platform', 'iphonesimulator', '--minimum-deployment-target', '17.0', '--target-device', 'iphone', '--target-device', 'ipad',
    '--app-icon', 'Primary', '--alternate-app-icon', 'Paper', '--output-partial-info-plist', partial, '--output-format', 'human-readable-text'], { encoding: 'utf8' });
  expect(ran.status, ran.stderr).toBe(0);
  const written = JSON.parse(spawnSync('plutil', ['-convert', 'json', '-o', '-', partial], { encoding: 'utf8' }).stdout);
  for (const idiom of ['CFBundleIcons', 'CFBundleIcons~ipad']) expect(written[idiom]).toEqual(keys[idiom]);
  expect(readdirSync(native).filter(file => file.endsWith('.png')).sort()).toEqual(['Primary60x60@2x.png', 'Primary76x76@2x~ipad.png']);
}), 30000);

test("the icon files named by actool's keys, as Xcode's actool writes them, and nothing else", () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-icon-files-'));
  try {
    const files = ['AppIcon60x60@2x.png', 'AppIcon60x60@3x.png', 'AppIcon76x76@2x~ipad.png', 'AppIcon83.5x83.5@2x~ipad.png', 'Dusk60x60@2x.png'];
    for (const file of [...files, 'Assets.car', 'Info.plist', 'AppIconography.png', 'launch@2x.png']) writeFileSync(resolve(dir, file), '');
    const keys = {
      CFBundleIcons: { CFBundlePrimaryIcon: { CFBundleIconFiles: ['AppIcon60x60'], CFBundleIconName: 'AppIcon' }, CFBundleAlternateIcons: { Dusk: { CFBundleIconFiles: ['Dusk60x60'], CFBundleIconName: 'Dusk' } } },
      'CFBundleIcons~ipad': { CFBundlePrimaryIcon: { CFBundleIconFiles: ['AppIcon60x60', 'AppIcon76x76', 'AppIcon83.5x83.5'], CFBundleIconName: 'AppIcon' } },
    };
    expect(iconFiles(keys, dir).sort()).toEqual(files);
    expect(iconFiles({}, dir)).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// Recorded from Xcode 27.2 (27B52), actool 27.2 (25408):
//   xcrun actool Generated.xcassets --compile <out> --platform iphoneos --minimum-deployment-target 17.0 \
//     --target-device iphone --target-device ipad --app-icon AppIcon \
//     --output-partial-info-plist partial.plist --output-format human-readable-text
// followed by `xcrun assetutil --info <out>/Assets.car` and `plutil -convert json -o - partial.plist`,
// on AppIcon.appiconset generated by `appIcon()` from a 1024x1024 opaque `any maskable` PNG,
// an optional 1024x1024 dark PNG (`color_scheme_dark.icons`), and an optional 1024x1024 transparent `maskable monochrome` PNG.
// `normalizeCatalogInfo` keeps every semantic rendition field, plus `Compression` and `Opaque` on tinted
// renditions (`ISAppearanceTintable`), omitting storage-layer fields that differ on untinted uncompressed
// `MLEC` bitmaps (`SizeOnDisk`, `SHA1Digest`) and sequential `NameIdentifier`.
const ICON_KEY_FORMAT = [
  'kCRThemeAppearanceName', 'kCRThemeLocalizationName', 'kCRThemeScaleName', 'kCRThemeIdiomName',
  'kCRThemeSubtypeName', 'kCRThemeDimension2Name', 'kCRThemeIdentifierName', 'kCRThemeElementName', 'kCRThemePartName',
];
const ICON_PLIST = {
  CFBundleIcons: { CFBundlePrimaryIcon: { CFBundleIconFiles: ['AppIcon60x60'], CFBundleIconName: 'AppIcon' } },
  'CFBundleIcons~ipad': { CFBundlePrimaryIcon: { CFBundleIconFiles: ['AppIcon60x60', 'AppIcon76x76'], CFBundleIconName: 'AppIcon' } },
};
const ICON_FALLBACKS = ['AppIcon60x60@2x.png', 'AppIcon76x76@2x~ipad.png'];
const iconRendition = (idiom, RenditionName, Appearance, { monochrome = false, opaque = true } = {}) => ({
  ...(Appearance ? { Appearance } : {}),
  AssetType: 'Icon Image', BitsPerComponent: 8,
  ColorModel: monochrome ? 'Monochrome' : 'RGB',
  Colorspace: monochrome ? 'gray gamma 22' : 'srgb',
  ...(Appearance === 'ISAppearanceTintable' ? { Compression: 'lzfse', Opaque: opaque } : {}),
  Encoding: monochrome ? 'Gray' : 'ARGB',
  Name: 'AppIcon', Idiom: idiom, Scale: 1,
  'Icon Index': 1, PixelWidth: 1024, PixelHeight: 1024, RenditionName,
});
const multisizeRendition = idiom => ({
  AssetType: 'MultiSized Image', Name: 'AppIcon', Idiom: idiom, Scale: 1, Sizes: [`1024x1024 index:1 idiom:${idiom}`],
});
const sortRows = rows => [...rows].sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
const ACTOOL_TINTED_ORACLE = {
  tinted: {
    info: {
      header: { StorageVersion: 17, Appearances: { ISAppearanceTintable: 10, UIAppearanceAny: 0 }, 'Key Format': ICON_KEY_FORMAT },
      items: sortRows([
        iconRendition('phone', 'icon.png'), iconRendition('pad', 'icon.png'),
        iconRendition('phone', 'icon-tinted.png', 'ISAppearanceTintable', { monochrome: true }), iconRendition('pad', 'icon-tinted.png', 'ISAppearanceTintable', { monochrome: true }),
        multisizeRendition('phone'), multisizeRendition('pad'),
      ]),
    },
    plist: ICON_PLIST,
    fallbacks: ICON_FALLBACKS,
  },
  darkAndTinted: {
    info: {
      header: { StorageVersion: 17, Appearances: { ISAppearanceTintable: 10, UIAppearanceAny: 0, UIAppearanceDark: 1 }, 'Key Format': ICON_KEY_FORMAT },
      items: sortRows([
        iconRendition('phone', 'icon.png'), iconRendition('pad', 'icon.png'),
        iconRendition('phone', 'icon-dark.png', 'UIAppearanceDark'), iconRendition('pad', 'icon-dark.png', 'UIAppearanceDark'),
        iconRendition('phone', 'icon-tinted.png', 'ISAppearanceTintable', { monochrome: true }), iconRendition('pad', 'icon-tinted.png', 'ISAppearanceTintable', { monochrome: true }),
        multisizeRendition('phone'), multisizeRendition('pad'),
      ]),
    },
    plist: ICON_PLIST,
    fallbacks: ICON_FALLBACKS,
  },
  darkOnly: {
    info: {
      header: { StorageVersion: 17, Appearances: { UIAppearanceAny: 0, UIAppearanceDark: 1 }, 'Key Format': ICON_KEY_FORMAT },
      items: sortRows([
        iconRendition('phone', 'icon.png'), iconRendition('pad', 'icon.png'),
        iconRendition('phone', 'icon-dark.png', 'UIAppearanceDark'), iconRendition('pad', 'icon-dark.png', 'UIAppearanceDark'),
        multisizeRendition('phone'), multisizeRendition('pad'),
      ]),
    },
    plist: ICON_PLIST,
    fallbacks: ICON_FALLBACKS,
  },
};

function normalizeCatalogInfo(info) {
  const [head, ...rows] = info;
  return {
    header: { StorageVersion: head.StorageVersion, Appearances: head.Appearances, 'Key Format': head['Key Format'] },
    items: sortRows(rows.map(row => ({
      ...(row.Appearance ? { Appearance: row.Appearance } : {}),
      AssetType: row.AssetType,
      ...(row.BitsPerComponent != null ? { BitsPerComponent: row.BitsPerComponent } : {}),
      ...(row.ColorModel ? { ColorModel: row.ColorModel } : {}),
      ...(row.Colorspace ? { Colorspace: row.Colorspace } : {}),
      ...(row.Appearance === 'ISAppearanceTintable' ? { Compression: row.Compression, Opaque: row.Opaque } : {}),
      ...(row.Encoding ? { Encoding: row.Encoding } : {}),
      Name: row.Name, Idiom: row.Idiom, Scale: row.Scale,
      ...(row['Icon Index'] != null ? { 'Icon Index': row['Icon Index'] } : {}),
      ...(row.PixelWidth != null ? { PixelWidth: row.PixelWidth, PixelHeight: row.PixelHeight } : {}),
      ...(row.RenditionName ? { RenditionName: row.RenditionName } : {}),
      ...(row.Sizes ? { Sizes: row.Sizes } : {}),
    }))),
  };
}

function pngChunk(name, data) {
  const table = Uint32Array.from({ length: 256 }, (_, n) => { for (let i = 0; i < 8; i++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n >>> 0; });
  const crc = bytes => { let n = 0xffffffff; for (const b of bytes) n = table[(n ^ b) & 255] ^ (n >>> 8); return (n ^ 0xffffffff) >>> 0; };
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0); out.write(name, 4, 'ascii'); data.copy(out, 8);
  out.writeUInt32BE(crc(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}

function pngWithChrm(png, chrmValues, gamma = 45455, extra = []) {
  const u32s = arr => { const b = Buffer.alloc(arr.length * 4); arr.forEach((v, i) => b.writeUInt32BE(v, i * 4)); return b; };
  return Buffer.concat([png.subarray(0, 33), ...extra, ...(gamma != null ? [pngChunk('gAMA', u32s([gamma]))] : []), pngChunk('cHRM', u32s(chrmValues)), png.subarray(33)]);
}

function grayGamma22IccpChunk() {
  const bytes = readFileSync(new URL('./tests/ExactKitTests/ColorFixtures/gray-gamma22.png', import.meta.url));
  for (let o = 8; o < bytes.length;) {
    const len = bytes.readUInt32BE(o);
    if (bytes.toString('ascii', o + 4, o + 8) === 'iCCP') return bytes.subarray(o, o + 12 + len);
    o += 12 + len;
  }
  throw new Error('missing iCCP in gray-gamma22.png');
}

function pngGrayRamp(width = 1024, height = 1024, { depth = 16, type = 6, extraChunks = [] } = {}) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(height, 4); ihdr[8] = depth; ihdr[9] = type;
  const channels = type === 0 ? 1 : 4, sampleBytes = depth / 8, max = (1 << depth) - 1;
  const row = Buffer.alloc(1 + width * channels * sampleBytes);
  const put = (offset, sample) => depth === 16 ? row.writeUInt16BE(sample, offset) : (row[offset] = sample);
  for (let x = 0; x < width; x++) {
    const v = Math.round(x * max / (width - 1)), at = 1 + x * channels * sampleBytes;
    if (type === 0) put(at, v);
    else { put(at, v); put(at + sampleBytes, v); put(at + sampleBytes * 2, v); put(at + sampleBytes * 3, max); }
  }
  const raw = Buffer.alloc(row.length * height);
  for (let y = 0; y < height; y++) row.copy(raw, y * row.length);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), pngChunk('IHDR', ihdr), ...extraChunks, pngChunk('IDAT', deflateSync(raw, { level: 1 })), pngChunk('IEND', Buffer.alloc(0))]);
}

function solidIconPng(rgba, centerOnly = false) {
  const data = Buffer.alloc(1024 * 1024 * 4), pixel = Buffer.from(rgba);
  if (!centerOnly) data.fill(pixel);
  else {
    const row = Buffer.alloc(1024 * 4);
    row.subarray(256 * 4, 768 * 4).fill(pixel);
    for (let y = 256; y < 768; y++) row.copy(data, y * 1024 * 4);
  }
  return encodePng({ width: 1024, height: 1024, data });
}

function writeCatalogFiles(root, name, files) {
  const dir = resolve(root, `${name}.xcassets`);
  mkdirSync(dir, { recursive: true });
  writeFileSync(resolve(dir, 'Contents.json'), JSON.stringify({ info: { author: 'exact', version: 1 } }));
  for (const [rel, body] of Object.entries(files)) {
    const target = resolve(dir, rel);
    mkdirSync(resolve(target, '..'), { recursive: true });
    writeFileSync(target, body);
  }
  return dir;
}

function writeTintedIconAssets(root) {
  const assets = resolve(root, 'assets');
  mkdirSync(assets, { recursive: true });
  const red = solidIconPng([220, 40, 40, 255]), blue = solidIconPng([40, 40, 200, 255]), glyph = solidIconPng([255, 255, 255, 255], true);
  writeFileSync(resolve(assets, 'icon.png'), red);
  writeFileSync(resolve(assets, 'icon-dark.png'), blue);
  writeFileSync(resolve(assets, 'glyph.png'), glyph);
  const generated = (name, dark, tinted = true) => {
    const catalog = resolve(root, `${name}.xcassets`);
    mkdirSync(catalog, { recursive: true });
    writeFileSync(resolve(catalog, 'Contents.json'), JSON.stringify({ info: { author: 'exact', version: 1 } }));
    const manifest = {
      icons: [{ src: 'assets/icon.png', purpose: 'any maskable' }, ...(tinted ? [{ src: 'assets/glyph.png', purpose: 'maskable monochrome' }] : [])],
      ...(dark ? { color_scheme_dark: { icons: [{ src: 'assets/icon-dark.png' }] } } : {}),
      host: {},
    };
    appIcon({ dir: root, name, manifest }, root, 'ios', { catalog });
    return catalog;
  };
  return { red, blue, glyph, generated };
}

test('tinted app icons match the recorded actool catalog and preserve any-only bytes', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-car-'));
  try {
    const red = solidIconPng([220, 40, 40, 255]), blue = solidIconPng([40, 40, 200, 255]), tinted = solidIconPng([128, 128, 128, 255]);
    // An icon set without dark or tinted variants produces the exact bytes of origin/main.
    const anyCatalog = writeCatalogFiles(root, 'AnyOnly', {
      'AppIcon.appiconset/icon.png': red,
      'AppIcon.appiconset/Contents.json': JSON.stringify({
        images: [{ filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }],
        info: { author: 'exact', version: 1 },
      }),
    }), anyOut = resolve(root, 'any-out');
    compileCatalogCommand([anyCatalog, '--platform', 'iphoneos', '--compile', anyOut, '--minimum-deployment-target', '17.0',
      '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon', '--output-partial-info-plist', resolve(root, 'any.plist')]);
    const anyBytes = readFileSync(resolve(anyOut, 'Assets.car'));
    expect(anyBytes.length).toBe(8407515);
    expect(createHash('sha256').update(anyBytes).digest('hex')).toBe('44a1b6c09c445aa839bd3e8212ebfb2f147e67e6f64426d8349fb0153b067d4d');

    const makeSet = (label, dark, hasTinted) => {
      const images = [
        { filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' },
        ...(dark ? [{ appearances: [{ appearance: 'luminosity', value: 'dark' }], filename: 'icon-dark.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }] : []),
        ...(hasTinted ? [{ appearances: [{ appearance: 'luminosity', value: 'tinted' }], filename: 'icon-tinted.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }] : []),
      ];
      return writeCatalogFiles(root, label, {
        'AppIcon.appiconset/icon.png': red,
        ...(dark ? { 'AppIcon.appiconset/icon-dark.png': blue } : {}),
        ...(hasTinted ? { 'AppIcon.appiconset/icon-tinted.png': tinted } : {}),
        'AppIcon.appiconset/Contents.json': JSON.stringify({ images, info: { author: 'exact', version: 1 } }),
      });
    };
    for (const [key, dark, hasTinted] of [['tinted', false, true], ['darkAndTinted', true, true], ['darkOnly', true, false]]) {
      const cat = makeSet(key, dark, hasTinted), out = resolve(root, `${key}-out`), plist = resolve(root, `${key}.plist`);
      const args = [cat, '--compile', out, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon', '--output-partial-info-plist', plist, '--output-format', 'human-readable-text'];
      const { keys } = compileCatalogCommand(args);
      expect(keys).toEqual(ACTOOL_TINTED_ORACLE[key].plist);
      expect(readdirSync(out).filter(file => file.endsWith('.png')).sort()).toEqual(ACTOOL_TINTED_ORACLE[key].fallbacks);
      const bytes = readFileSync(resolve(out, 'Assets.car'));
      expect(normalizeCatalogInfo(assetCatalogInfo(bytes))).toEqual(ACTOOL_TINTED_ORACLE[key].info);
      if (key === 'tinted') {
        const built = spawnSync(...appleCommand('xcrun', ['actool', ...args], { encoding: 'utf8' }, 'linux'));
        expect(built.status, built.stderr).toBe(0);
        expect(readFileSync(resolve(out, 'Assets.car'))).toEqual(bytes);
        const inspected = spawnSync(...appleCommand('xcrun', ['assetutil', '--info', resolve(out, 'Assets.car')], { encoding: 'utf8' }, 'linux'));
        expect(inspected.status, inspected.stderr).toBe(0);
        expect(normalizeCatalogInfo(JSON.parse(inspected.stdout))).toEqual(ACTOOL_TINTED_ORACLE.tinted.info);
      }
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test.skipIf(!['darwin', 'linux'].includes(process.platform))('manifest-generated tinted app icons compile through the Linux toolchain path', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-manifest-'));
  try {
    const { generated } = writeTintedIconAssets(root);
    // End-to-end Linux toolchain path (actool, plutil, assetutil) on an app with `purpose: "maskable monochrome"`.
    for (const [key, dark, hasTinted] of [['tinted', false, true], ['darkAndTinted', true, true], ['darkOnly', true, false]]) {
      const cat = generated(key, dark, hasTinted), out = resolve(root, `${key}-out`), plist = resolve(root, `${key}.plist`);
      const actoolArgs = ['actool', cat, '--compile', out, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon', '--output-partial-info-plist', plist, '--output-format', 'human-readable-text'];
      if (key === 'tinted') {
        const built = spawnSync(...appleCommand('xcrun', actoolArgs, { encoding: 'utf8' }, 'linux'));
        expect(built.status, built.stderr).toBe(0);
        const inspected = spawnSync(...appleCommand('xcrun', ['assetutil', '--info', resolve(out, 'Assets.car')], { encoding: 'utf8' }, 'linux'));
        expect(inspected.status, inspected.stderr).toBe(0);
        const parsedPlist = spawnSync(...appleCommand('plutil', ['-convert', 'json', '-o', '-', plist], { encoding: 'utf8' }, 'linux'));
        expect(parsedPlist.status, parsedPlist.stderr).toBe(0);
        expect(normalizeCatalogInfo(JSON.parse(inspected.stdout))).toEqual(ACTOOL_TINTED_ORACLE.tinted.info);
        expect(JSON.parse(parsedPlist.stdout)).toEqual(ACTOOL_TINTED_ORACLE.tinted.plist);
      } else {
        const { keys } = compileCatalogCommand(actoolArgs.slice(1));
        expect(normalizeCatalogInfo(assetCatalogInfo(readFileSync(resolve(out, 'Assets.car'))))).toEqual(ACTOOL_TINTED_ORACLE[key].info);
        expect(keys).toEqual(ACTOOL_TINTED_ORACLE[key].plist);
      }
      expect(readdirSync(out).filter(file => file.endsWith('.png')).sort()).toEqual(ACTOOL_TINTED_ORACLE[key].fallbacks);
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test('tinted app icons classify premultiplied grayscale vs color and pair with Icon Composer primaries', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-enc-'));
  try {
    const red = solidIconPng([220, 40, 40, 255]), blue = solidIconPng([40, 40, 200, 255]), gray = solidIconPng([128, 128, 128, 255]);
    // Icon Composer primary paired with a flat tinted alternate emits ISAppearanceTintable once.
    const altCat = writeCatalogFiles(root, 'Alt', {
      'Paper.appiconset/icon.png': red,
      'Paper.appiconset/icon-tinted.png': gray,
      'Paper.appiconset/Contents.json': JSON.stringify({
        images: [
          { filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' },
          { filename: 'icon-tinted.png', idiom: 'universal', platform: 'ios', size: '1024x1024', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        ],
        info: { author: 'exact', version: 1 },
      }),
    }), altOut = resolve(root, 'alt-out');
    const project = resolve(import.meta.dir, '../../apps/duo-lab/art/DuoLab.icon'), fallback = resolve(project, '../../assets/icon.png');
    compileCatalogCommand([altCat, project, '--compile', altOut, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
      '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'DuoLab', '--alternate-app-icon', 'Paper', '--exact-icon-fallback', `DuoLab=${fallback}`]);
    const altInfo = assetCatalogInfo(readFileSync(resolve(altOut, 'Assets.car')));
    expect(altInfo[0].Appearances).toEqual({ ISAppearanceTintable: 10, UIAppearanceAny: 0, UIAppearanceDark: 1, UIAppearanceLight: 4 });
    expect(altInfo.filter(row => row.Name === 'Paper' && row.AssetType === 'Icon Image')).toHaveLength(4);
    expect(altInfo.filter(row => row.Name === 'Paper' && row.AssetType === 'MultiSized Image')).toHaveLength(2);

    // Colored tinted PNG stays ARGB/srgb, premultiplied gray boundary matches actool
    // ([128, 129, 128, 1] -> [1, 1, 1] -> Gray; [127, 128, 127, 1] -> [0, 1, 0] -> ARGB),
    // and Opaque + Compression match actool for both phone and pad across opaque and translucent art.
    const almostOpaqueData = Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([128, 128, 128, 255]));
    almostOpaqueData[3] = 254;
    for (const [label, tintedPng, expected] of [
      ['color', blue, { Encoding: 'ARGB', ColorModel: 'RGB', Colorspace: 'srgb', Compression: 'lzfse', Opaque: true }],
      ['srgb-chrm', pngWithChrm(blue, [31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000]), { Encoding: 'ARGB', ColorModel: 'RGB', Colorspace: 'srgb', Compression: 'lzfse', Opaque: true }],
      ['almost-opaque', encodePng({ width: 1024, height: 1024, data: almostOpaqueData }), { Encoding: 'Gray', ColorModel: 'Monochrome', Colorspace: 'gray gamma 22', Compression: 'lzfse', Opaque: false }],
      ['premul-gray', solidIconPng([128, 129, 128, 1]), { Encoding: 'Gray', ColorModel: 'Monochrome', Colorspace: 'gray gamma 22', Compression: 'lzfse', Opaque: false }],
      ['premul-color', solidIconPng([127, 128, 127, 1]), { Encoding: 'ARGB', ColorModel: 'RGB', Colorspace: 'srgb', Compression: 'lzfse', Opaque: false }],
    ]) {
      const cat = writeCatalogFiles(root, `Tinted-${label}`, {
        'AppIcon.appiconset/icon.png': red,
        'AppIcon.appiconset/tinted.png': tintedPng,
        'AppIcon.appiconset/Contents.json': JSON.stringify({
          images: [
            { filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' },
            { filename: 'tinted.png', idiom: 'universal', platform: 'ios', size: '1024x1024', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
          ],
          info: { author: 'exact', version: 1 },
        }),
      }), out = resolve(root, `${label}-out`);
      compileCatalogCommand([cat, '--compile', out, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon']);
      const rows = assetCatalogInfo(readFileSync(resolve(out, 'Assets.car')));
      for (const idiom of ['phone', 'pad']) {
        const row = rows.find(r => r.Appearance === 'ISAppearanceTintable' && r.Idiom === idiom);
        expect({ Encoding: row.Encoding, ColorModel: row.ColorModel, Colorspace: row.Colorspace, Compression: row.Compression, Opaque: row.Opaque }).toEqual(expected);
        const untinted = rows.find(r => !r.Appearance && r.AssetType === 'Icon Image' && r.Idiom === idiom);
        expect({ Compression: untinted.Compression, Opaque: untinted.Opaque }).toEqual({ Compression: undefined, Opaque: false });
      }
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test('reordered, dark-only and tinted-only icons match actool fallbacks, keys and renditions', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-order-'));
  try {
    const red = solidIconPng([220, 40, 40, 255]), blue = solidIconPng([40, 40, 200, 255]), gray = solidIconPng([128, 128, 128, 255]);
    // Reordering tinted and dark before any still draws fallback PNGs from `any` and keeps MultiSized Image at appearance 0.
    const reorderedCat = writeCatalogFiles(root, 'Reordered', {
      'AppIcon.appiconset/icon.png': red,
      'AppIcon.appiconset/icon-dark.png': blue,
      'AppIcon.appiconset/icon-tinted.png': gray,
      'AppIcon.appiconset/Contents.json': JSON.stringify({
        images: [
          { filename: 'icon-tinted.png', idiom: 'universal', platform: 'ios', size: '1024x1024', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
          { filename: 'icon-dark.png', idiom: 'universal', platform: 'ios', size: '1024x1024', appearances: [{ appearance: 'luminosity', value: 'dark' }] },
          { filename: 'icon.png', idiom: 'universal', platform: 'ios', size: '1024x1024' },
        ],
        info: { author: 'exact', version: 1 },
      }),
    }), reorderedOut = resolve(root, 'reordered-out');
    compileCatalogCommand([reorderedCat, '--compile', reorderedOut, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
      '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon']);
    expect(normalizeCatalogInfo(assetCatalogInfo(readFileSync(resolve(reorderedOut, 'Assets.car'))))).toEqual(ACTOOL_TINTED_ORACLE.darkAndTinted.info);
    for (const [file, side] of [['AppIcon60x60@2x.png', 120], ['AppIcon76x76@2x~ipad.png', 152]]) {
      const fb = pngPixels(readFileSync(resolve(reorderedOut, file)));
      expect([fb.width, fb.height, ...fb.data.subarray(0, 4)]).toEqual([side, side, 220, 40, 40, 255]);
    }

    // Non-default alternates (dark-only or tinted-only) compile cleanly and list by name without extra fallback PNGs,
    // and a primary without default artwork omits CFBundleIconFiles and fallback PNGs, matching actool.
    for (const [label, appearance, png, expectedAppearance, monochrome] of [
      ['dark', 'dark', blue, 'UIAppearanceDark', false],
      ['tinted', 'tinted', gray, 'ISAppearanceTintable', true],
    ]) {
      const altOnlyCat = writeCatalogFiles(root, `AltOnly-${label}`, {
        'Main.appiconset/icon.png': red,
        'Main.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' }] }),
        [`Other.appiconset/icon-${label}.png`]: png,
        'Other.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: `icon-${label}.png`, appearances: [{ appearance: 'luminosity', value: appearance }] }] }),
      });
      const altOnlyOut = resolve(root, `alt-only-${label}-out`);
      const { keys: altKeys } = compileCatalogCommand([altOnlyCat, '--compile', altOnlyOut, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'Main', '--alternate-app-icon', 'Other']);
      expect(altKeys).toEqual({
        CFBundleIcons: { CFBundlePrimaryIcon: { CFBundleIconFiles: ['Main60x60'], CFBundleIconName: 'Main' }, CFBundleAlternateIcons: { Other: { CFBundleIconName: 'Other' } } },
        'CFBundleIcons~ipad': { CFBundlePrimaryIcon: { CFBundleIconFiles: ['Main60x60', 'Main76x76'], CFBundleIconName: 'Main' }, CFBundleAlternateIcons: { Other: { CFBundleIconName: 'Other' } } },
      });
      expect(readdirSync(altOnlyOut).filter(file => file.endsWith('.png')).sort()).toEqual(['Main60x60@2x.png', 'Main76x76@2x~ipad.png']);
      const altOnlyInfo = normalizeCatalogInfo(assetCatalogInfo(readFileSync(resolve(altOnlyOut, 'Assets.car'))));
      expect(altOnlyInfo.items.filter(row => row.Name === 'Other' && row.AssetType === 'Icon Image')).toEqual(sortRows([
        { ...iconRendition('phone', `icon-${label}.png`, expectedAppearance, { monochrome }), Name: 'Other' },
        { ...iconRendition('pad', `icon-${label}.png`, expectedAppearance, { monochrome }), Name: 'Other' },
      ]));
      expect(altOnlyInfo.items.filter(row => row.Name === 'Other' && row.AssetType === 'MultiSized Image')).toEqual(sortRows([
        { ...multisizeRendition('phone'), Name: 'Other' }, { ...multisizeRendition('pad'), Name: 'Other' },
      ]));

      const priOnlyCat = writeCatalogFiles(root, `PrimaryOnly-${label}`, {
        [`Main.appiconset/icon-${label}.png`]: png,
        'Main.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: `icon-${label}.png`, appearances: [{ appearance: 'luminosity', value: appearance }] }] }),
      });
      const priOnlyOut = resolve(root, `pri-only-${label}-out`);
      const { keys: priKeys } = compileCatalogCommand([priOnlyCat, '--compile', priOnlyOut, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'Main']);
      expect(priKeys).toEqual({
        CFBundleIcons: { CFBundlePrimaryIcon: { CFBundleIconName: 'Main' } },
        'CFBundleIcons~ipad': { CFBundlePrimaryIcon: { CFBundleIconName: 'Main' } },
      });
      expect(readdirSync(priOnlyOut).filter(file => file.endsWith('.png'))).toEqual([]);
      expect(assetCatalogInfo(readFileSync(resolve(priOnlyOut, 'Assets.car')))[0].Appearances).toEqual({ [expectedAppearance]: appearance === 'dark' ? 1 : 10 });
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test('unsupported icon appearances, non-sRGB tinted color spaces and 16-bit tinted PNGs are refused', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-refuse-'));
  try {
    const red = solidIconPng([220, 40, 40, 255]), blue = solidIconPng([40, 40, 200, 255]);
    const tiny = encodePng({ width: 2, height: 2, data: Buffer.alloc(16, 200) });
    expect(() => catalogRecords([writeCatalogFiles(root, 'TintedImage', {
      'Pic.imageset/a.png': tiny,
      'Pic.imageset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', scale: '1x', filename: 'a.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] }] }),
    })])).toThrow('unsupported asset appearance');
    expect(() => catalogRecords([writeCatalogFiles(root, 'TintedColor', {
      'Col.colorset/Contents.json': JSON.stringify({ colors: [{ idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'tinted' }], color: { 'color-space': 'srgb', components: { red: '1', green: '0', blue: '0', alpha: '1' } } }] }),
    })])).toThrow('unsupported asset appearance');
    expect(() => catalogRecords([writeCatalogFiles(root, 'LightIcon', {
      'AppIcon.appiconset/icon.png': red,
      'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png', appearances: [{ appearance: 'luminosity', value: 'light' }] }] }),
    })])).toThrow('unsupported asset appearance');
    expect(() => catalogRecords([writeCatalogFiles(root, 'CombinedIcon', {
      'AppIcon.appiconset/icon.png': red,
      'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png', appearances: [{ appearance: 'luminosity', value: 'dark' }, { appearance: 'luminosity', value: 'tinted' }] }] }),
    })])).toThrow('unsupported asset appearance');
    expect(() => catalogRecords([writeCatalogFiles(root, 'DupTinted', {
      'AppIcon.appiconset/icon.png': red, 'AppIcon.appiconset/t1.png': blue, 'AppIcon.appiconset/t2.png': blue,
      'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 't1.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 't2.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
      ] }),
    })])).toThrow('duplicate icon appearance');
    const linearGray = pngBytes({ width: 1024, height: 1024, data: Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([128, 128, 128, 255])), space: 5 });
    const p3Profile = pngPixels(readFileSync(new URL('../../apps/ui-gallery/assets/icon.png', import.meta.url))).profile;
    const p3Color = pngBytes({ width: 1024, height: 1024, data: Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([255, 0, 0, 255])), space: 3, profile: p3Profile });
    const p3ChrmColor = pngWithChrm(solidIconPng([255, 0, 0, 255]), [31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000]);
    const bt2020ChrmColor = pngWithChrm(solidIconPng([255, 0, 0, 255]), [31270, 32900, 70800, 29200, 17000, 79700, 13100, 4600]);
    for (const [label, png, expectedError] of [
      ['LinearGray', linearGray, /unsupported tinted icon color space extended linear srgb in .*tinted\.png/],
      ['P3Color', p3Color, /unsupported tinted icon color space display-p3 in .*tinted\.png/],
      ['P3Chrm', p3ChrmColor, /unsupported tinted icon color space display-p3 primaries in .*tinted\.png/],
      ['BT2020Chrm', bt2020ChrmColor, /unsupported tinted icon color space cHRM primaries in .*tinted\.png/],
    ]) {
      expect(() => catalogRecords([writeCatalogFiles(root, `Tinted-${label}`, {
        'AppIcon.appiconset/icon.png': red, 'AppIcon.appiconset/tinted.png': png,
        'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'tinted.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        ] }),
      })])).toThrow(expectedError);
    }
    for (const [label, filename, png] of [
      ['Tinted16Bit', 'tinted16.png', pngGrayRamp()],
      ['Tinted16BitGrayIcc', 'tinted16-gray-icc.png', pngGrayRamp(1024, 1024, { type: 0, extraChunks: [grayGamma22IccpChunk()] })],
    ]) {
      expect(() => catalogRecords([writeCatalogFiles(root, label, {
        'AppIcon.appiconset/icon.png': red, [`AppIcon.appiconset/${filename}`]: png,
        'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename, appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        ] }),
      })])).toThrow(new RegExp(`16-bit tinted icon .*${filename.replace('.', '\\.')}.*8 bits`));
    }
    // PNG decoding failures at the catalog boundary name the offending source file (including the asset set directory).
    const chalkPng = pngGrayRamp(1024, 1024, { depth: 8, type: 0, extraChunks: [grayGamma22IccpChunk()] });
    expect(() => catalogRecords([writeCatalogFiles(root, 'Tinted8BitGrayIcc', {
      'Chalk.appiconset/icon.png': red, 'Chalk.appiconset/chalk.png': chalkPng,
      'Chalk.appiconset/Contents.json': JSON.stringify({ images: [
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'chalk.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
      ] }),
    })])).toThrow(/unsupported or malformed PNG color profile in .*Chalk\.appiconset[\\/]chalk\.png/);
    expect(() => catalogRecords([writeCatalogFiles(root, 'BadIconHeader', {
      'Broken.appiconset/bad.png': Buffer.from('not a png'),
      'Broken.appiconset/Contents.json': JSON.stringify({ images: [
        { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'bad.png' },
      ] }),
    })])).toThrow(/invalid PNG: signature in .*Broken\.appiconset[\\/]bad\.png/);
    expect(() => catalogRecords([writeCatalogFiles(root, 'BadImageProfile', {
      'Swatch.imageset/swatch.png': pngGrayRamp(2, 2, { depth: 8, type: 0, extraChunks: [grayGamma22IccpChunk()] }),
      'Swatch.imageset/Contents.json': JSON.stringify({ images: [
        { idiom: 'universal', scale: '1x', filename: 'swatch.png' },
      ] }),
    })])).toThrow(/unsupported or malformed PNG color profile in .*Swatch\.imageset[\\/]swatch\.png/);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test('portable assetutil --info handles catalogs whose JSON report exceeds 1 MiB when redirected to a file', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-large-car-'));
  try {
    const pixels = Buffer.alloc(16), records = [];
    for (let i = 0; i < 300; i++)
      for (const dark of [false, true])
        for (const idiom of [0, 1, 2])
          for (const scale of [1, 2, 3])
            records.push({ name: `ImageSet${String(i).padStart(3, '0')}`, kind: 'image', dark, idiom, scale, filename: `img_${dark ? 'dark_' : ''}${idiom}@${scale}x.png`, width: 1, height: 1, stride: 16, pixels, space: 1 });
    const car = resolve(root, 'Assets.car'), report = resolve(root, 'report.json');
    writeFileSync(car, assetCatalog(records));
    const fd = openSync(report, 'w');
    let inspected;
    try {
      inspected = spawnSync(...appleCommand('xcrun', ['assetutil', '--info', car], { encoding: 'utf8', stdio: ['ignore', fd, 'pipe'] }, 'linux'));
    } finally { closeSync(fd); }
    expect(inspected.error).toBeUndefined();
    expect(inspected.status, inspected.stderr).toBe(0);
    expect(statSync(report).size).toBeGreaterThan(1024 * 1024);
    const parsed = JSON.parse(readFileSync(report, 'utf8'));
    expect(parsed).toHaveLength(5401);
    expect(parsed.some(row => row.Name === 'ImageSet000')).toBe(true);
    expect(parsed.some(row => row.Name === 'ImageSet299')).toBe(true);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);

test.skipIf(process.platform !== 'darwin')('Xcode actool regenerates the recorded tinted icon oracle and Apple assetutil reads the portable catalog identically', () => {
  useXcode();
  const root = mkdtempSync(resolve(tmpdir(), 'exact-tinted-oracle-'));
  try {
    const { red, blue, generated } = writeTintedIconAssets(root);
    const readApple = dir => {
      const inspected = spawnSync('xcrun', ['assetutil', '--info', resolve(dir, 'Assets.car')], { encoding: 'utf8' });
      expect(inspected.status, inspected.stderr).toBe(0);
      return JSON.parse(inspected.stdout);
    };
    const compareWithActool = (label, catalog, extra, expected) => {
      const actOut = resolve(root, `act-${label}`), carOut = resolve(root, `car-${label}`);
      const actPlist = resolve(root, `act-${label}.plist`), carPlist = resolve(root, `car-${label}.plist`);
      mkdirSync(actOut); mkdirSync(carOut);
      const common = [catalog, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', ...extra, '--output-format', 'human-readable-text'];
      const native = spawnSync('xcrun', ['actool', ...common, '--compile', actOut, '--output-partial-info-plist', actPlist], { encoding: 'utf8' });
      expect(native.status, native.stderr).toBe(0);
      compileCatalogCommand([...common, '--compile', carOut, '--output-partial-info-plist', carPlist]);
      const actInfo = normalizeCatalogInfo(readApple(actOut)), carInfo = normalizeCatalogInfo(readApple(carOut));
      if (expected) expect(actInfo).toEqual(expected.info);
      expect(carInfo).toEqual(actInfo);
      expect(normalizeCatalogInfo(assetCatalogInfo(readFileSync(resolve(carOut, 'Assets.car'))))).toEqual(actInfo);
      const actKeys = JSON.parse(spawnSync('plutil', ['-convert', 'json', '-o', '-', actPlist], { encoding: 'utf8' }).stdout);
      const carKeys = JSON.parse(spawnSync('plutil', ['-convert', 'json', '-o', '-', carPlist], { encoding: 'utf8' }).stdout);
      if (expected) expect(actKeys).toEqual(expected.plist);
      expect(carKeys).toEqual(actKeys);
      const actFiles = readdirSync(actOut).filter(file => file.endsWith('.png')).sort();
      const carFiles = readdirSync(carOut).filter(file => file.endsWith('.png')).sort();
      if (expected) expect(actFiles).toEqual(expected.fallbacks);
      expect(carFiles).toEqual(actFiles);
    };
    for (const [key, dark, tinted] of [['tinted', false, true], ['darkAndTinted', true, true], ['darkOnly', true, false]])
      compareWithActool(key, generated(key, dark, tinted), ['--app-icon', 'AppIcon'], ACTOOL_TINTED_ORACLE[key]);

    // Dark-only and tinted-only alternates and primaries match Xcode's renditions, Appearances, plist, and fallback PNGs.
    const writeCatalog = (name, files) => writeCatalogFiles(root, name, files);
    const gray = solidIconPng([128, 128, 128, 255]);
    compareWithActool('alt-nondefault', writeCatalog('AltOracle', {
      'Main.appiconset/icon.png': red,
      'Main.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' }] }),
      'DarkAlt.appiconset/icon-dark.png': blue,
      'DarkAlt.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon-dark.png', appearances: [{ appearance: 'luminosity', value: 'dark' }] }] }),
      'TintedAlt.appiconset/icon-tinted.png': gray,
      'TintedAlt.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon-tinted.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] }] }),
    }), ['--app-icon', 'Main', '--alternate-app-icon', 'DarkAlt', '--alternate-app-icon', 'TintedAlt']);
    for (const [label, png] of [['dark', blue], ['tinted', gray]]) {
      compareWithActool(`pri-${label}`, writeCatalog(`PriOracle-${label}`, {
        [`Main.appiconset/icon-${label}.png`]: png,
        'Main.appiconset/Contents.json': JSON.stringify({ images: [{ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: `icon-${label}.png`, appearances: [{ appearance: 'luminosity', value: label }] }] }),
      }), ['--app-icon', 'Main']);
    }
    // Premultiplied-alpha gray classification and opacity match Xcode's actool identically across both idioms.
    const almostOpaque = Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([128, 128, 128, 255]));
    almostOpaque[3] = 254;
    for (const [label, data] of [
      ['premul-gray', Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([128, 129, 128, 1]))],
      ['premul-color', Buffer.alloc(1024 * 1024 * 4).fill(Buffer.from([127, 128, 127, 1]))],
      ['almost-opaque', almostOpaque],
    ]) {
      compareWithActool(label, writeCatalog(`Premul-${label}`, {
        'AppIcon.appiconset/icon.png': red,
        'AppIcon.appiconset/icon-tinted.png': encodePng({ width: 1024, height: 1024, data }),
        'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon-tinted.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        ] }),
      }), ['--app-icon', 'AppIcon']);
    }

    // Confirm Xcode converts linear-gray, Display P3 colored, and 16-bit gray tinted ramps into formats car.mjs refuses.
    const grayRamp = Buffer.alloc(1024 * 1024 * 4), colorRamp = Buffer.alloc(1024 * 1024 * 4);
    for (let y = 0; y < 1024; y++) for (let x = 0; x < 1024; x++) {
      const at = (y * 1024 + x) * 4;
      grayRamp.set([x & 255, x & 255, x & 255, 255], at);
      colorRamp.set([x & 255, y & 255, 64, 255], at);
    }
    const p3Profile = pngPixels(readFileSync(new URL('../../apps/ui-gallery/assets/icon.png', import.meta.url))).profile;
    for (const [label, png, expectedError, checkActool] of [
      ['linear-gray', pngBytes({ width: 1024, height: 1024, data: grayRamp, space: 5 }), /unsupported tinted icon color space extended linear srgb/, rows => {
        expect(rows.map(r => [r.Idiom, r.Encoding, r.Colorspace])).toEqual([['phone', 'Gray', 'gray gamma 22'], ['pad', 'Gray', 'gray gamma 22']]);
      }],
      ['p3-color', pngBytes({ width: 1024, height: 1024, data: colorRamp, space: 3, profile: p3Profile }), /unsupported tinted icon color space display-p3/, rows => {
        expect(rows.map(r => [r.Idiom, r.DisplayGamut ?? 'sRGB', r.Encoding, r.Colorspace])).toEqual([
          ['phone', 'sRGB', 'ARGB', 'srgb'], ['phone', 'P3', 'ARGB-16', 'extended srgb'],
          ['pad', 'sRGB', 'ARGB', 'srgb'], ['pad', 'P3', 'ARGB-16', 'extended srgb'],
        ]);
      }],
      ['p3-chrm', pngWithChrm(encodePng({ width: 1024, height: 1024, data: colorRamp }), [31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000]), /unsupported tinted icon color space display-p3 primaries in .*icon-tinted\.png/, rows => {
        expect(rows.map(r => [r.Idiom, r.DisplayGamut ?? 'sRGB', r.Encoding, r.Colorspace])).toEqual([
          ['phone', 'sRGB', 'ARGB', 'srgb'], ['phone', 'P3', 'ARGB-16', 'extended srgb'],
          ['pad', 'sRGB', 'ARGB', 'srgb'], ['pad', 'P3', 'ARGB-16', 'extended srgb'],
        ]);
      }],
      ['gray-16', pngGrayRamp(), /16-bit tinted icon .*icon-tinted\.png.*8 bits/, rows => {
        expect(rows.map(r => [r.Idiom, r.DisplayGamut ?? 'sRGB', r.Encoding, r.Colorspace])).toEqual([
          ['phone', 'sRGB', 'Gray', 'gray gamma 22'], ['phone', 'P3', 'GRAY-16', 'extended gray'],
          ['pad', 'sRGB', 'Gray', 'gray gamma 22'], ['pad', 'P3', 'GRAY-16', 'extended gray'],
        ]);
      }],
      ['gray-16-icc', pngGrayRamp(1024, 1024, { type: 0, extraChunks: [grayGamma22IccpChunk()] }), /16-bit tinted icon .*icon-tinted\.png.*8 bits/, rows => {
        expect(rows.map(r => [r.Idiom, r.DisplayGamut ?? 'sRGB', r.Encoding, r.Colorspace])).toEqual([
          ['phone', 'sRGB', 'Gray', 'gray gamma 22'], ['phone', 'P3', 'GRAY-16', 'extended gray'],
          ['pad', 'sRGB', 'Gray', 'gray gamma 22'], ['pad', 'P3', 'GRAY-16', 'extended gray'],
        ]);
      }],
    ]) {
      const cat = writeCatalog(`Space-${label}`, {
        'AppIcon.appiconset/icon.png': red, 'AppIcon.appiconset/icon-tinted.png': png,
        'AppIcon.appiconset/Contents.json': JSON.stringify({ images: [
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon.png' },
          { idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'icon-tinted.png', appearances: [{ appearance: 'luminosity', value: 'tinted' }] },
        ] }),
      });
      const actOut = resolve(root, `act-${label}`), actPlist = resolve(root, `act-${label}.plist`);
      mkdirSync(actOut);
      const native = spawnSync('xcrun', ['actool', cat, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--target-device', 'iphone', '--target-device', 'ipad', '--app-icon', 'AppIcon', '--output-format', 'human-readable-text',
        '--compile', actOut, '--output-partial-info-plist', actPlist], { encoding: 'utf8' });
      expect(native.status, native.stderr).toBe(0);
      checkActool(readApple(actOut).filter(row => row.Appearance === 'ISAppearanceTintable'));
      expect(() => compileCatalogCommand([cat, '--platform', 'iphoneos', '--minimum-deployment-target', '17.0',
        '--compile', resolve(root, `car-${label}`), '--app-icon', 'AppIcon'])).toThrow(expectedError);
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 120000);

test('explicit luminosity: light in .colorset and .imageset maps to UIAppearanceLight (4)', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-car-light-'));
  const entryColor = (rgba, luminosity) => ({
    idiom: 'universal',
    ...(luminosity ? { appearances: [{ appearance: 'luminosity', value: luminosity }] } : {}),
    color: { 'color-space': 'srgb', components: Object.fromEntries(['red', 'green', 'blue', 'alpha'].map((k, i) => [k, rgba[i].toFixed(6)])) },
  });
  const png = rgba => encodePng({ width: 2, height: 2, data: Buffer.concat(Array.from({ length: 4 }, () => Buffer.from(rgba))) });
  try {
    for (const [label, colors, images, expectedAppearances, expectedRows] of [
      [
        'any-light-dark',
        [entryColor([0.1, 0.2, 0.3, 1]), entryColor([0.9, 0.9, 0.9, 1], 'light'), entryColor([0.05, 0.05, 0.05, 1], 'dark')],
        [
          { idiom: 'universal', filename: 'any.png', scale: '1x' },
          { idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'light' }], filename: 'light.png', scale: '1x' },
          { idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'dark' }], filename: 'dark.png', scale: '1x' },
        ],
        { UIAppearanceAny: 0, UIAppearanceDark: 1, UIAppearanceLight: 4 },
        [
          { Name: 'Tone', AssetType: 'Color', Appearance: undefined },
          { Name: 'Tone', AssetType: 'Color', Appearance: 'UIAppearanceDark' },
          { Name: 'Tone', AssetType: 'Color', Appearance: 'UIAppearanceLight' },
          { Name: 'Glyph', AssetType: 'Image', Appearance: undefined, RenditionName: 'any.png' },
          { Name: 'Glyph', AssetType: 'Image', Appearance: 'UIAppearanceDark', RenditionName: 'dark.png' },
          { Name: 'Glyph', AssetType: 'Image', Appearance: 'UIAppearanceLight', RenditionName: 'light.png' },
        ],
      ],
      [
        'light-only',
        [entryColor([0.9, 0.9, 0.9, 1], 'light')],
        [{ idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'light' }], filename: 'light.png', scale: '1x' }],
        { UIAppearanceLight: 4 },
        [
          { Name: 'Tone', AssetType: 'Color', Appearance: 'UIAppearanceLight' },
          { Name: 'Glyph', AssetType: 'Image', Appearance: 'UIAppearanceLight', RenditionName: 'light.png' },
        ],
      ],
    ]) {
      const cat = resolve(root, `${label}.xcassets`), out = resolve(root, `${label}.out`);
      mkdirSync(resolve(cat, 'Tone.colorset'), { recursive: true });
      mkdirSync(resolve(cat, 'Glyph.imageset'), { recursive: true });
      writeFileSync(resolve(cat, 'Tone.colorset/Contents.json'), JSON.stringify({ info: { version: 1, author: 'exact' }, colors }));
      for (const [file, rgba] of [['any.png', [10, 20, 30, 255]], ['light.png', [240, 240, 240, 255]], ['dark.png', [20, 20, 20, 255]]]) {
        writeFileSync(resolve(cat, 'Glyph.imageset', file), png(rgba));
      }
      writeFileSync(resolve(cat, 'Glyph.imageset/Contents.json'), JSON.stringify({ info: { version: 1, author: 'exact' }, images }));
      compileCatalogCommand([cat, '--platform', 'iphonesimulator', '--compile', out, '--minimum-deployment-target', '17.0']);
      const info = assetCatalogInfo(readFileSync(resolve(out, 'Assets.car')));
      expect(info[0].Appearances).toEqual(expectedAppearances);
      const summary = rows => rows.slice(1).map(row => ({
        Name: row.Name, AssetType: row.AssetType, Appearance: row.Appearance,
        ...(row.AssetType === 'Image' ? { RenditionName: row.RenditionName } : {}),
      }));
      expect(sortRows(summary(info))).toEqual(sortRows(expectedRows));
      if (process.platform === 'darwin') {
        const assetutil = spawnSync('xcrun', ['assetutil', '--info', resolve(out, 'Assets.car')], { encoding: 'utf8' });
        expect(assetutil.status, assetutil.stderr).toBe(0);
        const inspected = JSON.parse(assetutil.stdout);
        expect(inspected[0].Appearances).toEqual(expectedAppearances);
        expect(sortRows(summary(inspected))).toEqual(sortRows(expectedRows));
        const actOut = resolve(root, `${label}.actool`); mkdirSync(actOut);
        const native = spawnSync('xcrun', ['actool', cat, '--platform', 'iphonesimulator', '--minimum-deployment-target', '17.0',
          '--target-device', 'iphone', '--compile', actOut], { encoding: 'utf8' });
        expect(native.status, native.stderr).toBe(0);
        const actInfo = JSON.parse(spawnSync('xcrun', ['assetutil', '--info', resolve(actOut, 'Assets.car')], { encoding: 'utf8' }).stdout);
        expect(actInfo[0].Appearances).toEqual(info[0].Appearances);
        expect(sortRows(summary(actInfo))).toEqual(sortRows(summary(info)));
      }
    }
    // Duplicate explicit light variants are still refused for both colorsets and imagesets.
    const dup = resolve(root, 'Dup.xcassets');
    mkdirSync(resolve(dup, 'Tone.colorset'), { recursive: true });
    writeFileSync(resolve(dup, 'Tone.colorset/Contents.json'), JSON.stringify({
      info: { version: 1, author: 'exact' },
      colors: [entryColor([0.9, 0.9, 0.9, 1], 'light'), entryColor([0.8, 0.8, 0.8, 1], 'light')],
    }));
    expect(() => catalogRecords([dup])).toThrow('duplicate color variant');
    rmSync(resolve(dup, 'Tone.colorset'), { recursive: true, force: true });
    mkdirSync(resolve(dup, 'Glyph.imageset'), { recursive: true });
    writeFileSync(resolve(dup, 'Glyph.imageset/a.png'), png([255, 255, 255, 255]));
    writeFileSync(resolve(dup, 'Glyph.imageset/Contents.json'), JSON.stringify({
      info: { version: 1, author: 'exact' },
      images: [
        { idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'light' }], filename: 'a.png', scale: '1x' },
        { idiom: 'universal', appearances: [{ appearance: 'luminosity', value: 'light' }], filename: 'a.png', scale: '1x' },
      ],
    }));
    expect(() => catalogRecords([dup])).toThrow('duplicate image variant');
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 30000);
