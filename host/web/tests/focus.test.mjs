import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync as readTextFile, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
import {test,expect} from 'bun:test';
import { focusController } from '../navigation/focus.js';
import {createInputHandlers} from '../input-glue.js';
import { serveBuildTree } from '../serve.mjs';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { decodePng } from '../../../scripts/png.mjs';
import { glueDeclarations } from './glue-fixture.mjs';
import { engineTests, need } from '../../../scripts/coverage.mjs';
import { webCompilerFrom } from '../../web-js/module.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const engineTest = await engineTests();
const webGuideTest = need(
  'fixture',
  webCompilerFrom() ? null : 'build the compiler first: cargo build -p exact-web-js',
  { test: engineTest.chromium },
);

engineTest.chromium('Chrome keeps pointer modality beyond a field or empty hit and preserves an unchanged focus ring', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.setViewportSize({width: 400, height: 400});
    await page.setContent('<body style="margin:0"><div style="width:400px;height:300px"><div id="pad" style="width:300px;height:60px"></div><input id="field"><button id="one">One</button><button id="two">Two</button></div>');
    const focused = () => page.evaluate(() => [document.activeElement.id, document.activeElement.matches(':focus-visible')]);
    await page.click('#one');
    await page.keyboard.press('Shift');
    expect(await focused()).toEqual(['one', true]);
    await page.click('#pad');
    await page.focus('#two');
    expect(await focused()).toEqual(['two', false]);
    await page.keyboard.press('Shift');
    await page.mouse.click(390, 390);
    expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
    await page.focus('#one');
    expect(await focused()).toEqual(['one', false]);
    await page.click('#field');
    expect(await focused()).toEqual(['field', true]);
    await page.focus('#two');
    expect(await focused()).toEqual(['two', false]);
    await page.keyboard.press('Shift');
    await page.click('#two');
    expect(await focused()).toEqual(['two', true]);
    await page.focus('#one');
    expect(await focused()).toEqual(['one', true]);
    await page.mouse.move(1, 1);
    await page.focus('#two');
    expect(await focused()).toEqual(['two', true]);
  } finally { await browser.close(); }
});

engineTest.chromium('Chrome focus visibility follows input through canvas fallback and a remounted heading', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.setContent('<input id="field"><canvas id="world" tabindex="0" width="100" height="40"></canvas><button id="hud">HUD</button><button id="open">Open</button>');
    await page.evaluate(() => {
      const world = document.getElementById('world'), open = document.getElementById('open');
      world.addEventListener('pointerdown', e => e.preventDefault());
      document.getElementById('hud').addEventListener('click', () => world.focus());
      const arrive = () => {
        document.getElementById('title')?.remove();
        const title = document.createElement('h2');
        title.tabIndex = -1;
        title.addEventListener('focus', () => {
          const next = document.createElement('h2');
          next.id = 'title'; next.tabIndex = -1; next.textContent = 'New title';
          title.replaceWith(next); next.focus();
        }, {once: true});
        document.body.append(title); title.focus();
      };
      open.addEventListener('click', arrive);
      open.addEventListener('keydown', e => { if (e.key === 'ArrowDown') arrive(); });
    });
    const focused = () => page.evaluate(() => [document.activeElement.id, document.activeElement.matches(':focus-visible')]);
    await page.click('#field');
    await page.click('#world');
    expect(await focused()).toEqual(['field', true]);
    await page.focus('#open');
    expect(await focused()).toEqual(['open', false]);
    await page.click('#hud');
    expect(await focused()).toEqual(['world', false]);
    await page.click('#open');
    expect(await focused()).toEqual(['title', false]);
    await page.focus('#open');
    await page.keyboard.press('ArrowDown');
    expect(await focused()).toEqual(['title', true]);
  } finally { await browser.close(); }
});

async function rovingFixture(target, run) {
  const apply = glueDeclarations(readFileSync(new URL('../wasm/views.js', import.meta.url), 'utf8'), ['applyProps']);
  const server = Bun.serve({port: 0, hostname: '127.0.0.1', async fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/') return new Response('<div id="exact-root"></div>', {headers: {'Content-Type': 'text/html'}});
    if (path === '/props.js') return new Response(`import {navigates} from '/host/web/navigation.js';\nconst syncMedia = () => {}, syncMarkup = () => {}, host = {inputReady: true};\n${apply}\nexport {applyProps};`, {headers: {'Content-Type': 'text/javascript'}});
    if (path === '/host/web-js/names.js') return new Response('export const sourceTypes = [];', {headers: {'Content-Type': 'text/javascript'}});
    if (!path.startsWith('/host/')) return new Response(null, {status: 404});
    const local = Bun.file(new URL(`../../..${path}`, import.meta.url));
    const file = await local.exists() ? local : Bun.file(new URL(`../../..${path.replace('/web-js/', '/web/')}`, import.meta.url));
    return await file.exists() ? new Response(readFileSync(file.name), {headers: {'Content-Type': 'text/javascript'}}) : new Response(null, {status: 404});
  }});
  const browser = await suiteBrowser();
  try {
    for (const role of ['tab', 'radio']) {
      const page = await browser.newPage();
      try {
        await page.goto(server.url.href);
        await page.evaluate(async ([target, role]) => {
          const root = document.querySelector('#exact-root'), state = role === 'tab' ? 'selected' : 'checked';
          root.innerHTML = `<button id="before">Before</button><div role="${role === 'tab' ? 'tablist' : 'radiogroup'}">
            <button id="excluded" role="${role}" aria-${state}="true" tabindex="-7">Excluded</button>
            <button id="one" role="${role}">One</button><button id="two" role="${role}" tabindex="0">Two</button>
            <button id="disabled" role="${role}" disabled>Disabled</button>
          </div><button id="after">After</button>`;
          if (target === 'wasm') {
            const {applyProps} = await import('/props.js');
            window.setIndex = (id, value) => applyProps(document.getElementById(id), value == null ? {} : {tabindex: value}, value == null ? ['tabindex'] : []);
          } else {
            const {P, sig, scope, commit, write} = await import('/host/web-js/rt.js'), indices = new Map();
            for (const id of ['excluded', 'one', 'two']) {
              const el = document.getElementById(id), value = sig(el.getAttribute('tabindex'));
              indices.set(id, value);
              scope(() => P(el, 'tabindex', value));
            }
            window.setIndex = (id, value) => commit(() => write(indices.get(id).n, value));
          }
          const {createInputHandlers} = await import('/host/web/input-glue.js');
          window.input = createInputHandlers({root, views: new Map(), retiredViews: new Set(), ready: () => true, inertAncestor: () => false, dispatch() {}});
        }, [target, role]);
        await run(page, role);
      } finally { await page.close(); }
    }
  } finally { await browser.close(); server.stop(true); }
}

for (const target of ['wasm', 'js']) engineTest.chromium(`${target}: roving Tab stops preserve authored exclusions and their updates`, () => rovingFixture(target, async page => {
  const focused = () => page.evaluate(() => document.activeElement.id);
  const indices = () => page.evaluate(() => ['excluded', 'one', 'two'].map(id => document.getElementById(id).getAttribute('tabindex')));
  const key = async (key, id) => { await page.keyboard.press(key); expect(await focused()).toBe(id); };
  await page.focus('#before');
  for (let i = 0; i < 2; i++) {
    await key('Tab', 'one');
    expect(await indices()).toEqual(['-7', '0', '-1']);
    await key('Tab', 'after');
    await key('Shift+Tab', 'one');
    await key('Shift+Tab', 'before');
  }
  // Roving's own -1 remains eligible for arrows and the next Tab walk.
  await key('Tab', 'one');
  await key('ArrowRight', 'two');
  expect(await indices()).toEqual(['-7', '-1', '0']);
  await key('Tab', 'after');
  await key('Shift+Tab', 'one');
  // An excluded item is still focusable by arrow and script, without entering the Tab order.
  await key('ArrowLeft', 'excluded');
  expect((await indices())[0]).toBe('-7');
  await key('Tab', 'after');
  await page.focus('#excluded');
  await key('Shift+Tab', 'before');

  // An authored -1 can equal the value roving already wrote into the DOM.
  await page.evaluate(() => { setIndex('two', '-1'); setIndex('excluded', '0'); });
  await page.focus('#before');
  await key('Tab', 'excluded');
  expect(await indices()).toEqual(['0', '-1', '-1']);
  await page.evaluate(() => { setIndex('excluded', '-3'); setIndex('one', '-2'); });
  await page.focus('#before');
  for (let i = 0; i < 2; i++) {
    await key('Tab', 'after');
    await key('Shift+Tab', 'before');
  }
  expect(await indices()).toEqual(['-3', '-2', '-1']);
  // Clearing an exclusion restores eligibility, even after several roving passes.
  await page.evaluate(() => setIndex('two', null));
  await key('Tab', 'two');
  await key('Tab', 'after');
  await key('Shift+Tab', 'two');
  await page.evaluate(() => { setIndex('excluded', '-5'); setIndex('one', '0'); });
  await page.focus('#before');
  await key('Tab', 'one');
  expect(await indices()).toEqual(['-5', '0', '-1']);
}), 60000);

