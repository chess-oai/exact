// @exact/background-transfer on the web (LLP 1133.017 D17): `later`. Background
// Fetch needs a service worker, and exact2's web build hosts no runner in one,
// so `backgroundFetchStatus().available` is false, a transfer is
// `NotSupportedError`, and an app uses `fetch` while the page is open.
// `retireBackgroundFetch` answers nothing and is `unsupported` on the web, so
// the page runtime does not call it here (LLP 1133.004 D5).

export function implementation() {
  const refused = async () => ({ error: 'NotSupportedError' });
  return {
    backgroundFetch: refused,
    abortBackgroundFetch: refused,
    async backgroundFetchRegistration() { return null; },
    async backgroundFetchIds() { return []; },
    async backgroundFetchStatus() { return { available: false, state: 'unknown' }; },
    release() {},
    dispose() {},
  };
}
