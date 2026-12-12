import { readdirSync } from 'node:fs';
import { join } from 'node:path';

export type NavPage = {
  route: string;
  path: string;
  source: string;
  description?: string;
  split?: boolean;
  sectionDescriptions?: Record<string, string>;
  hidden?: boolean;
  landing?: boolean;
};

export type NavTab = 'home' | 'learn' | 'reference';

export type NavSection = {
  title: string;
  tab: NavTab;
  card?: { title: string; description: string };
  pages: NavPage[];
};

const DOCS = join(import.meta.dir, '../..');

function pagesFromFolder(folder: string, routePrefix: string, descriptionOverrides: Record<string, string> = {}): NavPage[] {
  const sources = new Map<string, string>();
  return readdirSync(join(DOCS, folder), { withFileTypes: true })
    .filter(file => file.isFile() && file.name.endsWith('.md'))
    .map(file => file.name.slice(0, -3))
    .sort()
    .map(name => {
      const words = name.split('-').filter(Boolean).map(word => word[0].toUpperCase() + word.slice(1));
      const route = routePrefix + words.join('');
      const source = `${folder}/${name}.md`;
      const previous = sources.get(route);
      if (previous) throw new Error(`${previous} and ${source} both use route ${route}`);
      sources.set(route, source);
      const description = Object.hasOwn(descriptionOverrides, name) ? descriptionOverrides[name] : undefined;
      return { route, path: `/docs/${folder}/${name}`, source, description };
    });
}

