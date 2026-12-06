// Streams HTTP fetches through the browser network stack back to pastegrab over localhost.
const CHUNK_LIMIT = 1024 * 1024;
const SKIP_HEADERS = new Set([
  "host",
  "content-length",
  "connection",
  "accept-encoding",
  "cookie",
  "user-agent",
  "referer",
  "origin",
  "proxy-authorization",
  "proxy-connection",
]);

function splitRequestHeaders(rawHeaders) {
  const safe = {};
  const special = {};
  if (!rawHeaders || typeof rawHeaders !== "object") {
    return { safe, special };
  }
  for (const key of Object.keys(rawHeaders)) {
    if (!Object.hasOwn(rawHeaders, key)) continue;
    const value = String(rawHeaders[key]);
    const lower = key.toLowerCase();
    if (lower === "referer" || lower === "origin") {
      special[key] = value;
      continue;
    }
    if (SKIP_HEADERS.has(lower) || lower.startsWith("sec-")) {
      continue;
    }
    safe[key] = value;
  }
  return { safe, special };
}

function collectResponseHeaders(headers) {
  // The browser hands over a decoded body, so its length holds only when nothing was encoded.
  const encoding = (headers.get("content-encoding") || "identity").toLowerCase();
  const decoded = encoding !== "identity";
  const list = [];
  headers.forEach((value, name) => {
    const lower = name.toLowerCase();
    if (lower === "content-encoding" || lower === "transfer-encoding") {
      return;
    }
    if (lower === "content-length" && decoded) {
      return;
    }
    list.push([name, value]);
  });
  return list;
}

async function postBridge(bridge, path, body, contentType) {
  const headers = { "X-Pastegrab-Token": bridge.token };
  if (contentType) {
    headers["Content-Type"] = contentType;
  }
  return fetch(`${bridge.baseUrl}${path}`, {
    method: "POST",
    headers,
    body,
  });
}

async function flushChunks(bridge, jobId, reader, controller) {
  let seq = 0;
  let pending = [];
  let pendingLen = 0;

  async function sendPending() {
    if (pendingLen === 0) return true;
    let payload;
    if (pending.length === 1) {
      payload = pending[0];
    } else {
      payload = new Uint8Array(pendingLen);
      let offset = 0;
      for (const part of pending) {
        payload.set(part, offset);
        offset += part.byteLength;
      }
    }
    pending = [];
    pendingLen = 0;
    const resp = await postBridge(
      bridge,
      `/peer/chunk?job_id=${encodeURIComponent(jobId)}&seq=${seq}`,
      payload,
      "application/octet-stream",
    );
    seq += 1;
    if (resp.status === 410 || !resp.ok) {
      controller.abort();
      return false;
    }
    return true;
  }

  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      return sendPending();
    }
    if (value && value.byteLength > 0) {
      pending.push(value);
      pendingLen += value.byteLength;
      if (pendingLen >= CHUNK_LIMIT) {
        const ok = await sendPending();
        if (!ok) return false;
      }
    }
  }
}

// A bot filter can refuse a fetched page that opens fine as a real visit, so a refused page is
// read from a tab: one already showing it, or a muted background tab opened for it.
const PAGE_LOAD_LIMIT_MS = 30000;

function refusedPage(method, resp) {
  const type = (resp.headers.get("content-type") || "").toLowerCase();
  return method === "GET" && resp.status === 403 && type.includes("text/html");
}

function withoutFragment(url) {
  const at = url.indexOf("#");
  return at < 0 ? url : url.slice(0, at);
}

function waitForLoad(tabId) {
  return new Promise((resolve, reject) => {
    const done = (finish) => {
      clearTimeout(timer);
      extApi.tabs.onUpdated.removeListener(listener);
      finish();
    };
    const timer = setTimeout(
      () => done(() => reject(new Error("page load timed out"))),
      PAGE_LOAD_LIMIT_MS,
    );
    function listener(id, change, tab) {
      if (id === tabId && change.status === "complete") done(() => resolve(tab));
    }
    extApi.tabs.onUpdated.addListener(listener);
    extApi.tabs
      .get(tabId)
      .then((tab) => {
        if (tab.status === "complete") done(() => resolve(tab));
      })
      .catch(() => {});
  });
}