for (const target of ['wasm', 'js']) engineTest.chromium(`${target}: Tab leaves a focused excluded or aria-disabled group member`, () => rovingFixture(target, async (page, role) => {
  const key = async (name, id) => { await page.keyboard.press(name); expect(await page.evaluate(() => document.activeElement.id)).toBe(id); };
  await page.evaluate(role => {
    const group = document.querySelector('[role="tablist"], [role="radiogroup"]');
    group.insertBefore(document.getElementById('one'), document.getElementById('excluded'));
    if (role === 'tab') {
      document.getElementById('one').setAttribute('aria-selected', 'true');
      document.getElementById('excluded').setAttribute('aria-selected', 'false');
    }
  }, role);
  await page.focus('#before');
  await key('Tab', 'one');
  await key('ArrowRight', 'excluded');
  expect(await page.getAttribute('#one', 'tabindex')).toBe('-1');
  expect(await page.getAttribute('#excluded', 'tabindex')).toBe('-7');
  await key('Tab', 'after');
  await key('Shift+Tab', 'one');
  await key('ArrowRight', 'excluded');
  await key('Shift+Tab', 'before');
  for (const index of [null, '-2']) {
    await page.evaluate(index => { setIndex('two', index); document.getElementById('two').setAttribute('aria-disabled', 'true'); }, index);
    for (const [name, destination] of [['Tab', 'after'], ['Shift+Tab', 'before']]) {
      await page.focus('#two');
      await key(name, destination);
      expect(await page.getAttribute('#excluded', 'tabindex')).toBe('-7');
      expect(await page.getAttribute('#two', 'tabindex')).toBe(index ?? '0');
    }
  }
}), 60000);

for (const target of ['wasm', 'js']) for (const origin of ['fragment', 'route']) engineTest.chromium(`${target}: ${origin} focus keeps an unauthored group member eligible`, () => rovingFixture(target, async (page, role) => {
  await page.evaluate(async ([role, origin]) => {
    const root = document.getElementById('exact-root'), state = role === 'tab' ? 'selected' : 'checked';
    const tag = origin === 'route' ? 'h2' : 'span';
    root.innerHTML = `<div navigationKey="1"><button id="before">Before</button><div role="${role === 'tab' ? 'tablist' : 'radiogroup'}">
      <${tag} role="${role}" id="selected" aria-${state}="true">Selected</${tag}>
      <button role="${role}" id="other">Other</button>
      </div><button id="after">After</button></div>`;
    if (origin === 'fragment') {
      const {scroll} = await import('/host/web/fragment.js');
      scroll(root, 1, 'selected', () => {});
    } else {
      const route = root.firstElementChild, nav = document.createElement('main'), first = document.createElement('div');
      nav.setAttribute('navigationBack', 'back'); nav.setAttribute('navigationKey', '0'); first.setAttribute('navigationKey', '0');
      root.append(nav); nav.append(first); input.arrive();
      nav.setAttribute('navigationKey', '1'); nav.append(route);
      const group = route.querySelector('[role="tablist"], [role="radiogroup"]'), header = document.createElement('header');
      group.before(header); header.append(group);
      input.arrive();
    }
  }, [role, origin]);
  expect(await page.evaluate(() => document.activeElement.id)).toBe('selected');
  expect(await page.getAttribute('#selected', 'tabindex')).toBe('-1');
  await page.keyboard.press('Tab');
  expect(await page.evaluate(() => document.activeElement.id)).toBe('after');
  // The temporary focus attribute is removed on blur; the member remains eligible on re-entry.
  await page.focus('#before');
  for (let i = 0; i < 2; i++) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => document.activeElement.id)).toBe('selected');
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => document.activeElement.id)).toBe('after');
    await page.keyboard.press('Shift+Tab');
    expect(await page.evaluate(() => document.activeElement.id)).toBe('selected');
    await page.keyboard.press('Shift+Tab');
    expect(await page.evaluate(() => document.activeElement.id)).toBe('before');
  }
}), 60000);

// The wasm host's key wire, and the early queue's copy of it: the chord, its code, repeat and isComposing.
test('the key wire carries isComposing on its fourth line',()=>{
  for (const file of ['../glue.js','../document-glue.js']) {
    const keyChord=Function(`${glueDeclarations(readFileSync(new URL(file,import.meta.url),'utf8'),['keyChord'])}; return keyChord;`)();
    expect(keyChord({key:'Enter',code:'Enter',repeat:false,isComposing:true})).toBe('Enter\nEnter\nfalse\ntrue');
    expect(keyChord({key:'b',code:'KeyB',metaKey:true,repeat:true})).toBe('Meta+b\nKeyB\ntrue\nfalse');
  }
});

// Production focus transaction, including autofocus during the dispatched commit.
test('E11 only enclosing canvases receive pointer focus; new autofocus wins',()=>{
  const previous={document:globalThis.document,HTMLButtonElement:globalThis.HTMLButtonElement,getComputedStyle:globalThis.getComputedStyle};
  class Button {
    constructor(canvas=null) {this.canvas=canvas;this.attrs={};this.isConnected=true;}
    closest() {return this.canvas;}
    getAttribute(name) {return this.attrs[name]??null;}
    hasAttribute(name) {return name in this.attrs;}
    matches() {return false;}
    getClientRects() {return [{}];}
    setAttribute() {}
    focus() {document.activeElement=this;}
  }
  const canvas={isConnected:true,focus(){document.activeElement=this;},matches:()=>true,contains:el=>el.canvas===canvas};
  const button=new Button(canvas),plain=new Button(),slider=new Button(canvas),action=new Button(canvas);
  slider.attrs.role='slider';action.attrs['data-action']='move';
  globalThis.document={body:{},activeElement:null};globalThis.HTMLButtonElement=Button;
  globalThis.getComputedStyle=()=>({visibility:'visible'});
  const elements=[],focus=focusController({ready:()=>true,elements:()=>elements,inert:()=>false});
  const event=detail=>({detail,preventDefault(){this.prevented=true;},stopPropagation(){}});
  try {
    for(const el of [plain,slider,action]) {el.focus();focus.press(event(1),el,()=>{});expect(document.activeElement).toBe(el);}
    button.focus();const pointer=event(1);focus.press(pointer,button,()=>expect(document.activeElement).toBe(button));expect(document.activeElement).toBe(canvas);expect(pointer.prevented).toBe(true);
    button.focus();focus.press(event(0),button,()=>{});expect(document.activeElement).toBe(button);
    for(const old of [button,plain]) {
      old.focus();const next=new Button();next.exactAutofocus=true;
      focus.press(event(1),old,()=>{elements.push(next);focus.autofocus();});
      expect(document.activeElement).toBe(next);
    }
    button.focus();const explicit=new Button();focus.press(event(1),button,()=>explicit.focus());expect(document.activeElement).toBe(explicit);
    for(const detail of [0,1]) {
      for(const destination of ['canvas','autofocus','explicit','removed-canvas','ordinary']) {
        const old=new Button(destination==='ordinary'?null:canvas),next=new Button();old.focus();
        focus.press(event(detail),old,()=>{
          old.isConnected=false;old.canvas=null;document.activeElement=document.body;
          if(destination==='removed-canvas')canvas.isConnected=false;
          if(destination==='autofocus'){next.exactAutofocus=true;elements.push(next);focus.autofocus();}
          if(destination==='explicit')next.focus();
        });
        expect(document.activeElement).toBe(destination==='autofocus'||destination==='explicit'?next:destination==='canvas'?canvas:document.body);
        canvas.isConnected=true;
      }
    }
  } finally {Object.assign(globalThis,previous);}
});

// A carried restart: focus follows its place in the runner's tree, and the
// restarted tree autofocuses nothing; a node mounted later still may.
test('a carried restart keeps focus at its place and autofocuses nothing',()=>{
  const previous={document:globalThis.document,getComputedStyle:globalThis.getComputedStyle};
  class El {
    constructor(autofocus=false) {this.exactAutofocus=autofocus;this.isConnected=true;}
    getClientRects() {return [{}];}
    matches() {return false;}
    setAttribute() {}
    focus() {document.activeElement=this;}
  }
  globalThis.document={body:{},activeElement:null};globalThis.getComputedStyle=()=>({visibility:'visible'});
  const tree=(root,ids,types=['Button','Button'])=>({roots:[root],nodes:[{id:root,parent:null,type:'View',children:ids},...ids.map((id,i)=>({id,parent:root,type:types[i],children:[]}))]});
  let elements=[];const focus=focusController({ready:()=>true,elements:()=>elements,inert:()=>false});
  const run=(kept,next,t)=>{const views=new Map(next);focus.restart(kept,()=>{elements=[...views.values()];focus.autofocus();},()=>t,id=>views.get(id));};
  try {
    // A fresh boot (no kept place, not even null) autofocuses as it mounts.
    const first=new El(true),other=new El();run(undefined,[[2,first],[3,other]],tree(1,[2,3]));expect(document.activeElement).toBe(first);
    other.focus();
    const kept=focus.keep(tree(1,[2,3]),3);expect(kept).toEqual({path:[0,1],type:'Button'});
    // New ids and a changed label: the place and the type are what count.
    const first2=new El(true),other2=new El();document.activeElement=document.body;
    run(kept,[[11,first2],[12,other2]],tree(10,[11,12]));
    expect(document.activeElement).toBe(other2);
    // Nothing was focused: the restart autofocuses nothing.
    const first3=new El(true);document.activeElement=document.body;
    run(null,[[21,first3]],tree(20,[21]));
    expect(document.activeElement).toBe(document.body);
    // The place now holds another type: nothing is focused.
    const field=new El();document.activeElement=document.body;
    run(kept,[[31,new El()],[32,field]],tree(30,[31,32],['Button','TextInput']));
    expect(document.activeElement).toBe(document.body);
    // A node mounted after the restart still autofocuses.
    const later=new El(true);elements.push(later);focus.autofocus();
    expect(document.activeElement).toBe(later);
  } finally {Object.assign(globalThis,previous);}
});