export const sections: NavSection[] = [
  {
    title: 'Home',
    tab: 'home',
    pages: [
      {
        route: 'docs',
        path: '/docs',
        source: 'site/pages/home.md',
        landing: true,
        description: 'Documentation for Exact, the agent-native, all-platform app framework from Expo. Build fast, native apps for the web, iOS, macOS, Android, Linux, and more.',
      },
      {
        route: 'home',
        path: '/',
        source: 'site/pages/root.md',
        landing: true,
        description: 'Exact is an agent-native, all-platform app framework from Expo. Build fast, native apps for the web, iOS, macOS, Android, Linux, and more.',
      },
    ],
  },
  {
    title: 'Get started',
    tab: 'home',
    card: { title: 'Start here', description: 'Build an app with Exact: the idea, the workflow, and the one screen every app starts from.' },
    pages: [
      {
        route: 'startHere',
        path: '/docs/start',
        source: 'start-here.md',
        description: 'Build an app with Exact: the idea, the workflow, and the one screen every app starts from.',
      },
      {
        route: 'startHereSite',
        path: '/docs/start-site',
        source: 'start-here-site.md',
        description: 'What a website needs from Exact: HTML tags, CSS attributes, routes as pages, the site pattern and its commands, the data module, server rendering and refused CSS.',
      },
    ],
  },
  {
    title: 'Learn',
    tab: 'learn',
    card: { title: 'Learn', description: 'Contract, the language of an Exact app, from the first component to delivery.' },
    pages: [
      {
        route: 'contractForHumans',
        path: '/docs/learn/contract-for-humans',
        source: 'contract-for-humans.md',
        split: true,
        description: 'Contract, the language of an Exact app, from the first component to delivery.',
        sectionDescriptions: {
          'run-an-app': 'Run Caltrain with the web dev server from an Exact checkout, edit its Contract and see the change, then scaffold an app of your own.',
          'your-first-component': 'A complete first component, a counter with state, two actions and a view, and how to compile it and run it in a scaffolded app.',
          'files-indentation-and-literals': 'How a Contract file is laid out: indentation, the top-level forms, each file\'s own names and its use imports, identifiers, literals, and how a line continues.',
          'values-and-types': 'The types Contract has (number, string, bool, records, option and lists), how to build a record, structural equality, and how to unwrap an option.',
          'state-derives-and-actions': 'When to store a state and when to derive it, what an action reads and writes in one commit, let bindings, and the statements an action can run.',
          'expressions-and-functions': 'Operators and conditions, file-scope functions without effects, the web\'s string and array methods, and map and filter callbacks that build records but not views.',
          'views-and-repeated-content': 'Element and component syntax, if, match and keyed for, and virtualized lists for long content, with the rules that a list\'s rows follow.',
          'components-providers-and-slots': 'Props that each use supplies once, provide and inject for values a whole tree needs, and slots that let a component wrap its caller\'s children.',
          'resources-and-mutations': 'How a view asks the data module for values and sends it writes: pending and failed requests, newest-request-wins, private data, queued writes and values before an answer.',
          'writing-the-data-module': 'How app.ts answers the view\'s sources, shown with a reading list kept in SQLite and a fetched quote: generated types, grants, storage in tests and a Rust option.',
          'styling-and-layout': 'CSS names and defaults in Contract, reusable styles and classes, scroll containers, ARIA attributes, description lists, and bundled fonts with their features.',
          'input-events-and-commands': 'Controlled text fields and their input and change events, host commands such as focus and blur, file inputs, tvOS focus, native buttons and grouped lists.',
          'navigation-and-documents': 'The routes table, a navigation stack built from stack(nav), sheets and their size on iPad, router calls such as push and back, head metadata and document scrolling.',
          'time-motion-and-geometry': 'Tasks that run an action on a timer or while a condition holds, transitions and keyframes, scroll-driven motion, direct manipulation, and an element\'s laid-out frame.',
          'graphics-media-and-native-extensions': 'SVG, the two Canvas providers, image, video, audio and iframe, and the hyphenated tags that reach the app\'s native module.',
          'platform-facts-and-localization': 'The five host sources, such as exactViewport and exactPage, responsive branches, localized strings, and the functions that format times, dates and numbers.',
          'testing-diagnostics-and-delivery': 'Writing and running interaction tests with the agent driver, diagnosing with build --json, symbols and source maps, then delivery with deploy, push and share.',
          'where-to-go-next': 'Example apps and corpus files to study for each topic, from Caltrain and Fieldnotes to routes and slots, and a note to prefer current source over older design documents.',
        },
      },
      {
        route: 'contractForAgents',
        path: '/docs/learn/contract-for-agents',
        source: 'contract-for-agents.md',
        split: true,
        description: 'Contract for an agent building an app: lookup by section for what no recipe covers.',
        sectionDescriptions: {
          'orient-and-choose-the-right-layer': 'Before changing an app, find its files and target hosts, read the nearest working example, and choose the layer: Contract, the data module, a native module or the host.',
          'the-implementation-loop': 'The commands of an app\'s edit loop: compile, preview a component in a frame with fixture data, format, then build the app and drive it with the agent on each host.',
          'language-inventory': 'A table of every Contract form and where it may appear, the lexical rules, reserved names, shape names the compiler claims, and what contract vocab prints.',
          'values-expressions-and-functions': 'Where Contract expressions differ from TypeScript, the types, list and string methods, money in cents, date formatting, evaluation bounds, and fn declarations.',
          'state-and-action-semantics': 'How an action reads the starting state and commits its writes together, with let for intermediate values, then window state, persist and editing a field\'s value.',
          'composition-and-lifetime': 'Component uses and props, what a child owns and for how long, provide, slot and imports, then portal, a feature\'s requests, tabular numbers and content components.',
          'data-requests-and-side-effects': 'Imports from a module\'s packages, how resources and mutations answer and fail, declared sources, optimistic writes, sign-in, Convex, Supabase, child processes and tools.',
          'views-layout-and-interaction': 'Inputs, layout, dialogs, popovers, header bars and images, then announcements, media, Markdown editing, native views and what a package adds, such as GPU surfaces.',
          'routes-and-web-documents': 'The routes table and router calls, deep links and route literals, hosting a built site, launch and custom-scheme links, and the scroller and toolbar of a native route.',
          'tabs-and-stacks': 'Split columns on iPad, one tab and stack layout for the web, macOS and iOS, route headers, bars and sheets, then a web document\'s head tags and CSP.',
          'time-motion-graphics-and-platform-facts': 'Timers, CSS transitions and animations, springs, scroll-driven motion, SVG and pointer drawing, gestures and menus, and the platform facts in exactViewport and exactPage.',
          'inspection-and-testing': 'What the agent\'s tree reports, the Apple dev menu and frame health, startup marks, a scroller\'s offset per frame, the driver\'s operations, and authored tests.',
          'repair-common-mistakes': 'The forms the compiler refuses or that mislead, each with what to write instead, and the rules for repairing a refusal.',
          'completion-criteria': 'What must be true before an app change is reported done: it compiles, it was built and driven on each affected host, its tests pass, and the report says how it was checked.',
          'css-layout-and-painting': 'Overflow, filters and glass, flex and grid, lengths with calc and safe areas, text and typography, field appearance, colours and type, autocomplete and loading regions.',
        },
      },
    ],
  },
  {
    title: 'Modules',
    tab: 'home',
    pages: [
      {
        route: 'modules',
        path: '/docs/modules',
        source: 'modules.md',
        description: 'Every prebuilt module an Exact app can add, grouped by what it does, and how to add one.',
      },
    ],
  },
  {
    title: 'Recipes',
    tab: 'home',
    card: { title: 'Recipes', description: 'Short answers to common questions, one page each: forms, lists, timers, sign-in, storage, and more.' },
    pages: pagesFromFolder('recipes', 'recipe', {
      'after-a-write': 'Keeping a refused draft with its reason, a pending guard against a second Enter, a then action that clears on success, and one handler shared by several mutations.',
      'alternate-app-icons': 'Icons the person chooses for the Home Screen: alternate_icons in app.json, and @exact/app-icon reads and asks for the choice on iOS.',
      announce: 'A screen reader reads a result from a live region: a text with role="status" or role="alert" that stays mounted while its words change.',
      'app-json': 'app.json names the app and what it ships; its $schema gives an editor every key.',
      'authenticated-images': 'Avatars behind a token or rotating URL: stream each file to an account-scoped cache path, show it from disk, clear it on sign-out, and answer it in tests.',
      'background-transfers': '@exact/background-transfer hands an upload or download to the system, which finishes it after the app is suspended or terminated.',
      'background-work': 'Registering sync and periodicsync tags with @exact/background, handling them on the root during a timed wake, what a wake may not do, and running wakes from the driver.',
      'camera-calibration': 'Intrinsic matrix for a camera track, read on iOS from AVCaptureVideoDataOutput samples and on Android through Camera2CameraInfo, which also gives distortion and sensor data.',
      'chat-header': 'A header row with an avatar, name, status and call button above the transcript, day pills from formatDay, and a timestamp tucked into a bubble\'s last line.',
      'chat-thread': 'Message bubbles in a virtualized list that follows new messages, a growing textarea composer that stays above the keyboard, and a send that scrolls to the end.',
      combobox: 'Filter options while a field keeps focus and names its active option.',
      'content-design': 'Chrome is the platform\'s; the content is yours: rows, grouping, where actions sit.',
      convex: '@exact/convex keeps Convex queries live over one socket, with nothing polled.',
      'dates-and-days': 'Local day keys, a clock that a task ticks each minute, Today and Yesterday labels from formatDay, and tests that pin the epoch and time zone across midnight.',
      'declared-source': 'A GET or GraphQL request written with url, pointer, header and graphql lines: parameter encoding, the origin as grant, failure kinds and a token from secret storage.',
      device: '@exact/device reads the battery, the network type, Save Data, Low Power Mode and the thermal state with no permission, and the app decides what to change.',
      displays: 'Each display\'s bounds and scale, the screen under the pointer, and a toolbar placed on that screen, with the grant line and Chrome\'s permission prompt.',
      'drag-between': 'Custom drag types, dropAccept and dropReject on a target, springload on Apple platforms, an action reading e.items, and tests that drop or refuse an item.',
      'drag-formatted-text': 'A drag\'s html built with escapeHtml and cssValue, the markup and styles it may carry, pictures as files or inline, Android\'s plain-text behavior, and expect drag tests.',
      'drag-in': 'A node with drop takes files, text and links from other apps; a dropped file is lent, so the app copies attachments it keeps.',
      'drag-out': 'DataTransfer with text, url, files and names, the gestures that cannot share a node with a drag, and expect drag assertions that hold on every host.',
      'edit-sheet': 'Each sheet showing its own row\'s values: an EditLift child keyed per item, state seeded from props, and Cancel and Save buttons in the modal\'s header bar.',
      'editable-rows': 'Rows keyed by a lasting id so text and focus stay put, remove buttons and swipe delete held at two rows, and Add hidden once there are six.',
      'error-alert': 'Alert text set in state and shown with showModal, how iOS, macOS and the web present it, keeping it brief, and how iOS queues alerts behind an open confirmation.',
      'expo-build-android': 'An .eas/build workflow that prepares Exact, accepts SDK licenses and bundles a signed .aab, with keystore secrets, versionCode, update trust and an APK option.',
      'expo-build-ios': 'An .eas/build workflow that archives and signs an .ipa, with Xcode and icon requirements, version variables, update receipts and an unsigned local check.',
      'feature-sources': 'Keep each feature\'s data sources in its own TypeScript file as a Pick<Sources, …> table spread into app.ts.',
      'fetch-loading-error': 'A fetched resource with loading, an error and Retry, whose rows belong to the owner that asked for them.',
      'files-and-grants': 'Where an app keeps what it keeps, and the line of app.ts\'s grants that reaches it.',
      'first-launch': 'A persisted flag that swaps the root route between a welcome and the main list, why it is not its own route or a timer, and how iOS replaces the screen.',
      'floating-window': 'Always-on-top, click-through and fading opacity for a macOS window, a draggable strip marked with app-region, and how other hosts refuse the commands.',
      foldables: 'A foldable (the iPhone Duo) splits its inner display at the hinge when partially folded.',
      forma: 'Brand colour tokens in app.forma with a Dim or Black dark mode chosen by setMode, plus forma check, subtree pins, CSS, shadcn and Tailwind import, and live editing.',
      functions: 'Text, list, number, formatting, time, route and request functions for expressions, host commands, and how to compose find, some, every and plurals.',
      game: 'exact new --game writes a starter game that plays: gameplay in Rust, menus and the HUD in Contract, and the loop that tests and proves it.',
      'gpu-module': 'A canvas that the app\'s GPU module draws in Rust: a gpu/ crate beside app.json.',
      'gpu-module-android': 'A one-line initializer that hands a GPU module the JavaVM, JNIEnv and application Context: when the host runs it, class loading on attached threads, and failures.',
      'gpu-shader': 'A WGSL fragment shader on a canvas with @exact/shader: a Shadertoy port, uniform parameters, frame rate and playback, render scale and premultiplied alpha.',
      'grouped-form': 'Inset-grouped sections with name, quantity stepper, reminders switch and birthday fields, a footer hint while Save is off, and Enter to save.',
      'in-app-browser': '@exact/in-app-browser opens a web page over the app, such as a checkout or a help page.',
      'ios-driving': 'Check a screen against a reference with compare, not by eye: bun exact.mjs agent ios captures as a device does and says where they differ.',
      'keep-a-playing-video': 'A portal that moves one video element between a feed card and its full-screen detail, so playback and a counter carry through, with each host\'s destination rules.',
      'keyboard-and-focus': 'Keep typing or dismiss the keyboard: the Return key, focus() and blur() from an action, and what a scroll does.',
      'large-live-list': 'A message transcript over SQLite that pages a window of rows around an anchor, replays a socket feed after gaps, and sends from an outbox, with each host\'s limits.',
      'list-rows': 'A searchable notes list with delete= swipes, one long-press menu shared by every row, a radio filter, and how the list sits under the bar on iOS.',
      'local-network': 'Grants and the purpose string for Apple\'s Local Network alert, browsing and resolving WLED lights, a denied-access screen with a typed-address fallback, and agent drives.',
      'long-lists': 'A long list or grid that loads more: virtualized rows, each holding N cards.',
      'long-text': 'Where to split an article into blocks for Markdown and plain text, footnote numbering, and why one huge text loses kerning, ligatures and joining on iOS and macOS.',
      'mac-binary-updates': 'Sparkle for a Mac app shipped outside the store: app.json packages and Info.plist keys, an Updates module, a menu item, and a notarized zip with its appcast.',
      'mini-player': 'A now-playing row as iOS 26\'s tab bar accessory: where it may be written, how it sizes, hiding it, the lower-tab-accessory error, and the layout on other hosts.',
      'mobile-build': 'Release builds for a phone: the commands, signing, and where the artifact lands.',
      'model-viewer': '@exact/model-viewer draws a GLB model on a canvas, with camera controls, preset views, picked parts, hotspot labels and see-through shells.',
      money: 'Integer cents for storage and math, formatNumber\'s currency, decimal and percent forms with the 24 supported ISO codes, locale output, and formatDecimal for fields.',
      motion: 'Motion is CSS\'s: transition, keyframes and animation, -exact-exit-animation and -exact-layout-transition.',
      'native-module': 'Sound, MIDI and a transport are built in (guide, apps/metronome): write no module.',
      'native-views': 'A view needing a platform API (a map, the camera) is a Swift view: a hyphenated tag in app.json modules, made by modules/apple/.swift.',
      'navigation-stack': 'A list pushing a detail, a Cancel/Save sheet, an alert (pattern list-detail).',
      nfc: 'Grants, scanning from a press, the iOS sheet or an app-drawn panel, record bytes in data code, write errors, read-only locking, and test drives with supplied tags.',
      'notification-service-extension': 'The extension\'s Swift folder, grants and mutable-content APNs payload, the target the build derives, packaging flags, and the keys and features left unavailable.',
      'number-field': 'Keypads per inputmode and number type, parsing the field\'s raw text with parseNumber, committing on Enter or blur, saying why a value is bad, and negative ranges on iOS.',
      'numeric-readout': 'A big live number: tabular-nums, rem sizes that follow Dynamic Type, -exact-fit shrink to stay on one line, color limits, rolling digits and a VoiceOver label.',
      oauth: '@exact/oauth signs a person in and keeps them signed in: PKCE in the system browser, refresh, requests with the token, sign-out.',
      observe: 'Send Expo Observe the startup and navigation metrics an Expo app sends, and your own events, errors and user feedback.',
      'over-the-air-updates': 'Signing keys, the deploy block in app.json (store, channels, keys, activation), the genesis release build, push and deploy, and an Update banner from exactDelivery.',
      performance: 'Measure a slow screen, a slow transition or a hitch on a release build, then fix the part that is yours, report Exact\'s and leave the platform\'s.',
      permissions: 'Using @exact/geolocation: a grant line with its purpose string, the four permission states, asking from a press, a denied screen, and answering prompts under the agent.',
      'persisted-setting': 'Marking a root state with persist, testing it with stored and reload, where each host keeps it, forget to reset, the 16 KB type limits, and radios for one choice.',
      'phone-manifest': 'A phone app\'s manifest: orientation, appearance, HTTP, and a public setting.',
      'porting-and-release': 'Port naming and bundle ids, update --without to drop platforms, touch drives against the original, iOS release builds, launch timing, and splitting work among helpers.',
      'ports-and-browsers': 'The port that web, test web and agent web serve on, the Bun and Chrome the launchers use, and the stores a drive keeps or resets.',
      'progressive-tabs': 'A tab keeps its loaded rows when the person returns to it, keeps them beside an error, and shows loading only when its filter changes.',
      properties: 'Property lines (always, after and never refuses) that contract verify searches and Lean confirms, what the receipt records, and what device runs leave unchecked.',
      purchases: 'Gating screens on owned items, delivering each token once then consuming or acknowledging it, store prices, server verification, and purchase tickets under the agent.',
      push: 'Firebase and Expo credentials, a notification channel in app.json, a Bun backend sending data-only pushes via Expo, the ten-second handler budget, and device testing.',
      'random-and-shuffle': 'Deal from exactTime()\'s seed, with a stream for each thing dealt, so shuffles stay replayable and bakeable.',
      'random-rolls': 'Three integer-only fns that turn a seed and a counter into the same dice rolls on runner, web and semantics, with a hold-to-roll example and seeded tests.',
      'report-errors': 'Listeners for error and unhandledrejection that POST reports, reportError for failed answers, which native requests a listener may send, and what the logs keep.',
      'responsive-columns': 'A 280-point flex basis that wraps board columns, a rem basis that restacks a header at large text, sideways scrolling, and paging masonry with an intersect marker.',
      'rest-backend': 'The REST starter\'s read and write failure handling, auth guidance for real apps, and how test, verify and agent find, start, isolate and stop your server and database.',
      'rolling-stat': 'A rotating stat gated on exactViewport\'s screenReader, accessibilityTextSize and prefersReducedMotion, where unknown counts as on and Android large text starts at 1.3.',
      'safe-areas': 'Move an app to content owners and local safe areas: the new properties and var() forms, contract migrate, and what reads differently.',
      'screen-capture': '@exact/screen-capture saves a still of a display, a region, or the window under the pointer on macOS and Windows, where macOS asks for screen recording once.',
      'second-window': 'Link targets that open a route in a separate window or tab, exactPage().name to tell windows apart, a floating panel HUD, and persisted state every window shares.',
      sequencer: 'Polymeter drum lanes played by one sequence: declared sound files, live edits to steps, kit and bpm, resuming from a paused beat, and MIDI output and clock.',
      'settings-window': 'The Mac Settings window opened by a link with the ⌘, shortcut: how it opens, reopens and closes, panes as routes under /settings, an authored target, and agent drives.',
      'shipped-data': 'Bundling read-only data such as a city table as JSON imported by app.ts, and when large or binary files belong in app.json\'s host.ios.resources instead.',
      'sign-in': 'Granting Apple and Google clients, showing the provider\'s own button, nonces, server checks of the ID token, the web return route, sign-out, and agent tickets.',
      'snapback-auth': 'Use the complete mixed identity app for the schema, Contract, TypeScript and browser tests.',
      'snapback-tests': 'Running test web against a local snapback4 dev server: fresh resets, seed.json roster rows, clock drift warnings, and asserting refused mutations with expect refusal.',
      snapback: 'For shared server data, exact new app --snapback writes a guestbook and wires its driver, generated operations and device.',
      'socket-ticket': 'A WebSocket whose server checks the signed-in person at connect opens with a single-use ticket bought over HTTPS with @exact/oauth.',
      'store-update': 'Reading store update status, offering Apple\'s listed version or Play\'s flexible and immediate updates, and laying a fake status under the agent to build the UI.',
      supabase: 'Notes in a Supabase table from the data module: anonymous sign-in, a minute tick that renews the session, writes bound to the user, and libraries that do not run.',
      'suspending-feed': 'A WebSocket feed that stays open while a desktop window is hidden and closes when the host freezes the page.',
      symbols: 'Platform icons by role or SF Symbol name, custom icons in app.forma, labels for symbol-only buttons, tint and dark mode, and sizing with font and object-fit.',
      'system-controls': 'app.json\'s controls are buttons outside the app (Control Center, the Lock Screen, the Action button, a Quick Settings tile) that open a location or run a tool.',
      tabs: 'Use tabs for at least two top-level sections, each with its own route stack.',
      tests: 'app.test.contract drives the app by testId, the same on the web and iOS (bun exact.mjs test web, test ios; verify runs them too).',
      theme: 'Brand colours as light-dark() pairs, roles versus tokens, importing CSS, shadcn or Tailwind themes, AccentColor, setScheme, and contrast checks with forma check.',
      'timer-in-a-component': 'A bounded child owns its timer; an activity gate stops it while hidden.',
      'timer-that-survives-relaunch': 'A stopwatch that keeps its start mark and banked time in persisted state across a quit, why to store dates, and testing it with reload in a contract test.',
      timers: 'A tea countdown driven by a task: every, after and when, computing time left from the end, restarting with key, clock steps in tests, and wait and tolerance options.',
      tips: 'TipKit tips: tip, tipMessage, tipImage and tipDone attributes, stable ids, when the platform shows one, hosts with no tips, and reading tip status in the driver.',
      tools: 'Exposing root actions to Siri, Shortcuts and WebMCP: reads, writes and destroys hints, returns, fails when and available when clauses, the app.json face, and agent calls.',
      'unit-tests': 'Bun tests for a data module: mocking @exact/clipboard with mock.module before importing app.ts, faking fetch to check requests, and isolating process-wide mocks.',
      'usb-hid-serial': 'Listing and opening devices per host (attached lists on desktop and Android, the browser chooser on the web), reading bytes, Linux udev rules, and agent fakes.',
      'wait-for-a-frame-click': 'Wait in app.ts for a click inside a partitioned frame with @exact/browser-automation: arm a listener, click, then await it in one mutation.',
      'waveform-and-tail': 'A chat bubble\'s voice note drawn with two svg elements: a single-path waveform built in app.ts, a tail that meets a square corner, and fills that follow dark mode.',
      'web-look': 'What the web draws for each unstyled control (buttons, segmented controls, app bars, sheets, fields, lists), which styles override it, and wide-window layout and focus.',
      'web-rust-data': 'Chaining host requests from a Rust DataSource\'s answer and parse for paginated syncs, plus store re-asks, parallel reads, randomness, time and native-only gates.',
      'web-sessions': 'Cookie sessions on the web and bearer tokens on native from one adapter, plus CORS headers, refresh and logout rules, CSRF checks, and cookie-only test requests.',
      website: 'A website in Exact: when a page is made, how to serve it, and a setting.',
      'website-hosting': 'Building and serving dist/ locally, then mounting the site under host.web.base in app.json: root discovery files, app-relative routes, and features that need the root.',
      'white-label': 'Several branded store apps sharing one Bun workspace of screens and data code: each brand\'s root, token overrides in app.forma, launch images, grants and signing.',
      'window-bounds': 'Reading a window\'s frame with getWindowBounds, docking it inside a display\'s work area with setBounds, locking its aspect ratio, and macOS/Windows/Linux host behavior.',
    }),
  },
  {
    title: 'Site',
    tab: 'home',
    pages: [
      {
        route: 'components',
        path: '/_components',
        source: 'site/fixtures/components.md',
        hidden: true,
        description: 'Every component the site renders, for its tests.',
      },
    ],
  },
  {
    title: 'Reference',
    tab: 'reference',
    pages: [
      {
        route: 'controls',
        path: '/docs/reference/controls',
        source: 'controls.md',
        description: 'Native and composed UI control coverage across platforms, machine-readable vocabulary, and shadcn theme import.',
      },
      {
        route: 'contractGrammar',
        path: '/docs/reference/contract-grammar',
        source: 'contract-grammar.md',
        split: true,
        description: 'The Contract grammar and vocabulary the compiler accepts: every declaration, element and attribute.',
        sectionDescriptions: {
          'lexical-rules': 'The grammar\'s notation, a file\'s encoding, names, numbers, strings, templates and comments, indentation, the sixteen reserved words and contextual keywords.',
          declarations: 'The grammar of a Contract file\'s declarations, such as shape, fn, source, style, keyframes, routes and component, and the limits the compiler checks on them.',
          'components-and-actions': 'Component sections and members files, slots, child-owned resources and tasks, sequences, Live Activities and MIDI, action call rules, and resource and mutation clauses.',
          views: 'How an element line parses: positional values, attributes, continuation lines and children, and the key that a for loop needs.',
          'expressions-and-types': 'Operator precedence from weakest to strongest, named and positional arguments, record construction, method calls on a value, and list and option types.',
          'authored-tests': 'The test file grammar: launch lines, per-host tests, taps, drags, pinches and typing, assertions on text, layout and pixels, and faked fetches, streams and sources.',
          'standard-functions-and-intrinsics': 'Every stdlib function with its signature, how an app\'s own fn of the same name shadows it, and formatting by locale.',
          'built-in-tags': 'The tags the compiler admits by family, ARIA attributes, CSS shorthands, Exact\'s own properties, buttons and links, Markdown, atoms, keep-awake and orientation lock.',
          events: 'Event bindings and payloads: which events bubble, press, dialogs and media, list scrolling, pointer, clipboard, text selection, form controls, keys and focus order.',
          'host-commands': 'The host commands an action runs as statements, such as focus, navigate, share and haptic, and a working implementation to start from.',
          'semantic-restrictions': 'What the compiler checks after parsing: closed types, complete records, effect-free functions, action snapshots and sends, view roots, scrollers and the route table.',
        },
      },
      {
        route: 'reference',
        path: '/docs/reference/developer',
        source: 'reference.md',
        split: true,
        description: 'Setup and toolchain pins (Bun, nightly Rust, Hermes), Windows and Linux host specifics, the Contract command line, data sources, over-the-air updates and Apple metadata.',
        sectionDescriptions: {
          'runtime-font-families-and-aria-disabled': 'A font-family string read from state or data at run time and the hosts that support it, and aria-disabled on controls and elements with a role.',
          'grouped-section-shadows': 'How box-shadow paints around the card of a grouped list section, when a section refuses a shadow, and which shadow animations work.',
          'a-portal-element-on-each-host': 'What each host does with an element that portal shows inside another box, which of its events follow where it is written, and what does not work yet.',
          'serve-realworld': 'Running the RealWorld web app through the native renderer: a 60 second cache, idle runtime loading, compression, kept wasm builds across deploys and delta downloads.',
          'keep-a-card-under-its-source': 'Anchoring a popover card below the element that opened it with anchor() insets and a flip fallback, browser support for anchor positioning, and native host gaps.',
          'inspect-and-format-contract': 'Contract CLI tooling for editors: migrate for retired spellings, symbols and its element filters, build --json diagnostics, unsaved buffers, source maps and fmt.',
          'contract-evaluation-limits': 'The step, string and value limits on each Contract evaluation, what a trap reports, and what happens to a commit or a binding that reaches a limit.',
          'run-a-terminal-app': 'Build the terminal harness and the LLP reader, and the command line they share with exact-terminal: a launch location, a single run with --print or --json, and headless drives.',
          'run-an-app-from-a-terminal-on-macos': 'exact run and exact install for a Mac app from the terminal, with a shell command of its own, and how the app quits and declares the files and URL schemes it opens.',
          'over-the-air-updates': 'What the update recipe leaves out: signing keys, the origin a binary checks, how to start and continue a stream, what deploy publishes, and when a staged update applies.',
          'install-a-development-build-beside-the-release-one-variants': 'Declare a variant in app.json to install a development or staging build beside the store\'s: its id suffix, name, icons and env, selecting it, and what it shares.',
          'controls-control-center-the-lock-screen-the-action-button-quick-settings': 'Buttons the system draws outside the app: how to declare them in app.json, where each host offers them, Quick Settings tiles on Android, and how to test a press.',
          'apple-bundle-metadata': 'The Info.plist keys and entitlements Exact writes, the vendor SDK keys app.json can add and the ones it refuses, and the layout direction of a Mac app.',
          'apple-privacy-manifests': 'The privacy manifest Exact writes for each Apple bundle, the API reasons it declares, and how an app adds declarations of its own.',
          'open-the-same-development-url-on-apple-hosts': 'Point the browser and an Apple native client at one bun host/web/dev.mjs URL, see what a reload keeps, and drive, attach to and inspect the running app.',
          'generate-typescript-data-source-types': 'Types for app.ts from the Contract, then what a data module can use: fetch, sign-in, notifications and push, devices, media, files, images and canvas, and how to bake it.',
          'package-configuration': 'A package declares the values it takes per target in its exact.json, the app sets them in app.json\'s packages, and the package reads them through context.config.',
          'access-hatches': 'What a hatch hands native code on each host (UIKit controllers, WKWebView, AVPlayer), the app.json roster, Rust overlays on painted hosts, and agent diagnostics.',
          'rust-data-sources': 'Answer the view\'s sources from a Rust data crate: the DataSource methods, app.json setup, wrapped sources, records, GPU requirements and storage, and a two-way socket.',
          'the-six-checks': 'The six checks of a change: build, test, lint, caps, the boot graph and the workspace, with what each covers and what the async lane runs.',
          'installation-page': 'The /.exact/install/ page of every web build, the install methods that app.json configures for each platform, and the development-only iOS method on a Mac.',
          'rust-live-replacement': 'Rust replacement is enabled by default in development and production; app.json\'s rust key disables it or sets a mode for an environment or a platform.',
          'interactive-stress-examples': 'The Messages, Completion Storm and Markdown stress fixtures and their metrics, then intersection visibility, pinch reports, scroll drags and swipes.',
          'timer-options': 'Conditions that let a timer wait, such as wait=frame and wait=scrollend, a tolerance that lets the OS coalesce a wake, and how each host schedules them.',
          'live-time-and-progress': 'The time element\'s formats in the viewer\'s locale and time zone, progress over an interval, and the widget development gallery on Apple.',
        },
      },
      {
        route: 'agentPitfalls',
        path: '/docs/reference/pitfalls',
        source: 'agent-pitfalls.md',
        split: true,
        description: 'Verified footguns in writing Exact apps, each as symptom, cause and what to do.',
        sectionDescriptions: {
          'component-calculations': 'Where to put a large calculation, because a child derive\'s value is not cached, and what a failing calculation does to a binding or a commit.',
          layout: 'Replaced elements that ignore insets, chips that never wrap, headers too wide for a phone, dialogs and sheets that size wrongly, control spacing, dark mode and overlays.',
          'lists-and-scrolling': 'Page scrolling and Safari toolbars on the web, slow taps and hitches in long lists, idle work and timing, card drags, truncated titles, swipes on rows and chat composers.',
          'native-presentation-and-navigation-ios': 'Shared element flights, launch colour flashes, swipe back and sheet dismissal, dark mode contrast, bars absent from screenshots, safe areas, relaunch state, grouped rows.',
          'porting-a-react-native-app': 'What an agent porting a React Native app writes from habit, the warning or refusal it gets, what to write instead, and how to match the original\'s iOS screens.',
          actions: 'Child and stream limits, terminal runs that exit early, reserved names, stale derive reads, secrets, fetch differences between web and native, and npm packages.',
          sound: 'Speech recognizers that need a language download, players silenced by the iPhone switch, sounds that outlast Stop, web audio before a press, and late first beats.',
          'media-session': 'Lock screen and media key controls that disagree with the app: pause state that drifts, skip offsets, and the iOS audio session and background mode a session requires.',
          'gpu-surfaces': 'The CPU cost of moving many labels with a camera on macOS, design tokens on a board, record fields crossing into a surface, and model viewers that block scrolling.',
          input: 'Shortcuts that never fire, Enter in dialogs, right-click menus, dead drag handles, fields that fight typing, swipes and pans on the web and iOS, and lost writes.',
          'driving-and-testing': 'Mocking @exact packages in bun test, simulator taps that miss, misleading screenshots and dates, iframes per host, storage and backend state in drives, Snapback builds.',
          websites: 'Shared elements that fly only when the old page is destroyed, parameterized pages in static builds, query links that stack history, and WebMCP tools held until first use.',
          'working-on-exact-itself': 'Problems contributors hit: SwiftPM and XCTest builds, stale Cargo targets, conformance failures, inflated web size numbers, accessibility actions and package linking.',
          games: 'Flags a new game project refuses, giving it its own identity before the first build, generated wrapper folders to leave alone, and a link to the full game pitfalls list.',
          'access-hatches': 'Access hatch pitfalls: diagnostics that stop gaining keys, frame tickets and layers that cost CPU and memory, clicks on macOS and native accessibility.',
          'transformdragfor-has-one-owner-at-a-time': 'How transformDragFor keeps one owner, then pitfalls in fixtures, game proofs, GPU modules, Apple frameworks, file grants, cached JSON, menus, hover styles and links.',
        },
      },
      {
        route: 'gamePitfalls',
        path: '/docs/reference/game-pitfalls',
        source: 'game-pitfalls.md',
        description: 'Verified footguns in writing Exact games, each as symptom, cause and what to do.',
      },
    ],
  },
  {
    title: 'For AI agents',
    tab: 'home',
    pages: [
      {
        route: 'agents',
        path: '/docs/agents',
        source: 'site/pages/agents.md',
        description: 'Give your coding agent these docs, or let it read any page as Markdown.',
      },
    ],
  },
];

