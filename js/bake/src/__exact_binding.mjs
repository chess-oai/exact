// The TypeScript binding of a module declaration (LLP 1133.002 D13): from its
// `exact.json`, each name as a function over the runner's admission, its
// shapes as interfaces, and a keyed shape as a class (LLP 1133.006 D8
// item 1). typescript.mjs writes one per declaration into the stage; the bake
// writes this file beside typescript.mjs in its stage, under this name.

import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';
import { canonicalPath, relativeWithin } from './__exact_env.mjs';
import { bare, lineColumn, propertyName, walkRuntime } from './__exact_portable.mjs';

const OWN_CODE=/\.[cm]?[jt]sx?$/;

/** Whether any of the app's captured code names the package. Data code declares a tool only in a file that
 * imports it, so without one no graph is walked and a bake pays only for reading the files. */
function namesLanguageModel(dir) {
  return readdirSync(dir,{withFileTypes:true}).some(entry=>{
    const path=join(dir,entry.name);
    if (entry.name==='node_modules' || entry.name.startsWith('__exact_')) return false;
    if (entry.isDirectory()) return namesLanguageModel(path);
    return entry.isFile() && OWN_CODE.test(entry.name) && readFileSync(path,'utf8').includes('@exact/language-model');
  });
}

/** Collect the app's own code in the bundler's runtime graph, whatever declarations the checker read for it;
 * erased imports introduce no tools. */
export async function languageModelToolSources(stage, options) {
  stage=canonicalPath(stage);
  if (!namesLanguageModel(stage)) return [];
  const { rolldown } = await import('rolldown');
  const own=id=>{
    const at=relativeWithin(stage,canonicalPath(id));
    if (!at) return false;
    const path=at.split(sep);
    return !path.includes('node_modules') && !path.at(-1).startsWith('__exact_')
      && OWN_CODE.test(id) && !/\.d\.[cm]?ts$/.test(id);
  };
  const sources=[];
  const bundle=await rolldown({...options, cwd:stage, input:resolve(stage,'app.ts'),
    tsconfig:resolve(stage,'__exact_tsconfig.json'), logLevel:'silent', treeshake:false,
    external:(id,_importer,resolved)=>resolved && !own(id),
    plugins:[{name:'language-model-tools', transform(code,id) {
      if (own(id)) sources.push([id,code]);
      return null;
    }}]});
  try { await bundle.generate({format:'esm'}); } finally { await bundle.close(); }
  return sources;
}

/** The tools the runtimes would not find: they take only the `tools` export's own properties (`Object.hasOwn`).
 * The export's initializer is the value when there is one; a class's methods and accessors are its prototype's,
 * and a name its type lacks is absent. An index signature or `any` leaves the runtime to decide. */
export async function unownedTools(checker, module, names, { SymbolFlags, TypeFlags }) {
  const exported=names.length ? await checker.getPropertyOfType(module,'tools') : undefined;
  if (!exported) return [];
  const declaration=await exported.valueDeclaration?.resolve();
  const type=declaration?.initializer ? await checker.getTypeAtLocation(declaration.initializer) : await checker.getTypeOfSymbol(exported);
  if (!type || type.flags & (TypeFlags.Any | TypeFlags.Unknown)) return [];
  const indexed=(await checker.getIndexInfosOfType(type)).length>0, unowned=[];
  for (const name of names) {
    const property=await checker.getPropertyOfType(type,name);
    if (property ? property.flags & (SymbolFlags.Method | SymbolFlags.Accessor) && (await property.getParent())?.flags & SymbolFlags.Class : !indexed)
      unowned.push(name);
  }
  return unowned;
}