test('declared shortcuts support named keys and leave text input and composition with editors',()=>{
  const previous={document:globalThis.document,getComputedStyle:globalThis.getComputedStyle,MutationObserver:globalThis.MutationObserver,Element:globalThis.Element,matchMedia:globalThis.matchMedia};
  const handlers=new Map();
  let chord='',presses=0,editing=false,inert=false,topLayer=[],shown=[],activates=false;
  // What the input glue reads as it starts that no chord here touches: its sheets' observers, hover, looks, the
  // page's last pointer.
  Object.assign(globalThis,{MutationObserver:class{observe(){}disconnect(){}takeRecords(){return [];}},Element:class{},matchMedia:()=>({matches:false,addEventListener(){}})});
  const button={isConnected:true,disabled:false,getClientRects:()=>[{}],getAttribute:()=>chord,click:()=>presses++};
  const root={addEventListener(){},querySelectorAll:s=>s.includes('aria-modal')?shown:[button],contains:()=>false};
  const target={matches:s=>s.startsWith('button')?activates:editing,closest:()=>null};
  // Every listener on the document hears the key, in order, as a browser's would.
  globalThis.document={addEventListener:(name,handler)=>handlers.set(name,[...(handlers.get(name)??[]),handler]),
    querySelectorAll:s=>s==='dialog:modal,:popover-open'?topLayer:[],activeElement:target,
    getElementById:id=>(id==='exact-snap'?{}:null),styleSheets:[],documentElement:{dataset:{}}};
  globalThis.getComputedStyle=()=>({visibility:'visible'});
  const key=(key,mods={},extra={})=>{
    const event={key,metaKey:false,ctrlKey:false,altKey:false,shiftKey:false,...mods,...extra,
      composedPath:()=>[target],preventDefault(){this.prevented=true;},stopImmediatePropagation(){this.stopped=true;}};
    for(const handler of handlers.get('keydown'))handler(event);return event;
  };
  try {
    createInputHandlers({root,views:new Map(),retiredViews:new Set(),ready:()=>true,inertAncestor:()=>inert,dispatch(){}});
    const cases=[
      ['Meta+Shift+Enter','Enter',{metaKey:true,shiftKey:true}],
      ['Meta+Shift+ArrowUp','ArrowUp',{metaKey:true,shiftKey:true}],
      ['Control+ArrowDown','ArrowDown',{ctrlKey:true}],
      ['Meta+Shift+Plus','+',{metaKey:true,shiftKey:true}],
      ['Meta+Shift++','+',{metaKey:true,shiftKey:true}],
      ['c','c',{}],['Space',' ',{}],['Escape','Escape',{}],['PageDown','PageDown',{}],['F12','F12',{}],
    ];
    for(const [declaration,name,mods] of cases){
      chord=declaration;
      const before=presses;
      expect(key(name,mods).prevented).toBe(true);expect(presses).toBe(before+1);
      expect(key(name,{...mods,altKey:true}).prevented).toBeUndefined();expect(presses).toBe(before+1);
    }
    chord='Alt+c';expect(key('ç',{altKey:true}).prevented).toBeUndefined();
    chord='Alt+e';expect(key('Dead',{altKey:true}).prevented).toBeUndefined();
    chord='Alt+ç';expect(key('ç',{altKey:true}).prevented).toBe(true);
    editing=true;
    expect(key('ç',{altKey:true}).prevented).toBeUndefined();
    for(const [declaration,name,mods] of [['c','c',{}],['ArrowUp','ArrowUp',{}],['Space',' ',{}],['Alt+c','c',{altKey:true}]]) {
      chord=declaration;expect(key(name,mods).prevented).toBeUndefined();
    }
    chord='Meta+Shift+Enter';
    expect(key('Enter',{metaKey:true,shiftKey:true}).prevented).toBe(true);
    const before=presses;
    expect(key('Enter',{metaKey:true,shiftKey:true},{isComposing:true}).prevented).toBeUndefined();
    chord='Escape';expect(key('Escape',{}, {isComposing:true}).prevented).toBeUndefined();expect(presses).toBe(before);
    expect(key('Escape').prevented).toBe(true);
    editing=false;chord='c';
    const remaining=presses;
    expect(key('c',{}, {repeat:true}).prevented).toBe(true);expect(presses).toBe(remaining);
    button.disabled=true;expect(key('c').prevented).toBe(true);expect(presses).toBe(remaining);button.disabled=false;
    inert=true;expect(key('c').prevented).toBeUndefined();inert=false;
    topLayer=[{matches:s=>s==='dialog:modal',contains:()=>false}];
    expect(key('c').prevented).toBeUndefined();expect(presses).toBe(remaining);topLayer=[];
    // Gallery F22: a shown `aria-modal` view holds the shortcuts behind it; a hidden one holds none.
    shown=[{getClientRects:()=>[{}],contains:()=>false}];expect(key('c').prevented).toBeUndefined();
    shown=[{getClientRects:()=>[],contains:()=>false}];expect(key('c').prevented).toBe(true);shown=[];
    // Onboarding F27: Enter or Space on a focused button is its own, not a shortcut's.
    const own=presses;activates=true;chord='Enter';expect(key('Enter').prevented).toBeUndefined();
    expect(key('Enter',{metaKey:true}).prevented).toBeUndefined();chord='Meta+Enter';expect(key('Enter',{metaKey:true}).prevented).toBe(true);activates=false;
    const remaining2=presses;expect(remaining2).toBe(own+1);
    for(const invalid of ['Meta+','Meta+++','Meta+Unknown','Cmd+c','F0','F36','Enter+c']) {
      chord=invalid;expect(key('c',{metaKey:true}).prevented).toBeUndefined();
    }
    expect(presses).toBe(remaining2);
  } finally {Object.assign(globalThis,previous);}
});

