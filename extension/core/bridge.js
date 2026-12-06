// Native Messaging lifecycle, localhost long-poll loop, and toolbar click handler.
const HOST_NAME = "io.pastegrab.bridge";
const EXT_VERSION = extApi.runtime.getManifest().version || "0.5.0";
const IDENTITY = detectBrowserIdentity();
const PEER_ID = makePeerId();

let nativePort = null;
let activeBridge = null;
let pollRunning = false;
let retryTimer = null;

function setBadge(text, color) {
  const act = actionApi();
  if (!act || !act.setBadgeText) return;
  act.setBadgeText({ text });
  if (color && act.setBadgeBackgroundColor) {
    act.setBadgeBackgroundColor({ color });
  }
}

function flashBadge(text, color) {
  setBadge(text, color);
  setTimeout(() => {
    setBadge("", "#4caf50");
  }, 2200);
}

function scheduleReconnect(delayMs) {
  if (retryTimer !== null) return;
  retryTimer = setTimeout(() => {
    retryTimer = null;
    ensureNativeConnected();
    requestDiscovery();
  }, delayMs);
}

function requestDiscovery() {
  if (!nativePort) return;
  try {
    nativePort.postMessage({
      type: "discover",
      peer_id: PEER_ID,
      browser_id: IDENTITY.id,
      browser_name: IDENTITY.name,
      version: EXT_VERSION,
    });
  } catch (_) {
    nativePort = null;
    scheduleReconnect(3000);
  }
}

function ensureNativeConnected() {
  if (nativePort) return nativePort;
  try {
    const port = extApi.runtime.connectNative(HOST_NAME);
    nativePort = port;
    port.onMessage.addListener((msg) => {
      if (!msg || typeof msg !== "object") return;
      if (msg.type === "bridge_info" && msg.port && msg.token) {
        startBridgeSession(msg.port, msg.token);
      } else if (msg.type === "no_app") {
        activeBridge = null;
        scheduleReconnect(4000);
      } else if (msg.type === "enqueued") {
        flashBadge("OK", "#2e7d32");
      } else if (msg.type === "error") {
        flashBadge("!", "#c62828");
      }
    });
    port.onDisconnect.addListener(() => {
      nativePort = null;
      activeBridge = null;
      scheduleReconnect(5000);
    });
    return port;
  } catch (_) {
    nativePort = null;
    scheduleReconnect(5000);
    return null;
  }
}

function startBridgeSession(port, token) {
  const baseUrl = `http://127.0.0.1:${port}`;
  if (activeBridge && activeBridge.baseUrl === baseUrl && activeBridge.token === token) {
    if (!pollRunning) {
      runPollLoop(activeBridge);
    }
    return;
  }
  activeBridge = { baseUrl, token };
  runPollLoop(activeBridge);
}

async function registerPeer(bridge) {
  const resp = await postBridge(
    bridge,
    "/peer/register",
    JSON.stringify({
      peer_id: PEER_ID,
      browser_id: IDENTITY.id,
      browser_name: IDENTITY.name,
      version: EXT_VERSION,
    }),
    "application/json",
  );
  return resp.ok;
}

async function runPollLoop(bridge) {
  if (pollRunning) return;
  pollRunning = true;
  try {
    const registered = await registerPeer(bridge);
    if (!registered) {
      activeBridge = null;
      scheduleReconnect(3000);
      return;
    }
    while (activeBridge === bridge) {
      const resp = await fetch(
        `${bridge.baseUrl}/peer/next?peer_id=${encodeURIComponent(PEER_ID)}&timeout=25`,
        {
          method: "GET",
          headers: { "X-Pastegrab-Token": bridge.token },
        },
      );
      if (resp.status === 204) {
        continue;
      }
      if (resp.status === 401 || resp.status === 404) {
        activeBridge = null;
        scheduleReconnect(2000);
        return;
      }
      if (!resp.ok) {
        activeBridge = null;
        scheduleReconnect(3000);
        return;
      }
      const job = await resp.json();
      if (job && job.job_id && job.url) {
        // Dispatch concurrently so yt-dlp's parallel HLS segments run in parallel.
        executeFetchJob(bridge, job);
      }
    }
  } catch (_) {
    if (activeBridge === bridge) {
      activeBridge = null;
    }
    scheduleReconnect(3000);
  } finally {
    pollRunning = false;
  }
}

const toolbar = actionApi();
if (toolbar && toolbar.onClicked) {
  toolbar.onClicked.addListener((tab) => {
    const url = tab && typeof tab.url === "string" ? tab.url : "";
    if (!url.startsWith("http://") && !url.startsWith("https://")) {
      flashBadge("!", "#cc6600");
      return;
    }
    const port = ensureNativeConnected();
    if (!port) {
      flashBadge("!", "#c62828");
      return;
    }
    try {
      port.postMessage({
        type: "enqueue",
        url,
        title: tab && typeof tab.title === "string" ? tab.title : "",
        peer_id: PEER_ID,
        browser_id: IDENTITY.id,
        browser_name: IDENTITY.name,
        version: EXT_VERSION,
      });
    } catch (_) {
      nativePort = null;
      flashBadge("!", "#c62828");
    }
  });
}

// The worker starts with the browser only for an event it listens to.
const connectNow = () => {
  ensureNativeConnected();
  requestDiscovery();
};
extApi.runtime.onStartup.addListener(connectNow);
extApi.runtime.onInstalled.addListener(connectNow);

platformAdapter.scheduleKeepAlive(() => {
  ensureNativeConnected();
  if (!activeBridge) {
    requestDiscovery();
  }
});

ensureNativeConnected();
requestDiscovery();