/** Source names declared in `app.contract.d.ts`'s `SourceMap`, or an empty set. */
export function declaredSourceNames(stage) {
  let text='';
  try { text=readFileSync(resolve(stage,'app.contract.d.ts'),'utf8'); } catch { return new Set(); }
  const map=text.match(/export interface SourceMap \{\n([\s\S]*?)\n\}/)?.[1] ?? '';
  return new Set([...map.matchAll(/^\s+("[^"]+"|[A-Za-z_$][\w$]*):/gm)].map(m=>m[1].replace(/^"|"$/g,'')));
}

/** Declared source names when `app.ts` contains a spread object literal that could be a source table; otherwise null. */
export function sourceSpreadCandidates(stage, parse) {
  const names=declaredSourceNames(stage);
  if (!names.size) return null;
  const appPath=resolve(stage,'app.ts');
  if (!existsSync(appPath)) return null;
  const code=readFileSync(appPath,'utf8');
  if (!code.includes('...')) return null;
  const parsed=parse('app.ts',code);
  if (parsed.errors?.length) return null;
  let found=false;
  const visit=node=>{
    if (found || !node || typeof node!=='object') return;
    if (Array.isArray(node)) { for (const child of node) visit(child); return; }
    if (node.type==='ObjectExpression' && node.properties.length>=2 && node.properties.some(p=>p.type==='SpreadElement')) {
      const directOk=node.properties.every(p=>p.type==='SpreadElement' || (propertyName(p)!==null && names.has(propertyName(p))));
      if (directOk) { found=true; return; }
    }
    for (const key in node) visit(node[key]);
  };
  visit(parsed.program ?? parsed);
  return found ? names : null;
}

/** Refuse object literals in `app.ts` that compose Contract source tables with overlapping source names (#3304). */
export async function overlappingSourceSpreads(stage, checker, api, program, sourceNames) {
  const appPath=resolve(stage,'app.ts');
  const file=await program.getSourceFile(appPath);
  if (!file) return [];
  const code=readFileSync(appPath,'utf8'), at=lineColumn(code), errors=[];
  const tokenStart=(pos,end)=>{
    const m=/^(?:\s|\/\/[^\n]*\n|\/\*[\s\S]*?\*\/)*/.exec(code.slice(pos,end));
    return pos+(m ? m[0].length : 0);
  };
  const isCallable=async sym=>{
    const t=await checker.getTypeOfSymbol(sym);
    return Boolean(t && (await checker.getSignaturesOfType(t,api.SignatureKind.Call)).length>0);
  };
  const operandKeys=async type=>{
    if (!type || type.flags & (api.TypeFlags.Any | api.TypeFlags.Unknown | api.TypeFlags.Never)) return [];
    const parts=api.isUnionType(type) ? type.types : [type];
    const keys=new Set();
    for (const part of parts) {
      if (!part || part.flags & (api.TypeFlags.Any | api.TypeFlags.Unknown | api.TypeFlags.Never)) continue;
      for (const sym of await checker.getPropertiesOfType(part)) {
        if (sourceNames.has(sym.name)) keys.add(sym.name);
      }
    }
    return [...keys];
  };
  const walk=async node=>{
    if (!node) return;
    if (Array.isArray(node.properties) && node.properties.length>=2 && node.properties.some(p=>!p.name && p.expression)) {
      const objType=await checker.getTypeAtLocation(node);
      const objProps=objType ? await checker.getPropertiesOfType(objType) : [];
      let isTable=objProps.length>0;
      if (isTable) {
        for (const sym of objProps) {
          if (!sourceNames.has(sym.name) || !(await isCallable(sym))) { isTable=false; break; }
        }
      }
      if (isTable) {
        const seen=new Map();
        for (const p of node.properties) {
          const where=at(tokenStart(p.pos,p.end));
          if (!p.name && p.expression) {
            const label=`\`...${code.slice(p.expression.pos,p.expression.end).trim()}\``;
            const spreadType=await checker.getTypeAtLocation(p.expression);
            for (const name of await operandKeys(spreadType)) {
              if (seen.has(name)) errors.push(`app.ts:${where}: duplicate source ${JSON.stringify(name)}: answered by both ${seen.get(name)} and ${label}`);
              else seen.set(name,label);
            }
          } else if (p.name) {
            const name=p.name.text ?? p.name.expression?.text;
            if (name && sourceNames.has(name)) {
              const label=`property \`${name}\``;
              if (seen.has(name)) errors.push(`app.ts:${where}: duplicate source ${JSON.stringify(name)}: answered by both ${seen.get(name)} and ${label}`);
              else seen.set(name,label);
            }
          }
        }
      }
    }
    if (typeof node.forEachChild==='function') {
      const kids=[];
      node.forEachChild(c=>{ kids.push(c); });
      for (const c of kids) await walk(c);
    }
  };
  await walk(file);
  return errors;
}

/** Literal model tools in reachable data code; unresolved expressions retain the runtime check. */
function literalModelTools(file, code, parse) {
  const ast=parse(file,code,{sourceType:'module'}), program=ast.program ?? ast;
  const imports=new Map(), constants=new Map(), exported=new Set(), tools=[];
  for (let node of program.body ?? []) {
    if (node.type==='ImportDeclaration' && node.importKind!=='type' && /^@exact\/language-model(?:\/|$)/.test(node.source.value)) {
      for (const spec of node.specifiers) {
        if (spec.importKind!=='type' && (spec.type==='ImportNamespaceSpecifier' || (spec.imported?.name ?? spec.imported?.value)==='createLanguageModel'))
          imports.set(spec.local.name,spec.type==='ImportNamespaceSpecifier' ? 'namespace' : 'create');
      }
    }
    const exporting=node.type==='ExportNamedDeclaration';
    if (exporting) node=node.declaration;
    if (node?.type==='VariableDeclaration' && node.kind==='const')
      for (const d of node.declarations) if (d.id.type==='Identifier') {
        constants.set(d.id.name,d.init);
        if (exporting) exported.add(d.id.name);
      }
  }
  if (!imports.size) return tools;
  let root;
  const modelCall=(node,local)=>{
    if (node.type!=='CallExpression') return false;
    const callee=bare(node.callee), object=callee?.type==='MemberExpression' ? bare(callee.object) : callee;
    if (object?.type!=='Identifier' || local.scope(object.name)!==root) return false;
    const kind=imports.get(object.name);
    return kind==='create' && callee===object || kind==='namespace' && propertyName(callee)==='createLanguageModel';
  };
  const parents=new WeakMap(), calls=new Map(), references=[];
  walkRuntime(ast,(node,local,parent)=>{
    if (parent) parents.set(node,parent);
    if (node.type==='Program') root=local.scope([...imports.keys()][0]);
    if (modelCall(node,local)) calls.set(node,new Set([...constants.keys()].filter(name=>local.scope(name)===root)));
    if (node.type==='Identifier' && constants.has(node.name) && local.scope(node.name)===root) references.push(node);
  });
  const primitive=(node,seen=new Set())=>{
    node=bare(node);
    if (node?.type==='Identifier' && constants.has(node.name) && !seen.has(node.name))
      return primitive(constants.get(node.name),new Set([...seen,node.name]));
    return node?.type==='Literal' || node?.type==='TemplateLiteral' && !node.expressions.length
      || node?.type==='UnaryExpression' && primitive(node.argument,seen);
  };
  // A const binding does not freeze its object. Follow it only while every use stays
  // inside literal declarations or the model call; aliases share that restriction.
  const unsafe=new Set([...exported].filter(name=>!primitive(constants.get(name)))), aliases=new Map();
  for (const ref of references) {
    if (primitive(constants.get(ref.name))) continue;
    let node=ref, parent=parents.get(node);
    if (parent?.type==='VariableDeclarator' && parent.id===node
      || parent?.type==='Property' && !parent.computed && parent.key===node && parent.value!==node
      || parent?.type==='MemberExpression' && !parent.computed && parent.property===node) continue;
    while (parent && (bare(parent)===node
      || parent.type==='Property' && parent.kind==='init' && !parent.method && parent.value===node
      || parent.type==='ObjectExpression' || parent.type==='ArrayExpression'
      || parent.type==='ConditionalExpression' && (parent.consequent===node || parent.alternate===node))) {
      node=parent; parent=parents.get(node);
    }
    if (parent?.type==='VariableDeclarator' && parent.init===node && constants.get(parent.id.name)===node) {
      const name=parent.id.name;
      for (const [a,b] of [[ref.name,name],[name,ref.name]]) {
        if (!aliases.has(a)) aliases.set(a,new Set());
        aliases.get(a).add(b);
      }
    }
    else if (!(calls.has(parent) && parent.arguments[0]===node)) unsafe.add(ref.name);
  }
  for (const name of unsafe) for (const alias of aliases.get(name) ?? []) unsafe.add(alias);
  const resolved=(node,scope,seen=new Set())=>{
    node=bare(node);
    if (node?.type!=='Identifier') return node;
    if (scope(node.name)!==root || !constants.has(node.name) || seen.has(node.name) || unsafe.has(node.name)) return null;
    return resolved(constants.get(node.name),()=>root,new Set([...seen,node.name]));
  };
  const field=(node,key,scope)=>{
    node=resolved(node,scope);
    if (node?.type!=='ObjectExpression' || node.properties.some(p=>p.type!=='Property' || p.computed && propertyName(p)===null)) return null;
    return node.properties.findLast(p=>propertyName(p)===key)?.value;
  };
  const literal=(node,scope,seen=new Set())=>{
    node=resolved(node,scope);
    if (!node || seen.has(node)) throw new Error('computed');
    seen=new Set([...seen,node]);
    if (node.type==='Literal' && (node.value===null || ['string','number','boolean'].includes(typeof node.value))) return node.value;
    if (node.type==='UnaryExpression' && ['+','-'].includes(node.operator)) {
      const value=literal(node.argument,scope,seen);
      if (typeof value==='number') return node.operator==='-' ? -value : value;
    }
    if (node.type==='TemplateLiteral' && !node.expressions.length) return node.quasis[0].value.cooked;
    if (node.type==='ArrayExpression') return node.elements.map(n=>literal(n,scope,seen));
    if (node.type==='ObjectExpression' && node.properties.every(p=>p.type==='Property' && p.kind==='init' && !p.method && propertyName(p)!==null))
      return Object.fromEntries(node.properties.map(p=>[propertyName(p),literal(p.value,scope,seen)]));
    throw new Error('computed');
  };
  const list=(node,scope,seen=new Set())=>{
    node=resolved(node,scope);
    if (!node || seen.has(node)) return [];
    seen=new Set([...seen,node]);
    if (node.type==='ConditionalExpression') return [...list(node.consequent,scope,seen),...list(node.alternate,scope,seen)];
    return node?.type==='ArrayExpression' ? node.elements.filter(n=>n?.type!=='SpreadElement') : [];
  };
  for (const [node,names] of calls) {
    const scope=name=>names.has(name) ? root : null;
    for (const tool of list(field(node.arguments[0],'tools',scope),scope)) {
      let name, schema=null;
      try { name=literal(field(tool,'name',scope),scope); } catch { continue; }
      if (typeof name!=='string') continue;
      try { schema=literal(field(tool,'inputSchema',scope),scope); } catch { /* only the name is known */ }
      tools.push({name,inputSchema:schema});
    }
  }
  return tools;
}

export const TOOL_CHECK='\n// language-model-tool-handler\n';

/** The literal tools of the Contract declarations and of the data code. */
export function languageModelTools(declarations, sources, parse) {
  const contract=declarations.match(/^export type LanguageModelToolSchemas = (\[[^\n]*\]);$/m);
  const tools=contract ? JSON.parse(contract[1]) : [];
  for (const [file,code] of sources) tools.push(...literalModelTools(file,code,parse));
  return tools;
}

/** The generated entry checks the exported namespace, including re-exports and CommonJS; an unowned name checks
 * as absent. */
export function languageModelToolCheck(tools, unowned=[]) {
  if (!tools.length) return '';
  return TOOL_CHECK+"import * as __modelApp from './app';\n"
    +"import type { LanguageModelToolHandlers } from './app.contract.d.ts';\n"
    +"type __ModelTools = typeof __modelApp extends {tools: infer T} ? T : {};\n"
    +`type __ModelUnowned = ${unowned.length ? unowned.map(n=>JSON.stringify(n)).join(' | ') : 'never'};\n`
    +`type __ModelExpected = LanguageModelToolHandlers<${JSON.stringify(tools)}>;\n`
    +"const __languageModelToolHandlers: __ModelExpected = {} as { [N in keyof __ModelExpected]: N extends __ModelUnowned ? undefined : N extends keyof __ModelTools ? __ModelTools[N] : undefined };\n";
}

/** Give a generated handler assertion its bake diagnostic's name. */
export function languageModelToolNote(entry, diagnostics) {
  const line=entry.split('\n').findIndex(line=>line.startsWith('const __languageModelToolHandlers:'))+1;
  return line && diagnostics.includes(`__exact_entry.ts(${line},`)
    ? '\nlanguage-model-tool-handler: each literal model tool needs a compatible function in the data module\'s tools export\n' : '';
}

const JSON_HOLDS='a shape or DOM dictionary by name, `any`, `number`, `string`, `bool` or `enum<a|b>`, or `option<T>` or `T[]` of one';

/** Whether `json<t>` is a JSON value's type, as {@link JSON_HOLDS} says. */
function jsonHolds(t) {
  t=t.trim();
  if (t.endsWith('[]')) return jsonHolds(t.slice(0,-2));
  const option=/^option<(.*)>$/.exec(t);
  if (option) return jsonHolds(option[1]);
  return /^enum<[^<>]*>$/.test(t) || ['any','number','string','bool'].includes(t) || /^[A-Z][A-Za-z0-9_]*$/.test(t);
}

/** The names `t` passes whole as JSON (each `json<T>`'s), less an enum's members. */
function jsonNames(t) {
  const out=[], text=String(t ?? '');
  for (let at=text.indexOf('json<'); at>=0; at=text.indexOf('json<',at+1)) {
    let depth=0, end=at+4;
    do { if (text[end]==='<') depth++; else if (text[end]==='>') depth--; end++; } while (depth>0 && end<text.length);
    out.push(...[...text.slice(at+5,end-1).replace(/enum<[^<>]*>/g,'').matchAll(/\b[A-Z][A-Za-z0-9_]*\b/g)].map(m=>m[0]));
  }
  return out;
}

/** A declaration's type (`option<number>`, `enum<a|b>`, `T[]`) as TypeScript's. */
function moduleType(t, inList=false) {
  // A path option (LLP 1133.009 D10 item 4) is a string; a handle (item 10) is its id.
  if (t && typeof t==='object' && t.type==='path') t=t.optional ? 'option<string>' : 'string';
  // An option with bounds or a default (`{"type", "min", "max", "default"}`, LLP 1133.013 D12 item 2) is its `type`.
  else if (t && typeof t==='object' && typeof t.type==='string') t=t.type;
  t=String(t).trim();
  if (/^handle<[^>]*>$/.test(t)) return 'string';
  // A value passed whole as JSON (a WebAuthn dictionary, LLP 1133.011 D10) is the type it holds; a name no shape
  // declares is the DOM's own dictionary.
  const json=/^json<(.*)>$/.exec(t);
  if (json) {
    if (!jsonHolds(json[1])) throw new Error(`\`${t}\` is not a JSON value's type: \`json<T>\` holds ${JSON_HOLDS}`);
    return moduleType(json[1],inList);
  }
  if (t==='unit') return 'void';
  if (t==='DOMRect') return '{ x: number; y: number; width: number; height: number }';
  // Bytes are data code's (LLP 1133.006 D8 item 1); an option that may be either takes both (LLP 1133.035 D2).
  if (t==='string|bytes') return inList ? '(string | Uint8Array)' : 'string | Uint8Array';
  if (t.endsWith('[]')) return moduleType(t.slice(0,-2),true)+'[]';
  let m, union;
  if ((m=/^option<(.*)>$/.exec(t))) union=moduleType(m[1])+' | null';
  else if ((m=/^enum<(.*)>$/.exec(t))) union=m[1].split('|').map(s=>JSON.stringify(s.trim())).join(' | ');
  // A `surface` is a canvas's surface name (LLP 1133.013 D12 item 3).
  // A `shape-name` is a JSON Schema object in data code (LLP 1133.016 D8).
  else return {number:'number',string:'string',bool:'boolean','strings-key':'string',surface:'string','shape-name':'Record<string, unknown>',bytes:'Uint8Array'}[t] ?? t;
  return inList ? '('+union+')' : union;
}

/** The binding of one interface: its shapes, each name's options (a
 * platform's words under its key), and each name as a function. */
export function moduleBinding(name, ...rest) {
  try { return binding(name, ...rest); }
  catch (e) { e.message=`${name}'s exact.json: ${e.message}`; throw e; }
}

function binding(name, declaration, implementations, dom=()=>[], members={}, target=null) {
  const imported=declaration.kind==='implementation' ? `owner: ${JSON.stringify(name)}, ` : '';
  const owner=declaration.kind==='implementation' ? String(declaration.implements).replace(/@[^@]*$/,'') : name;
  const extension=owner.split('/').at(-1), lines=[`// Generated by the bake from ${name}'s exact.json (LLP 1133.002 D13). Never edited.`];
  const shapes={...declaration.shapes};
  for (const i of implementations) Object.assign(shapes,i.shapes ?? {});
  const written=new Set(); /* a member's types: its interface's shapes, which data code writes (LLP 1133.014 D10 item 1) */ for (const m of Object.values(members).flat()) for (const [shape,fields] of Object.entries(m.shapes)) if (!shapes[shape]) { shapes[shape]=fields; written.add(shape); }
  const pathless=(t)=>t && typeof t==='object' ? (t.type==='path' ? (t.optional ? 'option<string>' : 'string') : t.type) : t;
  const unwrapped=(t)=>String(pathless(t) ?? '').trim().replace(/^option<(.*)>$/,'$1').replace(/\[\]$/,'').replace(/^option<(.*)>$/,'$1');
  const shapesIn = (types) => {
    const used = new Set();
    function visit(type) {
      const name = unwrapped(type);
      if (!shapes[name] || used.has(name)) return;
      used.add(name);
      Object.values(shapes[name]).forEach(visit);
    }
    types.forEach(visit);
    return used;
  };
  const entries = declaration.names ?? [];
  const outputs = shapesIn(entries.flatMap(e => [e.answers?.else ?? e.answers, ...(e.args ?? [])]));
  for (const shape of shapesIn(entries.flatMap(e => Object.values(e.options ?? {})))) {
    if (!outputs.has(shape)) written.add(shape);
  }
  // A shape keyed by string (`{"record": {key: type}}`) is a class, as the web's `ClipboardItem` is (LLP 1133.006 D8 item 1).
  const keyed=(t)=>{ const f=shapes[String(t ?? '').trim().replace(/\[\]$/,'')]; return f && Object.keys(f).length===1 && f.record && typeof f.record==='object' ? f.record : null; };
  for (const [shape,fields] of Object.entries(shapes)) {
    // On a target none of the interface's implementations names, `supports` answers false (LLP 1133.006 D7).
    if (keyed(shape)) {
      const writers = entries.filter(e => e.send && Object.values(e.options ?? {}).some(t => unwrapped(t) === shape));
      const writable = !writers.length || writers.some(e => !e.substitute?.unsupported?.includes(target));
      const here = !target || (writable && implementations.some(i => i.targets?.includes(target)));
      const supported = here ? Object.keys(fields.record).filter(k => !fields.record[k]?.targets || fields.record[k].targets.includes(target)) : [];
      lines.push(...keyedClass(shape,fields.record,outputs.has(shape),supported));
      continue;
    }
    lines.push(`export interface ${shape} {`, ...Object.entries(fields).map(([f,t])=>`  ${f}${written.has(shape) && /^option<.*>$/.test(String(t).trim()) ? '?' : ''}: ${moduleType(t)};`), '}');
  }
  const anyKeyed=Object.keys(shapes).some(s=>keyed(s));
  // The DOM dictionaries passed whole (`json<T>`): what the names, the shapes and the platforms' words name that no
  // shape declares.
  const typeOf=(t)=>t && typeof t==='object' ? (typeof t.type==='string' ? t.type : t.else) : t;
  const types=[...(declaration.names ?? []).flatMap(e=>[typeOf(e.answers),...Object.values(e.options ?? {}).map(typeOf)]),
    ...Object.values(shapes).flatMap(f=>Object.values(f).map(typeOf)),
    ...implementations.flatMap(i=>Object.values(i.options ?? {}).flatMap(w=>Object.values(w ?? {}).map(typeOf)))];
  const dictionaries=new Set(types.flatMap(jsonNames).filter(n=>!shapes[n]));
  if (dictionaries.size) lines.push(...dom([...dictionaries]));
  // A path option is a string; a bounded one (`{"type", "min", …}`) is its `type`.
  const optional=(t)=>{ t=pathless(t); const m=/^option<(.*)>$/.exec(String(t).trim()); return m ? ['?',moduleType(m[1])] : ['',moduleType(t)]; };
  // Bytes cross the seam as `{"base64": …}` (LLP 1133.035 D2): a binding whose names carry any encodes its
  // arguments' bytes, and decodes the answers of the names whose answers carry them.
  const carries=(t,either,seen=new Set())=>{ const n=unwrapped(t); if (n==='bytes' || (either && n==='string|bytes')) return true;
    const fields=shapes[n]; if (!fields || seen.has(n)) return false; seen.add(n); return Object.values(fields).some(f=>carries(f,either,seen)); };
  const answersOf=(e)=>e.answers && typeof e.answers==='object' ? e.answers.else : e.answers;
  const wired=(declaration.names ?? []).some(e=>!e.event && [answersOf(e),...Object.values(e.options ?? {})].some(t=>carries(t,true) || Object.values(keyed(t) ?? {}).some(k=>k?.or==='bytes')));
  for (const entry of declaration.names ?? []) {
    // An event is the root's to hear, never data code's (LLP 1133.004 §11).
    if (entry.event) continue;
    const fn=entry.source ?? entry.send, type=fn[0].toUpperCase()+fn.slice(1)+'Options';
    // A name with members takes any one of its options, as Credential Management's dictionary does (LLP 1133.014 D1).
    const extended=(members[fn] ?? []).length>0, fields=[...Object.entries(entry.options ?? {}).map(([f,t])=>{ const [q,ts]=optional(t); return `  ${f}${extended ? '?' : q}: ${ts};`; }), ...(members[fn] ?? []).map(m=>`  ${m.option}?: ${m.type};`)];
    for (const i of implementations) {
      const words=i.options?.[fn];
      if (words && Object.keys(words).length) fields.push(`  ${i.platform}?: { ${Object.entries(words).map(([w,t])=>`${w}?: ${moduleType(t)}`).join('; ')} };`);
    }
    lines.push(`export interface ${type} {`, ...fields, '}');
    // An answer typed by an argument (LLP 1133.016 D15 item 4) is `else` in data code, whose constraint is a schema.
    const answers=entry.answers && typeof entry.answers==='object' ? entry.answers.else : entry.answers;
    const required=!extended && Object.values(entry.options ?? {}).some(t=>!/^option</.test(String(pathless(t)).trim()));
    const verb=entry.source ? 'source' : 'send';
    // A send that answers nothing resolves `undefined` (LLP 1133.004 D5).
    const keyedList = typeof answers === 'string' && answers.endsWith('[]') && keyed(answers);
    const itemShape = keyedList && answers.slice(0, -2);
    const resultType = keyedList ? `${itemShape}<${itemShape}Result>[]` : moduleType(answers);
    const promised=entry.answers===null ? 'void' : [resultType,...(members[fn] ?? []).map(m=>m.answers)].join(' | ');
    const decoded=wired && carries(answers,false) ? ', true' : '';
    // Positional parameters (`params`), and a call that takes keyed shapes or is one of a `sequence` (LLP 1133.006 D8
    // item 1, D2): its order is taken when it is made, its views' bytes copied then, its promised data awaited after.
    const params=Array.isArray(entry.params) ? entry.params : null;
    const positional = params?.map(p => { const [q,ts] = optional(entry.options[p]); return `${p}${q}: ${ts}`; });
    const platformOptions = params && implementations.some(i => Object.keys(i.options?.[fn] ?? {}).length);
    if (platformOptions) {
      const keys = params.map(p => JSON.stringify(p)).join(' | ') || 'never';
      positional.push(`options: Omit<${type}, ${keys}> = {}`);
    }
    const signature = positional ? positional.join(', ') : `options: ${type}${required ? '' : ' = {}'}`;
    const args = params ? `{ ${platformOptions ? '...options, ' : ''}${params.join(', ')} }` : 'options';
    const body=`{ extension: ${JSON.stringify(extension)}, ${imported}${verb}: ${JSON.stringify(fn)}, args: ${args} }`;
    const takesKeyed=Object.values(entry.options ?? {}).some(t=>keyed(pathless(t)));
    // A target the send does not support keeps the host's NotSupportedError: its record keys and size limits say
    // nothing of it (LLP 1133.004 D5). The precondition is still validated at bake time (`precondition` throws).
    const checked=entry.precondition===undefined ? '' : precondition(entry, declaration, extension, imported, keyed, target);
    const implTargets=declaration.kind==='implementation' && Array.isArray(declaration.targets) ? declaration.targets : null;
    const unsupported=Array.isArray(entry.substitute?.unsupported) ? entry.substitute.unsupported : [];
    const absentHere=entry.answers===null && !!target && (unsupported.includes(target) || (implTargets!==null && !implTargets.includes(target)));
    const absentSpec=entry.answers===null && !target && (unsupported.length || implTargets!==null) ? JSON.stringify({ unsupported, targets: implTargets }) : null;
    const pre=entry.substitute?.unsupported?.includes(target) || !checked ? '' : checked;
    const orderedArgs=[JSON.stringify(entry.sequence ?? null), body, ...(wired ? [decoded ? 'true' : 'false'] : []), ...(pre || absentSpec ? [pre || 'undefined'] : []), ...(absentSpec ? [absentSpec] : [])];
    const made=absentHere ? `absentCall(${body}${wired ? ', false' : ''})` : takesKeyed || entry.sequence ? `ordered(${orderedArgs.join(', ')})` : `call(${body}${decoded})`;
    const result = keyedList ? `.then((items: ${itemShape}Result[]) => items.map(item => new ${itemShape}<${itemShape}Result>(Object.fromEntries(Object.entries(item).filter(([, v]) => v != null)))))` : entry.answers === null ? '.then(() => undefined)' : '';
    lines.push(`export function ${fn}(${signature}): Promise<${promised}> {`,
      `  return ${made}${result};`, '}');
    // The synchronous form (LLP 1133.002 D14): inside an answer, where the host has a synchronous path to the module.
    if (entry.sync?.name) lines.push(`export function ${entry.sync.name}(options: ${type}${required ? '' : ' = {}'}): ${moduleType(answers)} {`,
      `  return callNow({ extension: ${JSON.stringify(extension)}, ${imported}sync: ${JSON.stringify(entry.sync.name)}, args: options });`, '}');
  }
  if (wired) lines.push(
    'const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";',
    'function toWire(v: any): any {',
    '  if (v instanceof ArrayBuffer) v = new Uint8Array(v);',
    '  else if (ArrayBuffer.isView(v) && !(v instanceof Uint8Array)) v = new Uint8Array(v.buffer, v.byteOffset, v.byteLength);',
    '  if (v instanceof Uint8Array) {',
    '    let s = "";',
    '    for (let i = 0; i < v.length; i += 3) {',
    '      const n = (v[i] << 16) | ((v[i + 1] ?? 0) << 8) | (v[i + 2] ?? 0);',
    '      s += B64[n >> 18 & 63] + B64[n >> 12 & 63] + (i + 1 < v.length ? B64[n >> 6 & 63] : "=") + (i + 2 < v.length ? B64[n & 63] : "=");',
    '    }',
    '    return { base64: s };',
    '  }',
    '  if (Array.isArray(v)) return v.map(toWire);',
    '  if (v && typeof v === "object") { const o: any = {}; for (const k of Object.keys(v)) o[k] = toWire(v[k]); return o; }',
    '  return v;',
    '}',
    'function fromWire(v: any): any {',
    '  if (Array.isArray(v)) return v.map(fromWire);',
    '  if (!v || typeof v !== "object") return v;',
    '  const keys = Object.keys(v);',
    '  if (keys.length === 1 && typeof v.base64 === "string") {',
    '    const s = v.base64.replace(/=+$/, ""), out = new Uint8Array(Math.floor(s.length * 3 / 4));',
    '    let bits = 0, n = 0, at = 0;',
    '    for (const c of s) { n = (n << 6) | B64.indexOf(c); bits += 6; if (bits >= 8) { bits -= 8; out[at++] = (n >> bits) & 255; } }',
    '    return out;',
    '  }',
    '  const o: any = {}; for (const k of keys) o[k] = fromWire(v[k]); return o;',
    '}');
  const clipboardOrdering = (target === 'android' || target === null) && extension === 'clipboard';
  const anyAbsentCall = (declaration.names ?? []).some(e => e.answers === null && !e.event && (
    (!!target && (!!e.substitute?.unsupported?.includes(target) || (declaration.kind === 'implementation' && Array.isArray(declaration.targets) && !declaration.targets.includes(target))))
    || (!target && ((e.substitute?.unsupported?.length ?? 0) > 0 || (declaration.kind === 'implementation' && Array.isArray(declaration.targets))))
  ));
  if (anyKeyed || (declaration.names ?? []).some(e=>e.sequence) || anyAbsentCall) lines.push(...ORDERED(shapes,keyed,wired,extension,declaration.names ?? [],clipboardOrdering));
  lines.push(
    'function wireBody(body: { extension: string; owner?: string; source?: string; send?: string; args: unknown }): string {',
    '  const nonFinite: string[] = [];',
    '  let args: unknown = null;',
    '  const text = JSON.stringify(body, function(this: any, k: string, v: any) {',
    '    if (this === body && k === "args") args = v && typeof v === "object" && !Array.isArray(v) ? v : null;',
    '    else if (this === args && k && typeof v === "number" && !Number.isFinite(v)) nonFinite.push(k);',
    '    return v;',
    '  });',
    '  return nonFinite.length ? `${text.slice(0, -1)},"exact:nonFinite":${JSON.stringify(nonFinite)}}` : text;',
    '}',
    `function call(body: { extension: string; owner?: string; source?: string; send?: string; args: unknown }${wired ? ', bytes = false' : ''}): Promise<any> {`,
    ...(wired ? ['  body = { ...body, args: toWire(body.args) };'] : []),
    '  const name = `${body.extension}.${body.source ?? body.send}`;',
    '  const via = (globalThis as any).__exact_module;',
    `  const answer: Promise<any> = via ? via(body) : fetch("exact-native:", { method: "POST", body: wireBody(body), exactIndependentHttp: { maxResponseBytes: ${extension === 'clipboard' ? '(body.send === "read" || body.send === "readText") ? 8388608 : 1048576' : '1048576'} } } as any)`,
    '    .then((r: any) => r.text().then((t: string) => {',
    '      if (r.status === 200) return JSON.parse(t);',
    '      if (r.status === 500 && r.headers?.get("content-type")?.split(";", 1)[0].trim().toLowerCase() === "application/json") {',
    '        let refusal; try { refusal = JSON.parse(t); } catch {}',
    '        answered(refusal, name);',
    '      }',
    '      throw failed(t || "the module did not answer", "UnknownError");',
    '    }));',
    wired ? '  return answer.then((v: any) => { const a = answered(v, name); return bytes ? fromWire(a) : a; });'
      : '  return answer.then((v: any) => answered(v, name));',
    '}',
    'function callNow(body: { extension: string; owner?: string; sync: string; args: unknown }): any {',
    '  const now = (globalThis as any).__exact_module_sync;',
    '  let v: any;',
    '  try { v = now ? now(body) : { error: "NotSupportedError" }; }',
    '  catch (e: any) { throw failed(`${body.extension}.${body.sync}: ${e?.message ?? e}`, "NotSupportedError"); }',
    '  return answered(v, `${body.extension}.${body.sync}`);',
    '}',
    // A module's error (LLP 1133.006 D8 item 2): a `DOMException` of its name where the runtime has one, else an
    // `Error` of that name, with the code as `code` and each platform's own detail (LLP 1133.011 D1).
    'function answered(v: any, name: string): any {',
    '  const keys = v && typeof v === "object" && !Array.isArray(v) ? Object.keys(v) : [];',
    '  if (typeof v?.error === "string" && keys.every(k => ["error", "message", "apple", "android"].includes(k))) {',
    '    const message = v.message ? `${name}: ${v.error}: ${v.message}` : `${name}: ${v.error}`;',
    '    const e: any = typeof DOMException === "function" ? new DOMException(message, v.error) : Object.assign(new Error(message), { name: v.error });',
    '    Object.defineProperty(e, "code", { value: v.error, enumerable: true });',
    '    if (v.apple) e.apple = v.apple;',
    '    if (v.android) e.android = v.android;',
    '    throw e;',
    '  }',
    '  return v;',
    '}',
    'function failed(message: string, name: string): Error {',
    '  const D = (globalThis as any).DOMException;',
    '  return D ? new D(message, name) : Object.assign(new Error(message), { name });',
    '}', '');
  // The web's objects (LLP 1133.011 D10 item 3): each group's members, a declared name or a source's field.
  for (const [group,members] of Object.entries(declaration.groups ?? {})) {
    const entries=Array.isArray(members) ? members.map(m=>[m,m]) : Object.entries(members);
    const body=entries.map(([member,of])=>typeof of==='string' ? `  ${member}: ${of},`
      : `  ${member}: (): Promise<boolean> => ${of.over}().then(v => (v as any)?.${of.field} === true),`);
    lines.push(`export const ${group} = {`, ...body, '};');
  }
  return lines.join('\n');
}

/** A keyed shape's class (LLP 1133.006 D8 item 1), built as the Clipboard API's `ClipboardItem` is: a record of
 * type to data, `types` its keys in order, and a static `supports` answered from the declaration, and false where
 * the build's target has no implementation or the key excludes that target. A key that
 * takes a path or bytes (`{"type": "path", "or": "bytes"}`) takes an `app:/` path, an `ArrayBuffer` or a view;
 * any key takes a promise of its data. */
function keyedClass(shape, keys, returned, supported) {
  const one=(t)=>t && typeof t==='object' && t.type==='path' ? (t.or==='bytes' ? 'string | ArrayBuffer | ArrayBufferView' : 'string') : moduleType(t);
  const fields=Object.entries(keys).map(([k,t])=>`  ${JSON.stringify(k)}?: ${one(t)} | PromiseLike<${one(t)}>;`);
  return [`export interface ${shape}Data {`, ...fields, '  [type: string]: unknown;', '}',
    ...(returned ? [`export type ${shape}Result = Record<string, ${[...new Set(Object.values(keys).map(t => moduleType(t)))].join(' | ')}>;`] : []),
    `export class ${shape}${returned ? `<Data extends ${shape}Data = ${shape}Data>` : ''} {`,
    '  readonly types: readonly string[];',
    `  constructor(items: ${returned ? 'Data' : shape+'Data'}) {`,
    `    const types = Object.keys(items ?? {});`,
    `    if (!types.length) throw new TypeError("${shape}: an empty dictionary");`,
    `    this.types = Object.freeze(types);`,
    `    KEYED.set(this, { shape: ${JSON.stringify(shape)}, items: { ...items } });`,
    '  }',
    ...(returned ? [
    '  async getType<K extends string>(type: K): Promise<Awaited<Data[K]>> {',
    '    if (!this.types.includes(type)) throw failed(`No representation for ${type}`, "NotFoundError");',
    '    return await KEYED.get(this)!.items[type] as Awaited<Data[K]>;',
    '  }',
    ] : []),
    `  static supports(type: string): boolean { return ${supported.length ? JSON.stringify(supported) : '([] as string[])'}.includes(type); }`,
    '}'];
}

/** A `sequence` send's precondition (LLP 1133.006 D2, D8; expo/exact#1588): what a call may hold, `{types,
 * promised}`, decided when the call is made and before it takes its place. A bake that knows its target answers it
 * here: `types` are the call's record keys whose `targets` admit the target, `promised` the source substitute's for
 * the target. A bake serving several hosts asks the source's synchronous form when the call is made
 * (`preconditionNow`). */
function precondition(entry, declaration, extension, imported, keyed, target) {
  const source=(declaration.names ?? []).find(e=>e.source===entry.precondition);
  const fields=source && declaration.shapes?.[String(source.answers)];
  // What the Contract check accepts (contract/cli/src/declaration/precondition.rs): a non-empty `sequence`, one option
  // of a keyed record shape (`"record"` an object), and a source with a non-empty synchronous name, no options, an
  // answer of types and promised, and implementation targets, where it names them, that are a non-empty list.
  const records=Object.values(entry.options ?? {}).map(t=>keyed(t && typeof t==='object' ? t.type : t)).filter(r=>r && !Array.isArray(r));
  const natives=source?.substitute?.implementationTargets;
  const nativesOk=natives==null || (Array.isArray(natives) && natives.length>0 && natives.every(t=>typeof t==='string'));
  if (typeof entry.sequence!=='string' || !entry.sequence || records.length!==1 || typeof source?.sync?.name!=='string' || !source.sync.name || !nativesOk || Object.keys(source.options ?? {}).length || fields?.types!=='string[]' || fields?.promised!=='bool')
    throw new Error(`${entry.send ?? entry.source}'s precondition ${JSON.stringify(entry.precondition)} needs a sequence, one keyed option, and a source of this interface with a synchronous form, no options, an answer of types and promised and, if it names them, some implementation targets`);
  const record=records[0];
  // A target's answer is its entry laid over the default, as the runner answers it (runner/src/runner/modules.rs
  // `value_of`, `admit::overlay`: an object field merges, any other field replaces).
  const overlay=(base, over)=>{
    if (!over || typeof over!=='object' || Array.isArray(over) || !base || typeof base!=='object' || Array.isArray(base)) return over===undefined ? base : over;
    const out={ ...base };
    for (const [k, v] of Object.entries(over)) out[k]=overlay(base[k], v);
    return out;
  };
  const answerOf=(t)=>overlay(source.substitute?.default ?? {}, source.substitute?.targets?.[t]) ?? {};
  // The answers of the targets that answer natively: where the host cannot be asked, it may be one of them.
  const answers=Array.isArray(natives) ? natives.map(answerOf)
    : [source.substitute?.default ?? {}, ...Object.keys(source.substitute?.targets ?? {}).map(answerOf)];
  if (target) {
    const promised=answerOf(target).promised ?? true;
    const types=Object.keys(record).filter(k=>!record[k]?.targets || record[k].targets.includes(target));
    return `() => (${JSON.stringify({ types, promised })})`;
  }
  // Where the host cannot be asked: what every one of those answers admits.
  const closed={ types: Object.keys(record).filter(k=>answers.every(a=>!Array.isArray(a.types) || a.types.includes(k))), promised: answers.every(a=>a.promised!==false) };
  return `() => preconditionNow({ extension: ${JSON.stringify(extension)}, ${imported}sync: ${JSON.stringify(source.sync.name)}, args: {} }, ${JSON.stringify(closed)})`;
}

/** The calls taken in order (LLP 1133.006 D2): a call of a `sequence` supersedes the one before it that has not
 * gone to the module, which rejects `AbortError`; a keyed shape's data is read at the call (its views' bytes
 * copied) and awaited after, each key's bytes or text held to its `maxBytes`, and so is an option's. What is given
 * at once is held to its bounds before the call takes its place, so a call refused then supersedes nothing; the
 * settled call is held to the native module request's 4 MiB, its bytes counted as base64 (D2). */
function ORDERED(shapes, keyed, wired, extension, names, clipboardOrdering = false) {
  const most=(entries)=>Object.fromEntries(entries.filter(([,t])=>t?.maxBytes).map(([k,t])=>[k,t.maxBytes]));
  const bounds=Object.fromEntries(Object.keys(shapes).filter(s=>keyed(s)).map(s=>[s,most(Object.entries(keyed(s)))]));
  const pathKeys=Object.fromEntries(Object.keys(shapes).filter(s=>keyed(s)).map(s=>[s,Object.entries(keyed(s)).filter(([,t])=>t?.type==='path').map(([k])=>k)]).filter(([,ks])=>ks.length));
  const options=Object.fromEntries(names.filter(e=>!e.event).map(e=>[`${extension}.${e.send ?? e.source}`,most(Object.entries(e.options ?? {}))]).filter(([,b])=>Object.keys(b).length));
  return [
    // One registry for every binding: an interface's keyed value passed to its implementation's call keeps its data.
    'const KEYED: WeakMap<object, { shape: string; items: Record<string, unknown> }> = ((globalThis as any).__exact_keyed ??= new WeakMap());',
    `const BOUNDS: Record<string, Record<string, number>> = ${JSON.stringify(bounds)};`,
    `const OPTION_BOUNDS: Record<string, Record<string, number>> = ${JSON.stringify(options)};`,
    // The host's bound counts the request's grants, URL and headers beside the body: they are left 64 KiB.
    'const MOST_REQUEST = 4 * 1024 * 1024 - 64 * 1024;',
    'const ENCODER = typeof (globalThis as any).TextEncoder === "function" ? new (globalThis as any).TextEncoder() : null;',
    // A surrogate pair is 4 bytes; a lone surrogate is U+FFFD's 3, as TextEncoder writes it, and the unit after it counts alone.
    'function utf8(s: string): number {',
    '  if (!s.length) return 0;',
    '  if (ENCODER) { try { return ENCODER.encode(s).length; } catch {} }',
    '  let bytes = 0;',
    '  for (let i = 0; i < s.length; i++) {',
    '    const c = s.charCodeAt(i);',
    '    if (c >= 0xd800 && c <= 0xdbff) {',
    '      const next = s.charCodeAt(i + 1);',
    '      if (next >= 0xdc00 && next <= 0xdfff) { bytes += 4; i++; continue; }',
    '    }',
    '    bytes += c < 0x80 ? 1 : c < 0x800 ? 2 : 3;',
    '  }',
    '  return bytes;',
    '}',
    'const sizeOf = (d: any): number => d instanceof Uint8Array ? d.length : typeof d === "string" ? utf8(d) : 0;',
    'const over = (name: string, t: string, d: any, size: number, most: number) => failed(`${name}: ${t} is ${size} bytes, over ${most}${typeof d === "string" ? "" : ": pass an app:/ path"}`, "DataError");',
    '/** What is given now, held to its bounds; a promise is held when it resolves (`settled`). */',
    'function bounded(v: any, name: string): void {',
    '  for (const [o, most] of Object.entries(OPTION_BOUNDS[name] ?? {})) { const d = v?.[o]; if (d != null && typeof d.then !== "function") { const n = sizeOf(d); if (n > most) throw over(name, o, d, n, most); } }',
    '  const each = (x: any): void => {',
    '    if (Array.isArray(x)) return x.forEach(each);',
    '    if (!x || typeof x !== "object" || x instanceof Uint8Array) return;',
    '    if (typeof x.keyed !== "string") return Object.values(x).forEach(each);',
    '    const most = BOUNDS[x.keyed] ?? {};',
    '    for (const t of Object.keys(x.items)) { const d = x.items[t]; if (d != null && typeof d.then !== "function" && most[t] != null) { const n = sizeOf(d); if (n > most[t]) throw over(name, t, d, n, most[t]); } }',
    '  };',
    '  each(v);',
    '}',
    '/** The settled call, unless its request, as the host measures it (the body\'s JSON, escapes and base64 included), is over the bound. */',
    'function sendable(a: any, name: string, body: object): any {',
    `  if (utf8(JSON.stringify({ ...body, args: ${wired ? 'toWire(a)' : 'a'} })) > MOST_REQUEST) throw failed(\`\${name}: the call is over the 4 MiB a module request carries: pass an image by its app:/ path\`, "DataError");`,
    '  return a;',
    '}',
    'const LATEST: Record<string, number> = {}, SUPERSEDE: Record<string, (() => void) | undefined> = {};',
    'function copied(v: any): any {',
    '  if (v instanceof ArrayBuffer) return new Uint8Array(v.slice(0));',
    '  if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer.slice(v.byteOffset, v.byteOffset + v.byteLength));',
    '  return v;',
    '}',
    'function taken(v: any): any {',
    '  const k = v && typeof v === "object" ? KEYED.get(v) : undefined;',
    '  if (k) { const items: any = {}; for (const t of Object.keys(k.items)) items[t] = copied(k.items[t]); return { keyed: k.shape, items }; }',
    '  if (Array.isArray(v)) return v.map(taken);',
    '  if (v && typeof v === "object" && !ArrayBuffer.isView(v) && !(v instanceof ArrayBuffer)) { const o: any = {}; for (const f of Object.keys(v)) o[f] = taken(v[f]); return o; }',
    '  return copied(v);',
    '}',
    'async function settled(v: any, name: string): Promise<any> {',
    '  if (Array.isArray(v)) return Promise.all(v.map(x => settled(x, name)));',
    '  if (v && typeof v === "object" && typeof v.keyed === "string" && v.items) {',
    '    const out: any = {}, most = BOUNDS[v.keyed] ?? {};',
    '    for (const t of Object.keys(v.items)) {',
    '      let d: any;',
    '      try { d = copied(await v.items[t]); } catch (e: any) { throw failed(`${name}: the data for ${t} was refused: ${e?.message ?? e}`, "NotAllowedError"); }',
    '      if (most[t] != null) { const n = sizeOf(d); if (n > most[t]) throw over(name, t, d, n, most[t]); }',
    '      out[t] = d;',
    '    }',
    '    return out;',
    '  }',
    '  if (v && typeof v === "object" && !(v instanceof Uint8Array)) { const o: any = {}; for (const f of Object.keys(v)) o[f] = await settled(v[f], name); return o; }',
    '  return v;',
    '}',
    '// The door\'s refusal where the host installs no synchronous call at all (js/src/door.rs), word for word.',
    'const NO_SYNCHRONOUS_CALL = "NotSupportedError: no app native module is installed for native.call";',
    '/** A precondition asked of the host when the call is made, by a bake serving several hosts. In a browser, with no',
    ' * sync global, and where the host has no synchronous call at all (a painted desktop), the host is not one a',
    ' * precondition restricts, and nothing is refused. Any other failure (outside an answer, in background work, an',
    ' * error or a malformed answer) refuses what the answers of the source\'s implementation targets refuse (`closed`). */',
    'function preconditionNow(body: { extension: string; owner?: string; sync: string; args: unknown }, closed: { types: string[]; promised: boolean }): any {',
    '  const g = globalThis as any;',
    '  if (typeof g.document === "object" || typeof g.WorkerGlobalScope === "function") return null;',
    '  if (typeof g.__exact_module_sync !== "function") return null;',
    '  let v: any;',
    '  try { v = g.__exact_module_sync(body); }',
    '  catch (e: any) {',
    '    const why = String(e?.message ?? e);',
    '    if (why === NO_SYNCHRONOUS_CALL) return null;',
    '    return { ...closed, why };',
    '  }',
    '  if (v && Array.isArray(v.types) && v.types.every((t: unknown) => typeof t === "string") && typeof v.promised === "boolean") return v;',
    '  return { ...closed, why: `${body.extension}.${body.sync} answered ${JSON.stringify(v)}` };',
    '}',
    '/** The call refused by its precondition\'s answer: every type of the whole call first, before any value is read,',
    ' * then promised data. */',
    'function admitted(args: any, answer: any, name: string): void {',
    '  if (!answer) return;',
    '  const items: Record<string, unknown>[] = [];',
    '  const each = (x: any): void => {',
    '    if (Array.isArray(x)) return x.forEach(each);',
    '    if (!x || typeof x !== "object" || x instanceof Uint8Array) return;',
    '    if (typeof x.keyed !== "string") return Object.values(x).forEach(each);',
    '    items.push(x.items);',
    '  };',
    '  each(args);',
    '  const why = answer.why ? ` (a development build serving several hosts could not ask this one: ${answer.why})` : "";',
    '  const type = items.flatMap(i => Object.keys(i)).find(t => !answer.types.includes(t));',
    '  if (type !== undefined) answered({ error: "NotAllowedError", message: `Type ${type} not supported on write.${why}` }, name);',
    '  const promised = items.some(i => Object.values(i).some((d: any) => d != null && typeof d.then === "function"));',
    '  if (promised && !answer.promised) answered({ error: "NotSupportedError", message: `data given as a promise is not written on this host yet${why}` }, name);',
    '}',
    ...(clipboardOrdering ? [
      `const PATH_KEYS: Record<string, string[]> = ${JSON.stringify(pathKeys)};`,
      'const SKIP_ORDER = Symbol("skip-order");',
      'function hasPromise(v: any): boolean {',
      '  if (Array.isArray(v)) return v.some(hasPromise);',
      '  if (!v || typeof v !== "object" || v instanceof Uint8Array) return false;',
      '  if (typeof v.keyed === "string" && v.items) return Object.values(v.items).some((d: any) => d != null && typeof d.then === "function");',
      '  return Object.values(v).some(hasPromise);',
      '}',
      'function resolvedPaths(v: any, out: string[] = []): string[] {',
      '  if (Array.isArray(v)) { v.forEach(x => resolvedPaths(x, out)); return out; }',
      '  if (!v || typeof v !== "object" || v instanceof Uint8Array) return out;',
      '  if (typeof v.keyed === "string" && v.items) {',
      '    for (const k of PATH_KEYS[v.keyed] ?? []) { const d = v.items[k]; if (typeof d === "string") out.push(d); }',
      '    return out;',
      '  }',
      '  Object.values(v).forEach(x => resolvedPaths(x, out));',
      '  return out;',
      '}',
      'function unwrapSync(v: any, stripPromises: boolean): any {',
      '  if (Array.isArray(v)) return v.map(x => unwrapSync(x, stripPromises));',
      '  if (!v || typeof v !== "object" || v instanceof Uint8Array) return v;',
      '  if (typeof v.keyed === "string" && v.items) {',
      '    const out: any = {};',
      '    for (const k of Object.keys(v.items)) { const d = v.items[k]; out[k] = stripPromises && d != null && typeof d.then === "function" ? "" : d; }',
      '    return out;',
      '  }',
      '  const out: any = {}; for (const k of Object.keys(v)) out[k] = unwrapSync(v[k], stripPromises); return out;',
      '}',
      'function clipboardShapeAdmitted(send: string | undefined, args: any): boolean {',
      '  if (send === "writeText") return typeof args?.data === "string";',
      '  if (send !== "write") return true;',
      '  if (!Array.isArray(args?.data) || args.data.length !== 1) return false;',
      '  const item = args.data[0];',
      '  if (!item || typeof item.keyed !== "string" || !item.items) return false;',
      '  const keys = Object.keys(item.items);',
      '  if (!keys.length) return false;',
      '  for (const k of keys) {',
      '    const d = item.items[k];',
      '    if (d != null && typeof d.then === "function") continue;',
      '    if ((k === "text/plain" || k === "text/html") && typeof d !== "string") return false;',
      '    if (k === "image/png" && typeof d !== "string" && !(d instanceof Uint8Array)) return false;',
      '  }',
      '  return true;',
      '}',
      '/** Reserve an Android clipboard write sequence ticket before awaiting promised data (LLP 1133.006 D2). */',
      'function clipboardOrder(waiting: boolean, paths: string[]): string | symbol | null {',
      '  const g = globalThis as any;',
      '  if (typeof g.document === "object" || typeof g.WorkerGlobalScope === "function") return null;',
      '  if (typeof g.__exact_module_sync !== "function") return null;',
      '  let v: any;',
      '  try { v = g.__exact_module_sync({ extension: "clipboard", sync: "writeOrder", args: { waiting, paths } }); }',
      '  catch { return null; }',
      '  if (v && v.skip === true) return SKIP_ORDER;',
      '  return v && typeof v.order === "string" && v.order.length ? v.order : null;',
      '}',
      'function clipboardOrderCurrent(order: string): boolean {',
      '  const g = globalThis as any;',
      '  if (typeof g.__exact_module_sync !== "function") return true;',
      '  try {',
      '    const v = g.__exact_module_sync({ extension: "clipboard", sync: "writeOrder", args: { order } });',
      '    if (v && typeof v.current === "boolean") return v.current;',
      '  } catch {}',
      '  return true;',
      '}',
      'function watchClipboardOrder(order: string, onSuperseded: () => void): () => void {',
      '  const g = globalThis as any;',
      '  if (typeof g.__exact_sequence_watch === "function") {',
      '    return g.__exact_sequence_watch("clipboard:write", (latest: string) => { if (latest !== order) onSuperseded(); });',
      '  }',
      '  return () => {};',
      '}',
    ] : []),
    'function unwrapAbsent(v: any): any {',
    '  if (v == null) return v;',
    '  if (typeof v === "string") return utf8(v) > MOST_REQUEST ? "" : v;',
    '  if (v instanceof Uint8Array || v instanceof ArrayBuffer || ArrayBuffer.isView(v) || typeof v.then === "function") return null;',
    '  if (Array.isArray(v)) return v.map(unwrapAbsent);',
    '  if (typeof v === "object") {',
    '    const k = KEYED.get(v);',
    '    const items = k ? k.items : typeof v.keyed === "string" && v.items ? v.items : null;',
    '    if (items) { const o: any = {}; for (const t of Object.keys(items)) { const d = items[t]; if (typeof d === "string" && utf8(d) <= MOST_REQUEST) o[t] = d; } return o; }',
    '    const o: any = {}; for (const f of Object.keys(v)) o[f] = unwrapAbsent(v[f]); return o;',
    '  }',
    '  return v;',
    '}',
    `function absentCall(body: { extension: string; owner?: string; send?: string; source?: string; args: unknown }${wired ? ', bytes = false' : ''}): Promise<any> {`,
    `  return call({ ...body, args: unwrapAbsent(body.args) }${wired ? ', bytes' : ''});`,
    '}',
    'let CACHED_TARGET: string | null | undefined;',
    'function hostTargetSync(): string | null {',
    '  if (CACHED_TARGET !== undefined) return CACHED_TARGET;',
    '  const g = globalThis as any;',
    '  if (typeof g.document === "object" || typeof g.WorkerGlobalScope === "function") return (CACHED_TARGET = "web");',
    '  if (typeof g.__exact_module_sync === "function") {',
    '    try { const t = g.__exact_module_sync({ extension: "exact", sync: "target", args: {} }); if (typeof t === "string" && t) return (CACHED_TARGET = t); } catch {}',
    '  }',
    '  return null;',
    '}',
    'function hostTargetAsync(): Promise<string | null> {',
    '  const sync = hostTargetSync();',
    '  if (sync !== null) return Promise.resolve(sync);',
    '  const via = (globalThis as any).__exact_module;',
    '  if (via) return Promise.resolve(null);',
    '  return fetch("exact-native:", { method: "POST", body: JSON.stringify({ extension: "exact", query: "target" }) } as any)',
    '    .then((r: any) => r.status === 200 ? r.text().then((t: string) => { const v = JSON.parse(t); return typeof v === "string" ? (CACHED_TARGET = v) : null; }) : null)',
    '    .catch(() => null);',
    '}',
    'function matchesAbsent(target: string | null, spec?: { unsupported: string[]; targets: string[] | null }): boolean {',
    '  return !!spec && !!target && (spec.unsupported.includes(target) || (spec.targets !== null && !spec.targets.includes(target)));',
    '}',
    `function ordered(group: string | null, body: { extension: string; owner?: string; send?: string; source?: string; args: unknown }${wired ? ', bytes = false' : ''}, pre?: () => any, absent?: { unsupported: string[]; targets: string[] | null }): Promise<any> {`,
    '  const name = `${body.extension}.${body.send ?? body.source}`, args = taken(body.args);',
    `  if (absent && matchesAbsent(hostTargetSync(), absent)) return absentCall({ ...body, args }${wired ? ', bytes' : ''});`,
    `  const orAbsent = (e: unknown): Promise<any> => !absent ? Promise.reject(e) : hostTargetAsync().then(t => matchesAbsent(t, absent) ? absentCall({ ...body, args }${wired ? ', bytes' : ''}) : Promise.reject(e));`,
    '  try { if (pre) admitted(args, pre(), name); bounded(args, name); } catch (e) { return orAbsent(e); }',
    '  if (group === null) return settled(args, name).then(a => call({ ...body, args: sendable(a, name, body) }' + (wired ? ', bytes' : '') + '), orAbsent);',
    ...(clipboardOrdering ? [
      '  const promised = hasPromise(args);',
      '  if (!promised) {',
      '    try { sendable(unwrapSync(args, false), name, body); } catch (e) { return orAbsent(e); }',
      '  }',
      '  if (!clipboardShapeAdmitted(body.send, args)) {',
      '    return settled(args, name).then(a => call({ ...body, args: sendable(a, name, body) }' + (wired ? ', bytes' : '') + '), orAbsent);',
      '  }',
      '  const order = clipboardOrder(promised, resolvedPaths(args));',
      '  if (order === SKIP_ORDER) {',
      '    return call({ ...body, args: unwrapSync(args, true) }' + (wired ? ', bytes' : '') + ');',
      '  }',
    ] : []),
    '  const n = (LATEST[group] = (LATEST[group] ?? 0) + 1);',
    '  SUPERSEDE[group]?.();',
    '  return new Promise((resolve, reject) => {',
    '    let live = true;',
    '    let releaseWatch: (() => void) | null = null;',
    '    const done = () => { live = false; if (releaseWatch) { const r = releaseWatch; releaseWatch = null; r(); } if (LATEST[group] === n) SUPERSEDE[group] = undefined; };',
    '    const supersede = () => { if (!live) return; done(); reject(failed(`${name}: a later call superseded it`, "AbortError")); };',
    '    SUPERSEDE[group] = supersede;',
    ...(clipboardOrdering ? ['    if (typeof order === "string" && promised) releaseWatch = watchClipboardOrder(order, supersede);'] : []),
    '    settled(args, name).then(a => {',
    '      if (!live) return;',
    '      done();',
    ...(clipboardOrdering ? ['      if (typeof order === "string" && !clipboardOrderCurrent(order)) return reject(failed(`${name}: a later call superseded it`, "AbortError"));'] : []),
    '      let sent: any;',
    '      try { sent = sendable(a, name, body); } catch (e) { orAbsent(e).then(resolve, reject); return; }',
    ...(clipboardOrdering ? ['      if (typeof order === "string") sent = { ...sent, "exact:clipboardOrder": order };'] : []),
    '      call({ ...body, args: sent }' + (wired ? ', bytes' : '') + ').then(resolve, reject);',
    '    }, e => { if (live) { done(); orAbsent(e).then(resolve, reject); } });',
    '  });',
    '}',
  ];
}
