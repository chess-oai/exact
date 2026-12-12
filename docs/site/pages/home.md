# Exact Documentation

Exact is an agent-native, all-platform app framework from Expo. Build fast, native apps for the web, iOS, macOS, Android, Linux, and more.

## Built on three principles

### Agent native

Built around the agent loop: coding agents build, run, see, operate, and verify real apps on every platform through one deterministic driver.

### Speed is king

100 ms cold starts, 100 ms edit-to-present reloads, zero app JavaScript before first pixel, and a ~20 KB web runtime, held to hard budgets.

### Platform native

UIKit on iOS, AppKit on macOS, and the DOM on the web. Apps use each platform's native defaults, with full control over layout, motion, graphics, shaders, and native APIs whenever you want it.

## Set up Exact

Give this prompt to your coding agent. It makes an app, installs the tools it needs and starts its dev loop. It asks before installing Bun or Rust.

```prompt Start a hello world app
Start a new hello world project for me using Expo Exact.

1. Exact has no npm package: you work from a checkout of its repository. If this folder has `scripts/exact.mjs`, it is the checkout. If not, and it has an `exact` folder with `scripts/exact.mjs`, that is the checkout. If its `exact` folder is something else, ask me for another folder: one that has `scripts/exact.mjs` is the checkout, and for one that does not exist yet, run `git clone https://github.com/expo/exact.git <folder>`. Otherwise run `git clone https://github.com/expo/exact.git` here, which makes the checkout in an `exact` folder.

2. In the checkout, run `bun scripts/exact.mjs new ../hello`, which makes the app in a `hello` folder next to the checkout. It needs Bun 1.4.2 or later: if Bun is missing or older, ask me before you install it. If it says that folder already exists, ask me for another name and run it again with that name. Then `cd` into the app's folder.

3. Run `bun .exact/checkout/scripts/exact.mjs setup --platform web`: the app's `.exact/checkout` is a link to the checkout. It downloads Exact's packages and Chromium, and may download Rust toolchains and crates. That is expected. If it says rustup is not on PATH, this computer has no prebuilt tools for this checkout and builds them with Rust: ask me before you install rustup, then run it again. If I decline, stop there.

4. Run `bun exact.mjs test web`. If it fails, show me the output and stop.

5. Start `bun exact.mjs web` in the background, or tell me to run it if you cannot. Wait for the line that starts with `http://` and give me that URL.

6. Then ask me which other platforms I want this app on: iOS, macOS, Android, Linux or Windows. Leave out, and tell me, any that this computer cannot build: macOS needs a Mac, iOS a Mac or Linux, and Windows needs Windows. If any are left, run `bun .exact/checkout/scripts/exact.mjs setup` once for all of them. It needs rustup: ask me before you install it. Then run `bun exact.mjs docs platform checks` once and follow its table's row for each platform, to check the app and open it. Keep the dev loop from step 5: where the table starts one, use it instead, with the URL it printed. Tell me if a platform still cannot be built.

Do not edit `app.contract`, `app.ts` or `app.json` yourself. A platform command may add its platform to `app.json`; keep that change.
```
