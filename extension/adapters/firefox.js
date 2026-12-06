// Firefox adapter: injects Referer/Origin via blocking webRequest on the matched URL.
const platformAdapter = {
  async withSpecialHeaders(url, specialHeaders, fn) {
    const entries = Object.entries(specialHeaders).filter(
      ([, value]) => typeof value === "string" && value.length > 0,
    );
    if (entries.length === 0 || !extApi.webRequest || !extApi.webRequest.onBeforeSendHeaders) {
      return fn();
    }
    const listener = (details) => {
      if (details.url !== url) return {};
      const kept = (details.requestHeaders || []).filter(
        (h) => !entries.some(([name]) => name.toLowerCase() === h.name.toLowerCase()),
      );
      for (const [name, value] of entries) {
        kept.push({ name, value });
      }
      return { requestHeaders: kept };
    };
    extApi.webRequest.onBeforeSendHeaders.addListener(
      listener,
      { urls: ["<all_urls>"] },
      ["blocking", "requestHeaders"],
    );
    try {
      return await fn();
    } finally {
      extApi.webRequest.onBeforeSendHeaders.removeListener(listener);
    }
  },

  async readPage(tabId) {
    const [page] = await extApi.tabs.executeScript(tabId, {
      code:
        "({ html: document.documentElement.outerHTML, " +
        "status: (performance.getEntriesByType('navigation')[0] || {}).responseStatus || 200 })",
    });
    return page;
  },

  scheduleKeepAlive() {
    // Persistent MV2 background page stays loaded while Firefox is open.
  },
};