// LLP 1104 D3/D6: exercise the shipped stylesheet in Chrome. A disabled native
// field's ink is the look's grey (the role table's `GrayText`, which the
// neutral sheet carries; LLP 1116 D1's look left it to the user agent), never
// the page's own colour.
engineTest.chromium('bare fields restore keyboard focus and a disabled native field is the look\'s grey, not the page\'s ink', async () => {
  const {withLook} = await import('../look.mjs');
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    const css = withLook(readFileSync(new URL('../index.html', import.meta.url), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
    for (const scheme of ['light', 'dark']) {
      await page.setContent(`<style>${css}#exact-root#exact-root{.c1{outline-style:none}}</style><div id="exact-root" style="color:red;color-scheme:${scheme}">
        <input id="bare"><textarea id="area"></textarea><textarea id="markdown" markup="markdown"></textarea>
        <input id="native" data-native disabled value="Disabled"><textarea id="native-area" data-native disabled>Disabled</textarea>
        <input id="authored" data-native disabled style="color:rgb(0,128,0)">
        <input id="quiet" style="outline-style:none"><textarea id="quiet-area" class="c1"></textarea><input id="quiet-native" data-native class="c1">
        <button id="quiet-button" class="c1">Bare</button><button id="quiet-native-button" data-native class="c1">Native</button>
        <a id="quiet-link" href="#a" class="c1">Link</a><div id="quiet-box" tabindex="0" style="outline-style:none">Box</div>
        <input id="quiet-checkbox" type="checkbox" data-native class="c1"><select id="quiet-select" data-native class="c1"><option>A</option></select>
        <span id="gray" style="color:var(--exact-gray-text)"></span>
      </div>`);
      for (const id of ['bare', 'area']) {
        await page.keyboard.press('Tab');
        expect(await page.evaluate(() => document.activeElement.id)).toBe(id);
        const outline = await page.$eval(`#${id}`, el => {const s=getComputedStyle(el);return [s.outlineStyle,s.outlineWidth,s.outlineOffset];});
        expect(outline[0]).not.toBe('none');
        expect(outline[1]).not.toBe('0px');
        expect(outline[2]).toBe('2px');
      }
      const color = id => page.$eval(`#${id}`, el => getComputedStyle(el).color);
      const gray = await color('gray');
      expect(gray).not.toBe('rgb(255, 0, 0)'); // the sheet carries the role: the probe does not inherit the page's red
      expect(await color('native')).toBe(gray);
      expect(await color('native-area')).toBe(gray);
      expect(await color('authored')).toBe('rgb(0, 128, 0)');
      // Source mode retains the Markdown editor's existing focus treatment.
      await page.keyboard.press('Tab');
      expect(await page.$eval('#markdown', el => getComputedStyle(el).outlineStyle)).toBe('none');
      // `outline="none"` as the live host writes it (inline) and the JS
      // target does (its class): the author's row outranks the restore and,
      // on a native control, the UA's ring, on a field and on any other
      // element that takes the focus (LLP 1104 D6); Tab still reaches each.
      for (const id of ['quiet', 'quiet-area', 'quiet-native', 'quiet-button', 'quiet-native-button', 'quiet-link', 'quiet-box', 'quiet-checkbox', 'quiet-select']) {
        await page.keyboard.press('Tab');
        expect(await page.evaluate(() => document.activeElement.id)).toBe(id);
        expect(await page.$eval(`#${id}`, el => el.matches(':focus-visible') && getComputedStyle(el).outlineStyle)).toBe('none');
      }
    }
  } finally { await browser.close(); }
}, 20000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: native buttons keep the UA focus ring and bare buttons restore it`, async () => {
  const {withLook} = await import('../look.mjs');
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    const reference = await browser.newPage();
    const css = withLook(readFileSync(new URL('../index.html', import.meta.url), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
    const tab = engine === 'webkit' ? 'Alt+Tab' : 'Tab';
    const outline = (page, id) => page.$eval(`#${id}`, el => {
      const s = getComputedStyle(el);
      return [s.outlineStyle, s.outlineWidth, s.outlineOffset, s.outlineColor, s.boxShadow];
    });
    for (const scheme of ['light', 'dark']) {
      await reference.setContent(`<style>html {color-scheme:${scheme}} button {color:inherit;font:inherit;letter-spacing:inherit}</style><button id="ua">UA</button>`);
      await page.setContent(`<style>${css} html {color-scheme:${scheme}}</style><div id="exact-root" style="color-scheme:${scheme}">
        <button id="native" data-native data-button-style="bordered">Native</button>
        <button id="bare">Bare</button><button id="disabled" data-native disabled>Disabled</button>
        <input id="last">
      </div>`);
      for (const p of [reference, page]) await p.evaluate(() => {
        window.presses = 0;
        document.addEventListener('click', e => { if (e.target.tagName === 'BUTTON') window.presses++; });
      });
      // The page's `bordered` look writes the accent as the label's ink (LLP 1116 D1);
      // an engine whose ring is `currentColor` draws the UA ring in that ink.
      const ink = await page.$eval('#native', el => getComputedStyle(el).color);
      await reference.$eval('#ua', (el, ink) => { el.style.color = ink; }, ink);
      await reference.keyboard.press(tab);
      await page.keyboard.press(tab);
      expect(await page.evaluate(() => document.activeElement.id)).toBe('native');
      expect(await page.$eval('#native', el => el.matches(':focus-visible'))).toBe(true);
      expect(await outline(page, 'native')).toEqual(await outline(reference, 'ua'));
      expect((await outline(page, 'native'))[0]).not.toBe('none');
      for (const key of ['Enter', 'Space']) {
        await page.keyboard.press(key);
        await reference.keyboard.press(key);
      }
      expect(await page.evaluate(() => window.presses)).toBe(2);
      expect(await reference.evaluate(() => window.presses)).toBe(2);
      await page.keyboard.press(tab);
      expect(await page.evaluate(() => document.activeElement.id)).toBe('bare');
      const bare = await outline(page, 'bare');
      expect(bare[0]).not.toBe('none');
      expect(bare[1]).not.toBe('0px');
      expect(bare[2]).toBe('2px');
      await page.keyboard.press(tab);
      expect(await page.evaluate(() => document.activeElement.id)).toBe('last');
    }
  } finally { await browser.close(); }
}, 30000);

// #282: the real HTML dialog path, reached through the JS target's commands.
function dialogServer(html) {
  return Bun.serve({port: 0, hostname: '127.0.0.1', async fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/') return new Response(html, {headers: {'Content-Type': 'text/html'}});
    if (path === '/host/web-js/names.js') return new Response('export const sourceTypes = [];', {headers: {'Content-Type': 'text/javascript'}});
    if (!path.startsWith('/host/')) return new Response(null, {status: 404});
    const local = Bun.file(new URL(`../../..${path}`, import.meta.url));
    const file = await local.exists() ? local : Bun.file(new URL(`../../..${path.replace('/web-js/', '/web/')}`, import.meta.url));
    return await file.exists() ? new Response(readFileSync(file.name), { headers: { 'content-type': 'text/javascript' } }) : new Response(null, {status: 404});
  }});
}

engineTest.chromium('action dialog commands keep modal focus and preserve bare close as window close', async () => {
  const browser = await suiteBrowser();
  let server;
  try {
    server = dialogServer('<div id="exact-root"><button id="opener">Open</button><button id="outside">Outside</button><dialog id="form"><button id="first">First</button><button id="last">Last</button></dialog><div id="box"></div></div><dialog id="other"></dialog>');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.evaluate(async () => {
      const {showModal, close} = await import('/host/web-js/commands.js');
      const {on, scope} = await import('/host/web-js/rt.js');
      window.journal = []; window.quit = 0; window.close = () => quit++;
      const say = line => journal.push(line);
      window.hostCommands = {showModal: showModal(say), close: close(say)};
      window.jsClosed = [];
      scope(() => on(document.querySelector('#form'), 'close', () => jsClosed.push(document.activeElement.id)));
    });
    const glue = readFileSync(new URL('../glue.js', import.meta.url), 'utf8');
    await page.addScriptTag({content: `(() => {
      const el = document.querySelector('#form'), views = new Map([[1, el]]), retiredViews = new Set(), inputReady = true, page = null;
      window.wasmClosed = [];
      const now = () => 0, send = () => {}, wasm = {exact_dispatch: (id, kind) => wasmClosed.push([id, kind])};
      const host = { inputReady, page, wasm };
      ${glueDeclarations(glue, ['attach'])}
      attach(el, 1, ['close']);
    })();`});
    const closed = async n => {
      await page.waitForFunction(n => wasmClosed.length === n && jsClosed.length === n, n);
      expect(await page.evaluate(() => wasmClosed.every(([id, kind]) => id === 1 && kind === 49))).toBe(true);
      expect(await page.evaluate(() => jsClosed.every(id => id === 'opener'))).toBe(true);
    };
    await page.focus('#opener');
    await page.evaluate(() => hostCommands.showModal('form'));
    expect(await page.evaluate(() => [document.querySelector('#form').matches(':modal'), document.activeElement.id])).toEqual([true, 'first']);
    await page.evaluate(() => hostCommands.showModal('form'));
    expect(await page.evaluate(() => journal.splice(0))).toEqual(['showModal "form" ignored: dialog is already open']);
    const trace = async () => {
      const focus = [];
      for (const key of ['Shift+Tab', 'Tab', 'Tab', 'Tab']) {
        await page.keyboard.press(key);
        focus.push(await page.evaluate(() => document.activeElement.id));
      }
      return focus;
    };
    const actual = await trace();
    await page.evaluate(() => { hostCommands.close('form'); hostCommands.close('form'); });
    await closed(1);
    await page.focus('#opener');
    await page.evaluate(() => document.querySelector('#form').showModal());
    const reference = await trace();
    expect(actual).toEqual(reference); // Chrome includes its own browser-focus boundary.
    expect(actual).not.toContain('outside');
    expect(actual).toContain('first');
    expect(actual).toContain('last');
    await page.evaluate(() => document.querySelector('#first').focus());
    await page.focus('#outside');
    expect(await page.evaluate(() => document.activeElement.id)).toBe('first');
    await page.evaluate(() => hostCommands.close('form'));
    expect(await page.evaluate(() => [document.querySelector('#form').open, document.activeElement.id, quit])).toEqual([false, 'opener', 0]);
    await closed(2);
    await page.evaluate(() => hostCommands.showModal('form'));
    await page.keyboard.press('Escape');
    expect(await page.evaluate(() => [document.querySelector('#form').open, document.activeElement.id])).toEqual([false, 'opener']);
    await closed(3);
    await page.evaluate(() => { hostCommands.showModal('box'); hostCommands.showModal('missing'); hostCommands.close(); });
    expect(await page.evaluate(() => [journal.length, quit])).toEqual([2, 1]);
    expect(await page.evaluate(() => journal.every(line => line.includes('refused')))).toBe(true);
  } finally { server?.stop(true); await browser.close(); }
}, 60000);

async function serveDist(dist) {
  const server = createServer((request, response) => serveBuildTree(dist, request, response));
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  return { server, url: `http://127.0.0.1:${server.address().port}/` };
}

