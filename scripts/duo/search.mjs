// LLP 1127.000 — drive UIKit's search and native Back in both postures.
import { resolve } from 'node:path';

export async function searchDuo({ root, compile, plans, open, pose, settle, check }) {
  compile('header-search', resolve(root, 'scripts/fixtures/search-levels.contract'));
  if (!plans['header-search']) return;
  const session = await open({ host: 'ios', app: 'duo-lab', plan: plans['header-search'], touch: 'platform', timing: 'platform' });
  const tap = async (name) => {
    check((await session.tap(name)).delivery === 'platform', `search: UIKit receives the tap on ${name}`);
    await settle(session);
  };
  try {
    await pose(session, 0);
    await session.type('app', '/detail-search');
    await settle(session);
    await tap('search');
    await session.type('search', 'Fuji');
    await settle(session);
    const search = (await session.tree()).nodes.find((node) => node.props.testId === 'search');
    if (!search) throw new Error('search: the tree has no node with testId "search", so the drive has no field to use; check that search-levels.contract still gives its header search that testId');
    check((await session.state()).focus.editor === search.id, 'search: the cover editor has focus');
    const searchState = state => state.window.split.search;
    check(searchState(await session.state())?.column === 'primary', 'search: the cover results belong to primary');
    // How far the results are scrolled, from a row's place in the list: one that stays on screen, as UIKit
    // reuses the cell of a row scrolled out of view, and relative to the list, which a fold moves to another column
    const scrolled = async () => (await session.layout('results-list')).node.space.window.y - (await session.layout('tail-2')).node.space.window.y;
    const initial = await scrolled();
    check((await session.state()).keyboard.visible, 'search: the keys show before the drag');
    // Scroll past the grouped list’s top padding, which disappears in the detail column. A shorter drag leaves
    // the row’s position out of reach there even at the top. Keep the first result visible so tapping it won’t scroll.
    const dragged = await session.tap('results-list', { drag: { from: [120, 220], dx: 0, dy: -58, over: 300, hold: 300 } });
    check(dragged.delivery === 'platform', 'search: UIKit receives the drag on the results');
    await settle(session);
    const offset = await scrolled();
    check(offset > initial + 1, 'search: the results scroll before pushing detail');
    // The results' dismissal is unsaid, UIKit's `.none`: the drag leaves the editor its focus and the keys
    const afterDrag = await session.state();
    check(afterDrag.focus.editor === search.id && afterDrag.keyboard.visible, 'search: the editor keeps its focus and the keys through the drag');
    await tap('result-a');
    const detail = await session.state();
    check(detail.navigation.url === '/book/a' && detail.navigation.stack.length === 2, 'search: Home and its direct child are the only visits');
    // A swipe back from the detail's edge (collapsed) or unobstructed content beside the sidebar (expanded),
    // completed or returned while held
    const swipe = async (cancel, backs) => {
      const { local: { w, h } } = (await session.layout('book-a')).node.space;
      const { window: content, local: { w: cw, h: ch } } = (await session.layout('detail-scroll')).node.space;
      const beside = content.x > 1;
      const target = beside ? 'detail-scroll' : 'book-a';
      const span = beside ? cw : w;
      const startX = beside ? Math.round(cw * 0.2) : 5;
      let startY = (beside ? ch : h) / 2;
      if (beside) {
        const contact = (await session.layout('contact-starts-route')).node.space.window;
        startY = Math.min(ch - 20, Math.max(startY, Math.round(contact.y + contact.h - content.y + 24)));
      }
      const distance = span * (cancel ? 0.28 : 0.65);
      await session.tap(target, { drag: {
        from: [startX, startY], dx: distance, dy: 0, over: 400, hold: 500,
        during: [async () => {
          const held = await session.state();
          check(held.navigation.transition.interactive && held.slots.backs === backs, 'search: the held swipe owes no Back yet');
        }],
        ...(cancel ? { path: [{ dx: -distance, dy: 0, over: 400 }] } : {}),
      } });
      await settle(session);
      return session.state();
    };
    // The completed swipe comes first: UIKit resumes the field's editing on a pop only while no cancelled pop has
    // taken it, as a hand-built app shows
    const back = await swipe(false, 0);
    check(back.navigation.url === '/' && back.slots.backs === 1 && back.slots.query === 'Fuji', 'search: a completed swipe keeps the query and reconciles Back once');
    check(back.focus.editor === search.id, 'search: UIKit restores first responder as Back completes');
    check(Math.abs(await scrolled() - offset) <= 1, 'search: the results return to their folded position');
    await tap('result-a');
    const stayed = await swipe(true, 1);
    check(stayed.navigation.url === '/book/a' && stayed.slots.backs === 1 && stayed.slots.query === 'Fuji', 'search: a cancelled swipe keeps the visit and owes no Back');
    await pose(session, 180);
    await settle(session);
    const unfolded = await session.state();
    check(unfolded.navigation.url === '/book/a' && unfolded.slots.query === 'Fuji', 'search: unfolding keeps the visit and query');
    check(searchState(unfolded)?.foreground === 'secondary' && searchState(unfolded)?.covered,
      'search: the chosen route covers results after unfolding');

    // The window's dispatch log after entry `seq`, every page, and its last entry's seq
    const dispatched = async (seq) => {
      for (const log = []; ;) {
        const page = await session.op({ op: 'tap', log: seq });
        if (page.error || page.lost) throw new Error(`the dispatch log: ${page.error ?? `dropped entries past seq ${seq}`}`);
        log.push(...page.log);
        seq = log.at(-1)?.seq ?? seq;
        if (!page.truncated) return { log, seq };
      }
    };
    const touchChrome = async (name, matches, { press = 0, releaseClear = false, calibration } = {}) => {
      // A node's tap waits out SpringBoard's fold cloak, which takes a touch played under it (host/apple/cloak.mjs)
      await session.carrier.touches.cloak?.clear();
      const { aim, error } = calibration ?? await session.op({ op: 'tap', id: search.id, aim: { press: true } });
      if (error) throw new Error(error);
      const { seq } = await dispatched(aim.seq); // a calibration used again has an earlier touch after it
      const { elements } = await session.carrier.touches.ask({ op: 'tree' });
      const controls = matches(elements.filter(element => element.enabled));
      if (controls.length !== 1) throw new Error(`search exposes ${controls.length} ${name} controls`);
      const [x, y, width, height] = controls[0].frame;
      const point = [x + width / 2, y + height / 2];
      const toScreen = (pt) => {
        const [dx, dy] = pt.map((value, index) => value - aim.point[index]);
        return aim.fixed.map((value, index) => value + dx * aim.fixedAxes[0][index] + dy * aim.fixedAxes[1][index]);
      };
      const screen = toScreen(point);
      const winW = releaseClear ? (await session.layout()).viewport.w : 0;
      const end = releaseClear
        ? [Math.max(24, Math.min(winW - 24, point[0] + (point[0] > winW / 2 ? -300 : 300))), point[1]]
        : point;
      const target = { point, screen, display: aim.display };
      const reply = await session.carrier.touches.ask(press
        ? { ...target, op: 'drag', to: end, screenTo: toScreen(end), press, velocity: releaseClear ? 1000 : 0, hold: 0 }
        : { ...target, op: 'tap' });
      check(reply.done === true, `search: UIKit receives ${name} (${reply.error ?? 'done'})`);
      // The runner answers once it has injected the touch, and the window dispatches the lift after that: the state
      // read next must be the one the lift leaves. The touch is the one that began at the control's middle.
      let lifted = false, log = [];
      for (const deadline = Date.now() + 1000; !lifted && Date.now() < deadline;) {
        ({ log } = await dispatched(seq));
        const began = log.find(entry => entry.phase === 'began' && Math.hypot(entry.at[0] - point[0], entry.at[1] - point[1]) <= 1);
        lifted = !!began && log.some(entry => (entry.phase === 'ended' || (press > 0 && entry.phase === 'cancelled')) && entry.touch === began.touch);
        if (!lifted) await new Promise(resolve => setTimeout(resolve, 16));
      }
      check(lifted, `search: the app's window dispatches ${name} at ${point} and its lift: ${JSON.stringify(log.map(entry => [entry.phase, entry.touch, entry.at]))}`);
      return { aim };
    };

    // Open, the Duo's Back is UIKit's chevron in the side strip, outside the split's navigation container: a person's
    // tap on it, found in the whole tree
    await touchChrome('Back', elements => elements.filter(element => element.identifier === 'BackButton'));
    await settle(session);
    const expandedBack = await session.state();
    check(expandedBack.navigation.stack.length === 1 && expandedBack.slots.backs === 2 &&
      !expandedBack.keyboard.visible && searchState(expandedBack)?.column === 'secondary',
    'search: expanded Back returns to the secondary results with the keyboard down');
    check(Math.abs(await scrolled() - offset) <= 1, 'search: the results retain their scroll anchor across unfolding and Back');
    const fieldFrame = (await session.layout('search')).node.space.window;
    const resultsFrame = (await session.layout('results-list')).node.space.window;
    check(resultsFrame.x >= fieldFrame.x + fieldFrame.w - 1, 'search: results fit beside the sidebar editor');

    await tap('result-a');
    const expandedSwipe = await swipe(false, 2);
    check(expandedSwipe.slots.backs === 3 && searchState(expandedSwipe)?.column === 'secondary',
      'search: an expanded swipe returns to the same results');

    await tap('result-a');
    await tap('push-chapter');
    // On Duo the side strip's Back menu opens directly under the finger with the first row highlighted;
    // slide clear of the menu before lifting so it stays open for the history tap.
    const calibration = await touchChrome('hold on Back', elements => elements.filter(element =>
      element.identifier === 'BackButton'), { press: 0.7, releaseClear: true });
    await touchChrome('Search Results history entry', elements => elements.filter(element =>
      element.label === 'Search Results' && element.identifier !== 'BackButton'), { calibration });
    await settle(session);
    const history = await session.state();
    check(history.navigation.stack.length === 1 && history.slots.backs === 3 && searchState(history)?.column === 'secondary',
      'search: the expanded Back menu skips both visits and leaves the results open');

    const names = /^(?:search(?:bar)?)?(?:cancel|close|dismiss)(?:search|button)?$/i;
    const closeName = value => typeof value === 'string' && names.test(value.replace(/[^a-z]/gi, ''));
    const close = async () => {
      await touchChrome('expanded X tap', elements => {
        const buttons = elements.filter(element => ['Button', 'ToolbarButton'].includes(element.type));
        const identified = buttons.filter(button => closeName(button.identifier));
        return identified.length ? identified : buttons.filter(button => closeName(button.label));
      });
      await settle(session);
    };
    await close();
    const empty = await session.state();
    check(empty.window.split.empty && empty.slots.cancelCount === 1 && empty.slots.emptyEdits === 0 && empty.slots.query === 'Fuji',
      'search: X after Back reveals the empty detail and keeps the query');
    await session.type('app', '/take-query');
    await settle(session);
    await tap('search');
    await session.type('search', 'Fuji again');
    await settle(session);
    await tap('result-b');
    const expanded = await session.state();
    await close();
    const after = await session.state();
    check(after.navigation.route === expanded.navigation.route && after.slots.cancelCount === 2 &&
      after.slots.emptyEdits === 1 && after.slots.query === '', 'search: expanded X dispatches cancel and one empty edit without changing detail');
  } catch (error) {
    check(false, `search: ${error.message}`);
  } finally {
    await session.close();
  }
}

