// Chromium MV3 adapter: injects Referer/Origin via declarativeNetRequest session rules.
let nextDnrRuleId = 10000;

function allocRuleId() {
  nextDnrRuleId = nextDnrRuleId >= 90000 ? 10000 : nextDnrRuleId + 1;
  return nextDnrRuleId;
}

const platformAdapter = {
  async withSpecialHeaders(url, specialHeaders, fn) {
    const entries = Object.entries(specialHeaders).filter(
      ([, value]) => typeof value === "string" && value.length > 0,
    );
    if (entries.length === 0 || !extApi.declarativeNetRequest) {
      return fn();
    }
    const ruleId = allocRuleId();
    const requestHeaders = entries.map(([header, value]) => ({
      header,
      operation: "set",
      value,
    }));
    const rule = {
      id: ruleId,
      priority: 1,
      action: { type: "modifyHeaders", requestHeaders },
      condition: {
        urlFilter: url,
        resourceTypes: ["xmlhttprequest", "other"],
      },
    };
    try {
      await extApi.declarativeNetRequest.updateSessionRules({
        addRules: [rule],
        removeRuleIds: [ruleId],
      });
    } catch (_) {
      return fn();
    }
    try {
      return await fn();
    } finally {
      extApi.declarativeNetRequest
        .updateSessionRules({ removeRuleIds: [ruleId] })
        .catch(() => {});
    }
  },

  async readPage(tabId) {
    const [frame] = await extApi.scripting.executeScript({
      target: { tabId },
      func: () => {
        const visit = performance.getEntriesByType("navigation")[0];
        return {
          html: document.documentElement.outerHTML,
          status: (visit && visit.responseStatus) || 200,
        };
      },
    });
    return frame.result;
  },

  scheduleKeepAlive(onWake) {
    if (!extApi.alarms) return;
    extApi.alarms.create("pastegrab-bridge-wake", { periodInMinutes: 0.5 });
    extApi.alarms.onAlarm.addListener((alarm) => {
      if (alarm && alarm.name === "pastegrab-bridge-wake") {
        onWake();
      }
    });
  },
};