export const searchSuggestions: { title: string; routes: string[] }[] = [
  { title: 'Get started', routes: ['startHere', 'startHereSite'] },
  { title: 'Modules', routes: ['modules'] },
  { title: 'Recipes', routes: ['recipeWebsite', 'recipeNavigationStack', 'recipeFetchLoadingError', 'recipeTests'] },
  { title: 'Learn', routes: ['contractForHumans', 'contractForAgents'] },
];

export const headTitles: Record<string, string> = {
  '/docs': 'Documentation',
  '/docs/recipes/authenticated-images': 'Recipe: authenticated images and presigned URLs',
  '/docs/recipes/declared-source': 'Recipe: a read declared in Contract',
  '/docs/recipes/keep-a-playing-video': 'Recipe: a video that keeps playing into its detail',
  '/docs/recipes/porting-and-release': 'Recipe: porting an app and its release build',
  '/docs/recipes/safe-areas': 'Recipe: content owners and local safe areas',
  '/docs/recipes/socket-ticket': 'Recipe: a WebSocket with a single-use ticket',
  '/docs/recipes/supabase': 'Recipe: a Supabase backend',
  '/docs/recipes/suspending-feed': 'Recipe: release a desktop feed before suspension',
  '/docs/reference/developer/controls-control-center-the-lock-screen-the-action-button-quick-settings': 'Controls outside the app',
  '/docs/reference/developer/install-a-development-build-beside-the-release-one-variants': 'Install a development build beside the release one',
  '/docs/reference/pitfalls/access-hatches': 'Access hatch pitfalls',
};