// Command-palette Escape (LLP 1166.001, #3271): the combobox recipe in a modal dialog with the
// Escape guard documented in docs/contract-for-agents.md closes open options on the first Escape
// and the dialog on the second, and dismisses the dialog on one Escape when no options match.
webGuideTest('command palette combobox in a modal dialog takes two Escapes with matches and one with none', async () => {
  const recipe = readTextFile(resolve(ROOT, 'docs/recipes/combobox.md'), 'utf8');
  const combobox = recipe.match(/```contract\n([\s\S]*?)\n```/)?.[1];
  const guide = readTextFile(resolve(ROOT, 'docs/contract-for-agents.md'), 'utf8');
  const guard = guide.match(/guard its `Escape` branch with `([^`]+)`/)?.[1];
  expect(combobox, 'combobox recipe contract block').toBeTruthy();
  expect(guard, 'documented command-palette Escape guard').toBeTruthy();
  expect(combobox).toContain('      else if k == "Escape"\n');
  const palette = `component Palette
  action openPalette
    showModal("palette")
  view
    column
      button "Open" id="opener" testId="opener" press=openPalette
      dialog id="palette" aria-label="Command palette"
        Combobox()

${combobox.replace('      else if k == "Escape"\n', `      else if k == "Escape" ${guard}\n`)}`;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-palette-escape-'));
  let server, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Palette', app: { id: 'test.palette', name: 'Palette' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), palette);
    const dist = resolve(dir, 'dist');
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'palette', '--out', dist, '--render', 'none'], {
      cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect({ status: build.status, error: build.status ? build.stdout + build.stderr : '' }).toEqual({ status: 0, error: '' });
    const served = await serveDist(dist);
    server = served.server;
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(served.url);
    await page.locator('#opener').waitFor();
    const state = () => page.evaluate(() => ({
      open: document.querySelector('#palette').open,
      active: document.activeElement.id,
      expanded: document.querySelector('#query').getAttribute('aria-expanded'),
      options: document.querySelectorAll('#options [role="option"]').length,
    }));
    // With matches: first Escape closes open options, second dismisses the dialog.
    await page.focus('#opener');
    await page.click('#opener');
    await page.locator('#palette[open]').waitFor();
    expect(await state()).toEqual({ open: true, active: 'query', expanded: 'true', options: 4 });
    await page.keyboard.type('ap');
    expect(await state()).toEqual({ open: true, active: 'query', expanded: 'true', options: 2 });
    await page.keyboard.press('Escape');
    expect(await state()).toEqual({ open: true, active: 'query', expanded: 'false', options: 0 });
    await page.keyboard.press('Escape');
    expect(await page.evaluate(() => [document.querySelector('#palette').open, document.activeElement.id])).toEqual([false, 'opener']);
    // With zero matches: options are not shown, so one Escape dismisses the dialog.
    await page.focus('#opener');
    await page.click('#opener');
    await page.locator('#palette[open]').waitFor();
    await page.locator('#query').fill('zzz');
    expect(await state()).toEqual({ open: true, active: 'query', expanded: 'false', options: 0 });
    await page.keyboard.press('Escape');
    expect(await page.evaluate(() => [document.querySelector('#palette').open, document.activeElement.id])).toEqual([false, 'opener']);
  } finally {
    server?.close();
    await browser?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

// Hand-painted composite group (#3271): drives the Toolbar example from
// docs/contract-for-agents.md for roving tabindex (forward and backward Tab
// re-entry), disabled-item skipping, exactPage().dir RTL mirroring,
// multi-instance ID isolation, android roving tabindex vs tvos all-stops tabindex, focus
// recovery on member removal through the empty-group fallback, and
// unprojected toolbarPlacement having no built-in arrow keys.
webGuideTest('hand-painted toolbar example keeps one Tab stop on web and android, isolates instances, mirrors RTL, and keeps tvos stops', async () => {
  const guide = readTextFile(resolve(ROOT, 'docs/contract-for-agents.md'), 'utf8');
  const toolbar = guide.match(/#### A hand-painted group[\s\S]*?```contract\n([\s\S]*?)\n```/)?.[1];
  expect(toolbar, 'hand-painted group Toolbar contract block').toBeTruthy();
  const app = `component Host
  action rtl
    setLocale("ar")
  action ltr
    setLocale("en")
  view
    column
      button "RTL" id="rtl" press=rtl
      button "LTR" id="ltr" press=ltr
      App()
      Toolbar(prefix="more")
      row role="toolbar" toolbarPlacement="window" aria-label="Window tools"
        button "One" id="placed-win-one" testId="placed-win-one"
        button "Two" id="placed-win-two" testId="placed-win-two"
      row role="toolbar" toolbarPlacement="keyboard" aria-label="Keyboard tools"
        button "One" id="placed-kbd-one" testId="placed-kbd-one"
        button "Two" id="placed-kbd-two" testId="placed-kbd-two"

${toolbar}`;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-toolbar-guide-'));
  let server, browser;
  try {
    mkdirSync(resolve(dir, 'strings'), { recursive: true });
    writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify({ ok: 'ok' }));
    writeFileSync(resolve(dir, 'strings/ar.json'), JSON.stringify({ ok: 'حسنا' }));
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'ToolbarGuide', lang: 'en', strings: { base: 'en' },
      app: { id: 'test.toolbar.guide', name: 'ToolbarGuide' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), app);
    const dist = resolve(dir, 'dist');
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'toolbarguide', '--out', dist, '--render', 'none'], {
      cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect({ status: build.status, error: build.status ? build.stdout + build.stderr : '' }).toEqual({ status: 0, error: '' });
    const served = await serveDist(dist);
    server = served.server;
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(served.url);
    await page.locator('[data-testid="tools-prev"]').waitFor();
    const active = (p = page) => p.evaluate(() => document.activeElement?.dataset.testid || document.activeElement?.id || '');
    // Forward Tab enters at tools-Cut (not the toolbar wrapper), arrows skip tools-Off, and Tab/Shift+Tab keep one stop.
    await page.locator('[data-testid="tools-prev"]').focus();
    await page.keyboard.press('Tab');
    expect(await active()).toBe('tools-Cut');
    await page.keyboard.press('ArrowRight');
    expect(await active()).toBe('tools-Copy');
    await page.keyboard.press('Tab');
    expect(await active()).toBe('tools-out');
    await page.keyboard.press('Shift+Tab');
    expect(await active()).toBe('tools-Copy');
    // Forward Tab re-entry from tools-prev lands on tools-Copy, not tools-Cut.
    await page.locator('[data-testid="tools-prev"]').focus();
    await page.keyboard.press('Tab');
    expect(await active()).toBe('tools-Copy');
    await page.keyboard.press('Home');
    expect(await active()).toBe('tools-Cut');
    await page.keyboard.press('End');
    expect(await active()).toBe('tools-Pin');
    // RTL page direction swaps ArrowLeft and ArrowRight.
    await page.click('#rtl');
    await page.waitForFunction(() => document.documentElement.dir === 'rtl');
    await page.locator('#tools-Cut').focus();
    await page.keyboard.press('ArrowLeft');
    expect(await active()).toBe('tools-Copy');
    await page.keyboard.press('ArrowRight');
    expect(await active()).toBe('tools-Cut');
    await page.click('#ltr');
    await page.waitForFunction(() => document.documentElement.dir === 'ltr');
    // Second mounted instance ("more") keeps focus and removal recovery within its own IDs while "tools" is mounted.
    await page.locator('[data-testid="more-prev"]').focus();
    await page.keyboard.press('Tab');
    expect(await active()).toBe('more-Cut');
    await page.keyboard.press('ArrowRight');
    expect(await active()).toBe('more-Copy');
    await page.keyboard.press('Space');
    expect(await active()).toBe('more-Pin');
    await page.keyboard.press('Space');
    expect(await active()).toBe('more-Cut');
    await page.keyboard.press('Space');
    expect(await active()).toBe('more-out');
    // Removing the focused member in the first instance focuses its neighbour, then preceding item, then its fallback.
    await page.locator('#tools-Cut').focus();
    await page.keyboard.press('ArrowRight');
    expect(await active()).toBe('tools-Copy');
    await page.keyboard.press('Space');
    expect(await active()).toBe('tools-Pin');
    await page.keyboard.press('Space');
    expect(await active()).toBe('tools-Cut');
    await page.keyboard.press('Space');
    expect(await active()).toBe('tools-out');
    // Unprojected toolbarPlacement stays authored with no built-in arrow keys on the web.
    for (const kind of ['win', 'kbd']) {
      await page.locator(`#placed-${kind}-one`).focus();
      await page.keyboard.press('ArrowRight');
      expect(await active()).toBe(`placed-${kind}-one`);
      await page.keyboard.press('Tab');
      expect(await active()).toBe(`placed-${kind}-two`);
    }
    // On android, arrows reach key=, so the toolbar keeps one roving Tab stop.
    {
      const pAndroid = await browser.newPage();
      await pAndroid.goto(`${served.url}?agent=1&platform=android`);
      await pAndroid.locator('[data-testid="tools-prev"]').waitFor();
      expect(await pAndroid.evaluate(() => ['Cut', 'Off', 'Copy', 'Pin'].map(name => {
        const el = document.getElementById(`tools-${name}`);
        return { name, tabIndex: el.tabIndex, disabled: el.disabled };
      }))).toEqual([
        { name: 'Cut', tabIndex: 0, disabled: false },
        { name: 'Off', tabIndex: -1, disabled: true },
        { name: 'Copy', tabIndex: -1, disabled: false },
        { name: 'Pin', tabIndex: -1, disabled: false },
      ]);
      await pAndroid.locator('[data-testid="tools-prev"]').focus();
      await pAndroid.keyboard.press('Tab');
      expect(await active(pAndroid)).toBe('tools-Cut');
      await pAndroid.keyboard.press('ArrowRight');
      expect(await active(pAndroid)).toBe('tools-Copy');
      await pAndroid.keyboard.press('Tab');
      expect(await active(pAndroid)).toBe('tools-out');
      await pAndroid.close();
    }
    // On tvos, every enabled member stays tabindex=0 (disabled Off stays -1) so focus reaches all of them.
    {
      const p2 = await browser.newPage();
      await p2.goto(`${served.url}?agent=1&platform=tvos`);
      await p2.locator('[data-testid="tools-prev"]').waitFor();
      expect(await p2.evaluate(() => ['Cut', 'Off', 'Copy', 'Pin'].map(name => {
        const el = document.getElementById(`tools-${name}`);
        return { name, tabIndex: el.tabIndex, disabled: el.disabled };
      }))).toEqual([
        { name: 'Cut', tabIndex: 0, disabled: false },
        { name: 'Off', tabIndex: -1, disabled: true },
        { name: 'Copy', tabIndex: 0, disabled: false },
        { name: 'Pin', tabIndex: 0, disabled: false },
      ]);
      await p2.locator('[data-testid="tools-prev"]').focus();
      for (const next of ['tools-Cut', 'tools-Copy', 'tools-Pin', 'tools-out']) {
        await p2.keyboard.press('Tab');
        expect(await active(p2)).toBe(next);
      }
      await p2.close();
    }
  } finally {
    server?.close();
    await browser?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

engineTest.chromium('a queued dialog close cannot act after its conditional scope ends', async () => {
  const browser = await suiteBrowser();
  let server;
  try {
    server = dialogServer('<div id="exact-root"><button id="opener">Open</button><div id="branch"></div></div>');
    const page = await browser.newPage();
    for (const retain of [false, true]) {
      await page.goto(server.url.href);
      const result = await page.evaluate(async retain => {
        const {scope, when, sig, write, commit, on} = await import('/host/web-js/rt.js');
        const mounted = sig(true), opener = document.querySelector('#opener');
        let closed = 0, dialog;
        scope(() => when(document.querySelector('#branch'), mounted, parent => {
          dialog = document.createElement('dialog');
          dialog.innerHTML = '<button autofocus>Close</button>';
          parent.append(dialog);
          on(dialog, 'close', () => closed++);
        }));
        opener.focus();
        dialog.showModal();
        opener.addEventListener('focus', () => commit(() => write(mounted.n, false)), {once: true});
        const delivered = new Promise(resolve => dialog.addEventListener('close', resolve, {once: true}));
        dialog.close();
        const detached = !dialog.isConnected;
        // An exit animation can retain a retired element in the DOM.
        if (retain) document.body.append(dialog);
        await delivered;
        return {closed, detached, focused: document.activeElement.id};
      }, retain);
      expect(result).toEqual({closed: 0, detached: true, focused: 'opener'});
    }
  } finally { server?.stop(true); await browser.close(); }
}, 60000);

test('autofocus is deferred and consumed per mounted control, preserving other UI focus', async () => {
  const { readFileSync } = await import('node:fs');
  const { runInNewContext } = await import('node:vm');
  const source = readFileSync(new URL('../navigation/focus.js', import.meta.url), 'utf8');
  const start = source.indexOf('export function focusController');
  const fn = source.slice(start, source.indexOf('\n}\n', start) + 2).replace('export ', '');
  const element = () => ({exactAutofocus:true, getClientRects:()=>[{}], matches:()=>false,
    setAttribute() {}, focus() { document.activeElement = this; }});
  const document = {body:{}, activeElement:null};
  const first = element(), other = element();
  const views = new Map([[1,first]]);
  const context = {document, views, root:{querySelectorAll:()=>[...views.values()]}, inputReady:true,
    inertAncestor:()=>false, getComputedStyle:()=>({visibility:'visible'})};
  const focus = runInNewContext(fn+';focusController({ready:()=>inputReady,elements:()=>views.values(),inert:inertAncestor}).autofocus', context);
  document.activeElement = other;
  focus();
  expect(document.activeElement, 'existing focus must win').toBe(other);
  document.activeElement = document.body;
  focus();
  expect(document.activeElement, 'a refused mounted control stays consumed').toBe(document.body);
  const later = element();
  views.set(1, later);
  context.inputReady = false;
  focus();
  expect(document.activeElement, 'input readiness gates autofocus').toBe(document.body);
  context.inputReady = true;
  focus();
  expect(document.activeElement, 'a later mount takes absent focus').toBe(later);
  const victory = element();
  const canvas = {matches:selector=>selector === '[data-gpu-input]', contains:el=>el===victory};
  document.activeElement = canvas;
  views.set(2, victory);
  focus();
  expect(document.activeElement, 'a canvas yields raw input focus to its new UI control').toBe(victory);
});

test('applying autofocus props cannot trigger browser focus during a batch', async () => {
  const { readFileSync } = await import('node:fs');
  const { runInNewContext } = await import('node:vm');
  const source = readFileSync(new URL('../wasm/views.js', import.meta.url), 'utf8');
  const fn = glueDeclarations(source, ['applyProps']);
  class Element {}
  const apply = runInNewContext(fn+';applyProps', {syncMedia:()=>{}, syncMarkup:()=>{}, settleValue:()=>{}, host:{inputReady:true}, HTMLIFrameElement:Element, HTMLImageElement:Element, HTMLVideoElement:Element});
  const attrs = new Map();
  const el = {setAttribute:(k,v)=>attrs.set(k,v), removeAttribute:k=>attrs.delete(k)};
  apply(el, {autofocus:'true'}, []);
  expect(attrs.has('autofocus')).toBe(false);
  expect(el.exactAutofocus).toBe(true);
  apply(el, {}, ['autofocus']);
  expect(el.exactAutofocus).toBe(false);
});

webGuideTest('compiled hover text-decoration and focus-visible outline + outline-offset work end-to-end on web', async () => {
  const app = `style RingCard
  :focus-visible
    outline = "2px solid #cc0000"
    outline-offset = "4px"

component App
  state count = 0
  state dynStep = 0
  state dyn = "solid"
  state phVal = ""
  state taVal = ""
  state disVal = ""
  state disOff = true
  state mdVal = ""
  action go
    count = count + 1
  action nextDyn
    let next = dynStep + 1
    dynStep = next
    dyn = next == 1 ? "none" : next == 2 ? "" : next == 3 ? "none" : "unset"
  action setPh(v: string)
    phVal = v
  action setTa(v: string)
    taVal = v
  action fillDis
    disVal = "Typed"
  action setMd(v: string)
    mdVal = v
  view
    main padding=24 gap=12
      view press=go role="button" tabindex=0 testId="pill" text-decoration="none" width=140 height=36
        :hover
          text-decoration = "underline wavy #cc0000 2px"
        text "Hover pill"
      button "Ring" appearance="none" press=go testId="ring" width=140 height=36
        :focus-visible
          outline = "2px solid #0066cc"
          outline-offset = "4px"
      button "Flush" appearance="none" press=go testId="flush" width=140 height=36
        :focus-visible
          outline = "3px solid #008844"
      button "UnsetOffset" appearance="none" class=RingCard press=go testId="unset-offset" width=140 height=36
        :focus-visible
          outline-offset = "unset"
      button "Platform" appearance="none" press=go testId="platform" width=140 height=36
        :focus-visible
          background-color = "#eef5ff"
      button "OffsetOnly" appearance="none" press=go testId="offset-only" width=140 height=36
        :focus-visible
          outline-offset = "4px"
      button "OffsetBaseNone" appearance="none" outline="none" press=go testId="offset-base-none" width=140 height=36
        :focus-visible
          outline-offset = "4px"
      button "Restored" appearance="none" outline="none" press=go testId="restored" width=140 height=36
        :focus-visible
          outline = "unset"
      view press=go role="button" tabindex=0 color="#000000" testId="live-current" width=140 height=36
        :hover
          color = "#cc0000"
        :focus-visible
          outline = "2px solid currentcolor"
        text "Current"
      button "Dyn" appearance="none" outline=dyn press=nextDyn testId="dyn" width=140 height=36
      view tabindex=0 outline="unset" testId="static-unset" width=140 height=36
        text "StaticUnset"
      input value="" aria-invalid="true" testId="invalid-unset" width=140 height=36
        :focus-visible
          outline = "unset"
      input value="" aria-invalid="true" outline="none" testId="invalid-base-none" width=140 height=36
        :focus-visible
          outline = "unset"
      input value="" aria-invalid="true" testId="invalid-offset-only" width=140 height=36
        :focus-visible
          outline-offset = "4px"
      input value=phVal input=setPh placeholder="Hint" color="#cc0000" testId="ph-current" width=140 height=36
        ::placeholder
          color = "#008800"
        :hover
          text-decoration = "underline currentcolor 3px"
      textarea value=taVal input=setTa placeholder="Note" color="#cc0000" testId="ph-area" width=140 height=48
        ::placeholder
          color = "#008800"
        :hover
          text-decoration = "underline currentcolor 3px"
      input value="" placeholder="Hint" color="#cc0000" testId="ph-explicit" width=140 height=36
        ::placeholder
          color = "#008800"
        :hover
          text-decoration = "underline #0000ff 3px"
      input value="" placeholder="Hint" color="#cc0000" testId="ph-line-only" width=140 height=36
        ::placeholder
          color = "#008800"
        :hover
          text-decoration-line = "underline"
      input value="" placeholder="Hint" color="#cc0000" text-decoration-color="#0000ff" testId="ph-base-explicit" width=140 height=36
        ::placeholder
          color = "#008800"
        :hover
          text-decoration-line = "underline"
      input value=disVal disabled=disOff placeholder="Disabled hint" color="#cc0000" testId="dis-current" width=140 height=36
        ::placeholder
          color = "#008800"
        :disabled
          text-decoration = "underline currentcolor 2px"
      input value="" disabled=true placeholder="Disabled hint" color="#cc0000" testId="dis-static" width=140 height=36
        ::placeholder
          color = "#008800"
        :disabled
          text-decoration = "underline currentcolor 2px"
      input value="" disabled=disOff placeholder="Disabled hint" color="#cc0000" testId="dis-explicit" width=140 height=36
        ::placeholder
          color = "#008800"
        :disabled
          text-decoration = "underline #0000ff 2px"
      button "FillDis" appearance="none" press=fillDis testId="fill-dis" width=140 height=36
      textarea markup="markdown" value=mdVal input=setMd placeholder="Write" color="#cc0000" testId="md-current" width=140 height=48
        ::placeholder
          color = "#008800"
        :hover
          text-decoration = "underline currentcolor 5px"
      textarea markup="markdown" value="" placeholder="Write" color="#cc0000" testId="md-explicit" width=140 height=48
        ::placeholder
          color = "#008800"
        :hover
          text-decoration = "underline #0000ff 5px"
      button "MediaUnset" appearance="none" outline="none" press=go testId="media-unset" width=140 height=36
        @media (min-width: 1px)
          outline = "unset"
      button "MediaUnsetOffset" appearance="none" outline="none" press=go testId="media-unset-offset" width=140 height=36
        @media (min-width: 1px)
          outline = "unset"
        :focus-visible
          outline-offset = "4px"
      button "MediaNoMatchOffset" appearance="none" outline="none" press=go testId="media-nomatch-offset" width=140 height=36
        @media (min-width: 99999px)
          outline = "unset"
        :focus-visible
          outline-offset = "4px"
      button "MediaUnsetThenNone" appearance="none" outline="none" press=go testId="media-unset-then-none" width=140 height=36
        @media (min-width: 1px)
          outline = "unset"
        @media (min-width: 2px)
          outline = "none"
        :focus-visible
          outline-offset = "4px"
      input value="" aria-invalid="true" outline="none" testId="media-invalid-unset" width=140 height=36
        @media (min-width: 1px)
          outline = "unset"
        :focus-visible
          outline-offset = "4px"
`;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-focus-outline-'));
  let server, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'FocusOutline', lang: 'en',
      app: { id: 'test.focus.outline', name: 'FocusOutline' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), app);
    const dist = resolve(dir, 'dist');
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'focusoutline', '--out', dist, '--render', 'none'], {
      cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect({ status: build.status, error: build.status ? build.stdout + build.stderr : '' }).toEqual({ status: 0, error: '' });
    const served = await serveDist(dist);
    server = served.server;
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(served.url);
    await page.locator('[data-testid="pill"]').waitFor();

    // Hovering the non-link pressable applies text-decoration without layout shift.
    const dec = () => page.evaluate(() => {
      const s = getComputedStyle(document.querySelector('[data-testid="pill"]'));
      return [s.textDecorationLine, s.textDecorationStyle, s.textDecorationColor, s.textDecorationThickness];
    });
    expect((await dec())[0]).toBe('none');
    await page.locator('[data-testid="pill"]').hover();
    expect(await dec()).toEqual(['underline', 'wavy', 'rgb(204, 0, 0)', '2px']);
    await page.mouse.move(1, 1);
    expect((await dec())[0]).toBe('none');

    // Tab moves :focus-visible through authored outline+offset, flush outline (0px offset),
    // unset platform ring, restored ring over base outline="none", live currentcolor, and dynamic outline.
    const ringOf = (tid) => page.evaluate((t) => {
      const el = document.querySelector(`[data-testid="${t}"]`);
      const s = getComputedStyle(el);
      return {
        active: document.activeElement === el,
        focusVisible: el.matches(':focus-visible'),
        style: s.outlineStyle,
        width: s.outlineWidth,
        color: s.outlineColor,
        offset: s.outlineOffset,
        bg: s.backgroundColor,
      };
    }, tid);
    await page.locator('[data-testid="pill"]').focus();
    await page.keyboard.press('Tab');
    expect(await ringOf('ring')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '2px', color: 'rgb(0, 102, 204)', offset: '4px',
    });
    await page.keyboard.press('Tab');
    expect(await ringOf('flush')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '3px', color: 'rgb(0, 136, 68)', offset: '0px',
    });
    // Clearing a class's outline-offset with `unset` beside a solid outline drops to CSS's 0px (not the bare control's 2px).
    await page.keyboard.press('Tab');
    expect(await ringOf('unset-offset')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '2px', color: 'rgb(204, 0, 0)', offset: '0px',
    });
    await page.keyboard.press('Tab');
    const platform = await ringOf('platform');
    expect(platform.active).toBe(true);
    expect(platform.focusVisible).toBe(true);
    expect(platform.style).not.toBe('none');
    expect(platform.offset).toBe('2px');
    expect(platform.bg).toBe('rgb(238, 245, 255)');
    const systemRed = await page.evaluate(() => {
      const probe = document.createElement('div');
      probe.style.color = 'var(--exact-system-red)';
      document.getElementById('exact-root').append(probe);
      const color = getComputedStyle(probe).color;
      probe.remove();
      return color;
    });
    const heldRingOf = (tid) => page.evaluate((t) => {
      const el = document.querySelector(`[data-testid="${t}"]`);
      el.setAttribute('data-exact-held', 'focus-visible');
      const s = getComputedStyle(el);
      const out = {
        activeTid: document.activeElement?.getAttribute('data-testid') ?? null,
        focusVisible: el.matches(':focus-visible'),
        style: s.outlineStyle,
        width: s.outlineWidth,
        color: s.outlineColor,
        offset: s.outlineOffset,
      };
      el.removeAttribute('data-exact-held');
      return out;
    }, tid);
    // Holding `:focus-visible` on unfocused buttons with `:focus-visible outline-offset` alone
    // applies the platform ring (or invalid-field ring) while preserving explicit base `outline="none"`.
    expect(await heldRingOf('offset-only')).toMatchObject({
      activeTid: 'platform', focusVisible: false, style: 'auto', width: '1px', offset: '4px',
    });
    expect(await heldRingOf('offset-base-none')).toMatchObject({
      activeTid: 'platform', focusVisible: false, style: 'none', offset: '4px',
    });
    expect(await heldRingOf('invalid-offset-only')).toMatchObject({
      activeTid: 'platform', focusVisible: false, style: 'solid', width: '2px', color: systemRed, offset: '4px',
    });
    // Holding `:focus-visible` on the unfocused `restored` button (base `outline="none"`, `:focus-visible outline="unset"`)
    // shows the platform focus ring without stealing keyboard focus from `platform`.
    expect(await heldRingOf('restored')).toMatchObject({
      activeTid: 'platform', focusVisible: false, style: 'auto', width: '1px',
    });
    await page.keyboard.press('Tab');
    const offsetOnly = await ringOf('offset-only');
    expect(offsetOnly).toMatchObject({ active: true, focusVisible: true, offset: '4px' });
    expect(offsetOnly.style).not.toBe('none');
    await page.keyboard.press('Tab');
    expect(await ringOf('offset-base-none')).toMatchObject({
      active: true, focusVisible: true, style: 'none', offset: '4px',
    });
    await page.keyboard.press('Tab');
    const restored = await ringOf('restored');
    expect(restored.active).toBe(true);
    expect(restored.focusVisible).toBe(true);
    expect(restored.style).not.toBe('none');
    await page.keyboard.press('Tab');
    await page.locator('[data-testid="live-current"]').hover();
    expect(await ringOf('live-current')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '2px', color: 'rgb(204, 0, 0)',
    });
    // Computed bare-node outline="solid" is refused while keeping the platform ring; "none" suppresses it;
    // clearing from "none" to "" or "unset" restores the platform ring.
    await page.keyboard.press('Tab');
    const dynRefused = await ringOf('dyn');
    expect(dynRefused).toMatchObject({ active: true, focusVisible: true });
    expect(dynRefused.style).not.toBe('solid');
    expect(dynRefused.style).not.toBe('none');
    const stepDyn = async () => {
      await page.locator('[data-testid="dyn"]').click();
      await page.locator('[data-testid="live-current"]').focus();
      await page.keyboard.press('Tab');
      return ringOf('dyn');
    };
    expect(await stepDyn()).toMatchObject({ active: true, focusVisible: true, style: 'none' });
    const dynEmpty = await stepDyn();
    expect(dynEmpty).toMatchObject({ active: true, focusVisible: true });
    expect(dynEmpty.style).not.toBe('none');
    expect(dynEmpty.style).not.toBe('solid');
    expect(await stepDyn()).toMatchObject({ active: true, focusVisible: true, style: 'none' });
    const dynUnset = await stepDyn();
    expect(dynUnset).toMatchObject({ active: true, focusVisible: true });
    expect(dynUnset.style).not.toBe('none');
    expect(dynUnset.style).not.toBe('solid');
    // Static bare-node `outline="unset"` keeps the UA `:focus-visible` ring.
    await page.keyboard.press('Tab');
    const staticUnset = await ringOf('static-unset');
    expect(staticUnset).toMatchObject({ active: true, focusVisible: true });
    expect(staticUnset.style).not.toBe('none');
    // `:focus-visible outline="unset"` on an invalid field restores Exact's 2px solid system-red ring,
    // both on its own and over a base `outline="none"`.
    for (const tid of ['invalid-unset', 'invalid-base-none']) {
      await page.keyboard.press('Tab');
      expect(await ringOf(tid)).toMatchObject({
        active: true, focusVisible: true, style: 'solid', width: '2px', color: systemRed, offset: '0px',
      });
    }
    await page.keyboard.press('Tab');
    expect(await ringOf('invalid-offset-only')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '2px', color: systemRed, offset: '4px',
    });
    // Hover `currentcolor` text-decoration on empty fields resolves against the placeholder foreground,
    // switches to the value's ink after typing, and preserves explicit decoration colors.
    const decColorOf = (tid) => page.evaluate((t) => {
      const s = getComputedStyle(document.querySelector(`[data-testid="${t}"]`));
      return { line: s.textDecorationLine, color: s.textDecorationColor };
    }, tid);
    for (const tid of ['ph-current', 'ph-area']) {
      await page.locator(`[data-testid="${tid}"]`).hover();
      expect(await decColorOf(tid)).toEqual({ line: 'underline', color: 'rgb(0, 136, 0)' });
      await page.locator(`[data-testid="${tid}"]`).fill('Typed');
      await page.locator(`[data-testid="${tid}"]`).hover();
      expect(await decColorOf(tid)).toEqual({ line: 'underline', color: 'rgb(204, 0, 0)' });
    }
    await page.locator('[data-testid="ph-explicit"]').hover();
    expect(await decColorOf('ph-explicit')).toEqual({ line: 'underline', color: 'rgb(0, 0, 255)' });
    await page.locator('[data-testid="ph-line-only"]').hover();
    expect(await decColorOf('ph-line-only')).toEqual({ line: 'underline', color: 'rgb(0, 136, 0)' });
    await page.locator('[data-testid="ph-base-explicit"]').hover();
    expect(await decColorOf('ph-base-explicit')).toEqual({ line: 'underline', color: 'rgb(0, 0, 255)' });

    const countColor = (png, rgb) => {
      let n = 0;
      for (let i = 0; i < png.data.length; i += 4) {
        if (Math.abs(png.data[i] - rgb[0]) <= 35 && Math.abs(png.data[i + 1] - rgb[1]) <= 35 && Math.abs(png.data[i + 2] - rgb[2]) <= 35) n++;
      }
      return n;
    };
    // Empty disabled inputs with `:disabled text-decoration="underline currentcolor 2px"` draw in
    // placeholder ink while empty (no red underline pixels), switch to value ink when filled,
    // and preserve explicit colors. Thickness is 2px because Blink clips thicker underlines below
    // `<input>`'s internal placeholder box at 16px system-ui.
    expect(await decColorOf('dis-current')).toEqual({ line: 'underline', color: 'rgb(0, 136, 0)' });
    expect(await decColorOf('dis-static')).toEqual({ line: 'underline', color: 'rgb(0, 136, 0)' });
    expect(await decColorOf('dis-explicit')).toEqual({ line: 'underline', color: 'rgb(0, 0, 255)' });
    const disShot = decodePng(await page.locator('[data-testid="dis-current"]').screenshot());
    const disExplicitShot = decodePng(await page.locator('[data-testid="dis-explicit"]').screenshot());
    // `dis-explicit` draws the same green placeholder text with a blue 2px underline, so its
    // green pixels are text alone and its blue pixels are the underline alone.
    const disTextGreen = countColor(disExplicitShot, [0, 136, 0]);
    const disLineBlue = countColor(disExplicitShot, [0, 0, 255]);
    expect(disLineBlue).toBeGreaterThan(80);
    expect(countColor(disShot, [0, 136, 0])).toBeGreaterThan(disTextGreen + 80);
    expect(countColor(disShot, [204, 0, 0])).toBe(0);
    await page.locator('[data-testid="fill-dis"]').click();
    expect(await decColorOf('dis-current')).toEqual({ line: 'underline', color: 'rgb(204, 0, 0)' });

    // Empty `textarea markup="markdown"` forwards hover text-decoration to its `::before` placeholder,
    // painting underline pixels in placeholder ink for `currentcolor` and explicit color when authored,
    // and switches to value ink once non-empty.
    await page.locator('.exact-markdown-editor[data-testid="md-current"]').waitFor();
    const mdBeforeDec = (tid) => page.evaluate((t) => {
      const line = document.querySelector(`[data-testid="${t}"] > .md-line:first-child`);
      const s = getComputedStyle(line, '::before');
      return { line: s.textDecorationLine, color: s.textDecorationColor, thickness: s.textDecorationThickness };
    }, tid);
    const mdGreenBefore = countColor(decodePng(await page.locator('[data-testid="md-current"]').screenshot()), [0, 136, 0]);
    await page.locator('[data-testid="md-current"]').hover();
    expect(await mdBeforeDec('md-current')).toEqual({ line: 'underline', color: 'rgb(0, 136, 0)', thickness: '5px' });
    const mdGreenHovered = countColor(decodePng(await page.locator('[data-testid="md-current"]').screenshot()), [0, 136, 0]);
    expect(mdGreenHovered).toBeGreaterThan(mdGreenBefore + 80);
    await page.locator('[data-testid="md-current"]').click();
    await page.keyboard.type('Hello');
    await page.locator('[data-testid="md-current"]').hover();
    expect(await decColorOf('md-current')).toEqual({ line: 'underline', color: 'rgb(204, 0, 0)' });
    await page.locator('[data-testid="md-explicit"]').hover();
    expect(await mdBeforeDec('md-explicit')).toEqual({ line: 'underline', color: 'rgb(0, 0, 255)', thickness: '5px' });
    const mdBlueHovered = countColor(decodePng(await page.locator('[data-testid="md-explicit"]').screenshot()), [0, 0, 255]);
    expect(mdBlueHovered).toBeGreaterThan(80);

    // `@media` clearing base `outline="none"` via `outline="unset"` restores both the UA
    // `:focus-visible` ring and the held unfocused ring, while preserving base `outline="none"`
    // when `@media` does not match or when a later `@media` re-applies `outline="none"`.
    await page.locator('[data-testid="md-explicit"]').focus();
    expect(await heldRingOf('media-unset-offset')).toMatchObject({
      activeTid: 'md-explicit', focusVisible: false, style: 'auto', width: '1px', offset: '4px',
    });
    expect(await heldRingOf('media-nomatch-offset')).toMatchObject({
      activeTid: 'md-explicit', focusVisible: false, style: 'none', offset: '4px',
    });
    expect(await heldRingOf('media-unset-then-none')).toMatchObject({
      activeTid: 'md-explicit', focusVisible: false, style: 'none', offset: '4px',
    });
    expect(await heldRingOf('media-invalid-unset')).toMatchObject({
      activeTid: 'md-explicit', focusVisible: false, style: 'solid', width: '2px', color: systemRed, offset: '4px',
    });
    await page.keyboard.press('Tab');
    const mediaUnset = await ringOf('media-unset');
    expect(mediaUnset).toMatchObject({ active: true, focusVisible: true });
    expect(mediaUnset.style).not.toBe('none');
    await page.keyboard.press('Tab');
    const mediaUnsetOffset = await ringOf('media-unset-offset');
    expect(mediaUnsetOffset).toMatchObject({ active: true, focusVisible: true, offset: '4px' });
    expect(mediaUnsetOffset.style).not.toBe('none');
    await page.keyboard.press('Tab');
    expect(await ringOf('media-nomatch-offset')).toMatchObject({
      active: true, focusVisible: true, style: 'none', offset: '4px',
    });
    await page.keyboard.press('Tab');
    expect(await ringOf('media-unset-then-none')).toMatchObject({
      active: true, focusVisible: true, style: 'none', offset: '4px',
    });
    await page.keyboard.press('Tab');
    expect(await ringOf('media-invalid-unset')).toMatchObject({
      active: true, focusVisible: true, style: 'solid', width: '2px', color: systemRed, offset: '4px',
    });
  } finally {
    server?.close();
    await browser?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