async function openBackgroundTab(url) {
  try {
    const tab = await extApi.tabs.create({ url, active: false });
    return { tabId: tab.id, close: () => extApi.tabs.remove(tab.id) };
  } catch (_) {
    const win = await extApi.windows.create({ url, focused: false, state: "minimized" });
    return { tabId: win.tabs[0].id, close: () => extApi.windows.remove(win.id) };
  }
}

async function pageFromTab(url) {
  const wanted = withoutFragment(url);
  const tabs = await extApi.tabs.query({});
  const open = tabs.find(
    (tab) => tab.status === "complete" && tab.url && withoutFragment(tab.url) === wanted,
  );
  if (open) {
    return { url: open.url, ...(await platformAdapter.readPage(open.id)) };
  }
  const opened = await openBackgroundTab(url);
  try {
    extApi.tabs.update(opened.tabId, { muted: true }).catch(() => {});
    const tab = await waitForLoad(opened.tabId);
    return { url: tab.url || url, ...(await platformAdapter.readPage(opened.tabId)) };
  } finally {
    opened.close().catch(() => {});
  }
}

async function relayPage(bridge, jobId, page) {
  const bytes = new TextEncoder().encode(page.html);
  const head = await postBridge(
    bridge,
    `/peer/head?job_id=${encodeURIComponent(jobId)}`,
    JSON.stringify({
      status: page.status,
      url: page.url,
      headers: [
        ["Content-Type", "text/html; charset=utf-8"],
        ["Content-Length", String(bytes.length)],
      ],
    }),
    "application/json",
  );
  if (head.status === 410 || !head.ok) return;
  for (let at = 0, seq = 0; at < bytes.length; at += CHUNK_LIMIT, seq += 1) {
    const sent = await postBridge(
      bridge,
      `/peer/chunk?job_id=${encodeURIComponent(jobId)}&seq=${seq}`,
      bytes.subarray(at, at + CHUNK_LIMIT),
      "application/octet-stream",
    );
    if (sent.status === 410 || !sent.ok) return;
  }
  await postBridge(bridge, `/peer/end?job_id=${encodeURIComponent(jobId)}`, "", "text/plain");
}

async function executeFetchJob(bridge, job) {
  const jobId = job.job_id;
  const controller = new AbortController();
  try {
    const { safe, special } = splitRequestHeaders(job.headers);
    const method = (job.method || "GET").toUpperCase();
    const init = {
      method,
      headers: safe,
      credentials: "include",
      redirect: "follow",
      signal: controller.signal,
    };
    if (method !== "GET" && method !== "HEAD" && job.body_b64) {
      init.body = decodeBase64(job.body_b64);
    }

    const resp = await platformAdapter.withSpecialHeaders(job.url, special, () =>
      fetch(job.url, init),
    );
    const headers = collectResponseHeaders(resp.headers);
    if (refusedPage(method, resp)) {
      let page = null;
      try {
        page = await pageFromTab(resp.url || job.url);
      } catch (err) {
        headers.push(["X-Pastegrab-Page-Error", String((err && err.message) || err)]);
      }
      if (page) {
        controller.abort();
        await relayPage(bridge, jobId, page);
        return;
      }
    }
    const headPayload = JSON.stringify({
      status: resp.status,
      url: resp.url || job.url,
      headers,
    });
    const headResp = await postBridge(
      bridge,
      `/peer/head?job_id=${encodeURIComponent(jobId)}`,
      headPayload,
      "application/json",
    );
    if (headResp.status === 410 || !headResp.ok) {
      controller.abort();
      return;
    }

    if (resp.body && method !== "HEAD") {
      const reader = resp.body.getReader();
      const finished = await flushChunks(bridge, jobId, reader, controller);
      if (!finished) return;
    }

    await postBridge(bridge, `/peer/end?job_id=${encodeURIComponent(jobId)}`, "", "text/plain");
  } catch (err) {
    const message = err && err.message ? String(err.message) : "browser fetch failed";
    await postBridge(
      bridge,
      `/peer/error?job_id=${encodeURIComponent(jobId)}`,
      JSON.stringify({ error: message }),
      "application/json",
    ).catch(() => {});
  }
}