export const tabs: { id: NavTab; title: string; icon: string }[] = [
  { id: 'home', title: 'Home', icon: 'symbol:icon.home' },
  { id: 'learn', title: 'Learn', icon: 'symbol:icon.book' },
  { id: 'reference', title: 'Reference', icon: 'symbol:icon.file' },
];

// Curated cards for the home page's Explore the docs grid (and its Markdown).
export const homeCards: { route: string; path: string; title: string; description: string; icon: string }[] = [
  {
    route: 'startHere',
    path: '/docs/start',
    title: 'Start here',
    description: 'Build an app with Exact: the idea, the workflow, and the one screen every app starts from.',
    icon: 'symbol:icon.home',
  },
  {
    route: 'startHereSite',
    path: '/docs/start-site',
    title: 'Websites',
    description: 'Prerendered and per-request pages, semantic HTML, CSS layout, and a ~20 KB web runtime.',
    icon: 'symbol:icon.globe',
  },
  {
    route: 'contractForHumans',
    path: '/docs/learn/contract-for-humans',
    title: 'Learn Contract',
    description: 'Contract, the language of an Exact app, from your first component to delivery.',
    icon: 'symbol:icon.book',
  },
  {
    route: 'recipeAfterAWrite',
    path: '/docs/recipes/after-a-write',
    title: 'Recipes',
    description: 'Short answers to common questions, one page each: forms, lists, timers, sign-in, storage, and more.',
    icon: 'symbol:icon.layers',
  },
  {
    route: 'modules',
    path: '/docs/modules',
    title: 'Standard modules',
    description: 'Prebuilt native modules for camera, audio, maps, geolocation, OAuth, and sensors.',
    icon: 'symbol:icon.package',
  },
  {
    route: 'contractGrammar',
    path: '/docs/reference/contract-grammar',
    title: 'Reference',
    description: 'Complete Contract grammar, native control coverage, developer reference, and pitfalls.',
    icon: 'symbol:icon.file',
  },
];

// The home page's For AI agents rows, in its HTML and its Markdown. Each opens a section of pages/agents.md.
export const agentRows: { title: string; detail: string; anchor: string }[] = [
  { title: 'Start prompt', detail: 'The one file to read first', anchor: 'start-prompt' },
  { title: 'Markdown pages', detail: 'Add .md to any page URL', anchor: 'markdown-pages' },
  { title: 'llms.txt', detail: 'Every page in one index', anchor: 'llmstxt' },
  { title: 'sitemap.md', detail: 'Pages with type and prerequisites', anchor: 'sitemapmd' },
  { title: 'Open in your agent', detail: 'Claude, ChatGPT, Cursor, Codex', anchor: 'open-in-your-agent' },
  { title: 'MCP server', detail: 'Read-only Streamable HTTP at /mcp', anchor: 'mcp-server' },
  { title: 'Terminal lookups', detail: "Answers from an app's folder", anchor: 'terminal-lookups' },
  { title: 'Feedback', detail: 'Report an error in a page', anchor: 'feedback' },
];
