(() => {
  const head = document.head;
  const markdownLink = () => head.querySelector('link[rel="alternate"][type="text/markdown"]');
  const robotsMeta = () => head.querySelector('meta[name="robots"]');
  const jsonLdScript = () => head.querySelector('script[type="application/ld+json"]');
  const existingOrNew = (found, tagName, attributes) => found ?? head.appendChild(Object.assign(document.createElement(tagName), attributes));
  const servedUrl = performance.getEntriesByType('navigation')[0]?.name ?? location.href;
  let shownPath = new URL(servedUrl).pathname;
  let latestRequest = 0;

  function show(tags) {
    if (!tags) {
      markdownLink()?.remove();
      robotsMeta()?.remove();
      jsonLdScript()?.remove();
      return;
    }
    existingOrNew(markdownLink(), 'link', { rel: 'alternate', type: 'text/markdown' }).setAttribute('href', tags.markdown);
    if (tags.robots) existingOrNew(robotsMeta(), 'meta', { name: 'robots' }).setAttribute('content', tags.robots);
    else robotsMeta()?.remove();
    existingOrNew(jsonLdScript(), 'script', { type: 'application/ld+json' }).textContent = tags.jsonLd;
  }

  async function followPath() {
    const path = location.pathname;
    if (path === shownPath) return;
    shownPath = path;
    const request = ++latestRequest;
    const tags = await fetch(path === '/' ? '/assets/head.json' : `/assets/head${path}.json`)
      .then(response => (response.ok ? response.json() : null))
      .catch(() => null);
    if (request === latestRequest && location.pathname === path) show(tags);
  }

  new MutationObserver(followPath).observe(head, { childList: true, subtree: true, attributes: true, characterData: true });
  followPath();
})();