/** The open Duo sent to the background and back. While the app is in the background UIKit lays the window out for the
 *  system's snapshots, at the cover display's size among others: no fold a person made and no layout anyone sees. So a
 *  search editing in the detail column comes back as a hand-built UIKit split's sidebar search does (iOS 27.1), with its
 *  query and results and its field not editing; its results scrolled to their end, and a plain page scrolled to its end,
 *  come back with their last row or line where it was. */
export async function searchBackgroundDuo({ root, compile, plans, open, pose, settle, check }) {
  compile('header-search', resolve(root, 'scripts/fixtures/search-levels.contract'));
  if (!plans['header-search']) return;
  const session = await open({ host: 'ios', app: 'duo-lab', plan: plans['header-search'], touch: 'platform', timing: 'platform' });
  try {
    await pose(session, 180);
    await session.type('app', '/detail-search');
    await settle(session);
    check((await session.tap('search')).delivery === 'platform', 'search-background: UIKit receives the tap on the field');
    await settle(session);
    await session.type('search', 'Fuji');
    await settle(session);
    const search = (await session.tree()).nodes.find((node) => node.props.testId === 'search');
    const before = await session.state();
    check(search != null && before.focus.editor === search.id && before.keyboard.visible, 'search-background: the field edits before the app leaves');
    await session.background(2000);
    await settle(session);
    const after = await session.state();
    // No native editor holds first responder, so UIKit shows no keys
    check(after.slots.query === 'Fuji' && after.window.split.search?.column === 'secondary' && after.focus.editor !== search?.id
      && after.focus.native == null, `search-background: back from the background the search keeps its query and results, and its field does not edit: ${JSON.stringify({ query: after.slots.query, search: after.window.split.search, focus: after.focus, field: search?.id })}`);

    // Scrolled to their last row with the keyboard down, the results come back from the background with that row where
    // it was on screen, as a hand-built UIKit list in the split's detail column does (iOS 27.1). In the background UIKit
    // lays the screen out for the system's snapshots at other widths, at which the list's rows measure again: these
    // rows' titles wrap in a narrow column, so they measure to other heights there.
    await session.type('app', '/long-results');
    await settle(session);
    await session.reveal((await session.find('tail-35')).id);
    await settle(session);
    // A drag past the end settles there, as a person's scroll to the last row leaves the list
    await session.tap('tail-35', { drag: { from: [60, 10], dx: 0, dy: -200, over: 300, hold: 300 } });
    await settle(session);
    const lastRow = async () => (await session.layout('tail-35')).node.space.window;
    const atEnd = await lastRow();
    await session.background(2000);
    await settle(session);
    const backAtEnd = await lastRow();
    check(Math.abs(backAtEnd.y - atEnd.y) <= 0.5 && Math.abs(backAtEnd.h - atEnd.h) <= 0.5,
      `search-background: back from the background the results' last row is where it was: ${JSON.stringify({ before: atEnd, after: backAtEnd })}`);
  } catch (error) {
    check(false, `search-background: ${error.message}`);
  } finally {
    await session.close();
  }

  // A plain scroller scrolled to its end comes back from the background with its last line where it was on screen: in
  // the background UIKit lays the window out at the cover display's size, where the page's range is shorter
  const page = await open({ host: 'ios', app: 'duo-lab', plan: plans['header-search'], touch: 'platform', timing: 'platform' });
  try {
    await pose(page, 180);
    await page.type('app', '/long-detail');
    await settle(page);
    check((await page.tap('row-a')).delivery === 'platform', 'search-background: UIKit receives the tap on the book');
    await settle(page);
    await page.reveal((await page.find('line-39')).id);
    await settle(page);
    // A drag past the end settles there, as a person's scroll to the last line leaves the page
    await page.tap('line-39', { drag: { from: [60, 10], dx: 0, dy: -200, over: 300, hold: 300 } });
    await settle(page);
    const lastLine = async () => (await page.layout('line-39')).node.space.window;
    const atEnd = await lastLine();
    await page.background(2000);
    await settle(page);
    const backAtEnd = await lastLine();
    check(Math.abs(backAtEnd.y - atEnd.y) <= 0.5,
      `search-background: back from the background the page's last line is where it was: ${JSON.stringify({ before: atEnd, after: backAtEnd })}`);
  } catch (error) {
    check(false, `search-background: ${error.message}`);
  } finally {
    await page.close();
  }
}
