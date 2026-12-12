// Whether a module can ask for a stream (LLP 1047.003 D5). A stream starts only where `fetch` reads a function from
// its options' `exactStream` property. A module counts when its executable code names `exactStream` as a runtime
// identifier, JSX prop or member, regex pattern, or bare string/template literal (escaped forms included). Pure data
// modules (`.json` or `export default` of a JSON-literal object or array), comments, embedded prose or code-example
// strings, declaration files, type-only declarations, private class fields, and runtime-built keys do not count; a key
// read from data or built at run time meets `fetch`'s named refusal in development and production alike.
import '../../scripts/installed.mjs';
import { parseSync } from 'rolldown/utils';
import { bare } from '../../js/bake/src/__exact_portable.mjs';

const NAMES = ['exactStream', 'exactHeld', 'exactBodyTo'];
const WORD_FOR = {
  exactStream: /(?:^|[^A-Za-z0-9_$])exactStream(?![A-Za-z0-9_$])/,
  exactHeld: /(?:^|[^A-Za-z0-9_$])exactHeld(?![A-Za-z0-9_$])/,
  exactBodyTo: /(?:^|[^A-Za-z0-9_$])exactBodyTo(?![A-Za-z0-9_$])/,
};
const ESCAPED = /\\(?:[ux0-3\r\n\u2028\u2029]|[A-Za-z])/;
const CODE_EXT = /\.[cm]?[jt]sx?$/i;
const NON_CODE_EXT = /\.(?:d\.[cm]?ts|json|txt|md|mdx|css|scss|less|html|htm|svg|png|jpe?g|webp|gif|avif|ico|woff2?|ttf|otf|eot|wasm|map|ya?ml|toml|xml)$/i;
const TS_CODE = new Set([
  'TSAsExpression', 'TSSatisfiesExpression', 'TSNonNullExpression', 'TSTypeAssertion', 'TSInstantiationExpression',
  'TSParameterProperty', 'TSExportAssignment', 'TSModuleDeclaration', 'TSModuleBlock',
  'TSEnumDeclaration', 'TSEnumBody', 'TSEnumMember',
]);

const fileName = id => {
  const slash = Math.max(id.lastIndexOf('/'), id.lastIndexOf('\\'));
  let file = id.slice(slash + 1);
  const q = file.indexOf('?');
  if (q !== -1) file = file.slice(0, q);
  if (!CODE_EXT.test(file) && !NON_CODE_EXT.test(file)) {
    const h = file.indexOf('#');
    if (h !== -1) file = file.slice(0, h);
  }
  return file;
};

const isStaticValue = root => {
  const stack = [root];
  while (stack.length) {
    const node = stack.pop();
    if (!node) return false;
    switch (node.type) {
      case 'Literal':
        if (typeof node.value === 'bigint' || node.regex) return false;
        break;
      case 'UnaryExpression':
        if ((node.operator !== '-' && node.operator !== '+') || node.argument?.type !== 'Literal' || typeof node.argument.value !== 'number') return false;
        break;
      case 'ArrayExpression':
        for (let i = 0; i < node.elements.length; i++) {
          if (!node.elements[i]) return false;
          stack.push(node.elements[i]);
        }
        break;
      case 'ObjectExpression':
        for (let i = 0; i < node.properties.length; i++) {
          const p = node.properties[i];
          if (p.type !== 'Property' || p.computed || p.method || p.shorthand || p.kind !== 'init') return false;
          if (p.key.type === 'Literal' ? typeof p.key.value === 'bigint' || p.key.regex : p.key.type !== 'Identifier') return false;
          stack.push(p.value);
        }
        break;
      default:
        return false;
    }
  }
  return true;
};

const isStaticDataModule = program => {
  if (program.body.length !== 1 || program.body[0].type !== 'ExportDefaultDeclaration') return false;
  const value = bare(program.body[0].declaration);
  return (value?.type === 'ObjectExpression' || value?.type === 'ArrayExpression') && isStaticValue(value);
};

const matchName = (node, want) => {
  switch (node.type) {
    case 'Identifier':
      return want.has(node.name) ? node.name : null;
    case 'Literal':
      if (want.has(node.value)) return node.value;
      if (node.regex && want.has(node.regex.pattern)) return node.regex.pattern;
      return null;
    case 'TemplateElement':
      if (want.has(node.value?.cooked)) return node.value.cooked;
      if (want.has(node.value?.raw)) return node.value.raw;
      return null;
    case 'JSXAttribute':
      return node.name?.type === 'JSXIdentifier' && want.has(node.name.name) ? node.name.name : null;
    case 'JSXMemberExpression':
      return node.property?.type === 'JSXIdentifier' && want.has(node.property.name) ? node.property.name : null;
    default:
      return null;
  }
};

const walk = (program, want) => {
  const found = new Set();
  const stack = [program];
  while (stack.length) {
    const node = stack.pop();
    if (!node || typeof node !== 'object') continue;
    if (Array.isArray(node)) {
      for (let i = 0; i < node.length; i++) {
        const item = node[i];
        if (item && typeof item === 'object') stack.push(item);
      }
      continue;
    }
    if (node.declare || node.exportKind === 'type' || node.type === 'ImportDeclaration') continue;
    if (node.type === 'MethodDefinition' && node.value?.type === 'TSEmptyBodyFunctionExpression') continue;
    if (node.type?.startsWith('TS') && !TS_CODE.has(node.type)) continue;
    const hit = matchName(node, want);
    if (hit) {
      found.add(hit);
      if (found.size === want.size) return found;
    }
    if (node.type === 'JSXAttribute') {
      if (node.value && node.value.type !== 'Literal') stack.push(node.value);
      continue;
    }
    for (const key in node) {
      if (key === 'parent' || (key === 'source' && (node.type === 'ExportNamedDeclaration' || node.type === 'ExportAllDeclaration'))) continue;
      const child = node[key];
      if (child && typeof child === 'object') stack.push(child);
    }
  }
  return found;
};

/** Whether the module `id`, whose text is `code`, names `exactStream`, `exactHeld`, or `exactBodyTo` in executable code. */
export function namesFetchOptions(code, id, names = NAMES) {
  const result = { streams: false, held: false, bodyTo: false };
  let virtual = id.startsWith('\0');
  let file = virtual ? 'virtual.ts' : fileName(id);
  if (!virtual) {
    if (NON_CODE_EXT.test(file)) return result;
    if (!CODE_EXT.test(file)) {
      virtual = true;
      file = 'virtual.ts';
    }
  }
  const hasEscaped = ESCAPED.test(code);
  const want = new Set(hasEscaped ? names : names.filter(n => WORD_FOR[n].test(code)));
  if (!want.size) return result;
  let parsed = parseSync(file, code);
  if (parsed.errors.length && virtual) parsed = parseSync('virtual.tsx', code);
  if (parsed.errors.length) {
    return { streams: want.has('exactStream'), held: want.has('exactHeld'), bodyTo: want.has('exactBodyTo') };
  }
  if (isStaticDataModule(parsed.program)) return result;
  const found = walk(parsed.program, want);
  return { streams: found.has('exactStream'), held: found.has('exactHeld'), bodyTo: found.has('exactBodyTo') };
}

/** Whether the module `id`, whose text is `code`, names `exactStream` in executable code. */
export function namesStream(code, id) {
  return namesFetchOptions(code, id, ['exactStream']).streams;
}
