// Streams HTTP fetches through the browser network stack back to pastegrab over localhost.
const CHUNK_LIMIT = 512 * 1024;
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
    const merged = new Uint8Array(pendingLen);
    let offset = 0;
    for (const part of pending) {
      merged.set(part, offset);
      offset += part.byteLength;
    }
    pending = [];
    pendingLen = 0;
    const resp = await postBridge(
      bridge,
      `/peer/chunk?job_id=${encodeURIComponent(jobId)}&seq=${seq}`,
      merged,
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
    const headPayload = JSON.stringify({
      status: resp.status,
      url: resp.url || job.url,
      headers: collectResponseHeaders(resp.headers),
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
