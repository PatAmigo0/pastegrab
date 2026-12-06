// Shared WebExtension API shim and dynamic browser identification.
const extApi = typeof browser !== "undefined" ? browser : chrome;

function detectBrowserIdentity() {
  const ua = typeof navigator !== "undefined" && navigator.userAgent ? navigator.userAgent : "";
  const brands =
    typeof navigator !== "undefined" &&
    navigator.userAgentData &&
    Array.isArray(navigator.userAgentData.brands)
      ? navigator.userAgentData.brands.map((b) => String(b.brand || "").toLowerCase())
      : [];

  if (ua.includes("YaBrowser/") || brands.some((b) => b.includes("yandex"))) {
    return { id: "yandex", name: "Yandex Browser" };
  }
  if (ua.includes("Edg/") || brands.some((b) => b.includes("edge"))) {
    return { id: "edge", name: "Microsoft Edge" };
  }
  if (ua.includes("OPR/") || brands.some((b) => b.includes("opera"))) {
    return { id: "opera", name: "Opera" };
  }
  if (ua.includes("Vivaldi/") || brands.some((b) => b.includes("vivaldi"))) {
    return { id: "vivaldi", name: "Vivaldi" };
  }
  if (brands.some((b) => b.includes("brave"))) {
    return { id: "brave", name: "Brave" };
  }
  if (ua.includes("Firefox/")) {
    return { id: "firefox", name: "Firefox" };
  }
  if (ua.includes("Chrome/") || brands.some((b) => b.includes("google chrome"))) {
    return { id: "chrome", name: "Google Chrome" };
  }
  return { id: "chromium", name: "Chromium" };
}

function makePeerId() {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function decodeBase64(b64) {
  if (!b64) return null;
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

function actionApi() {
  return extApi.action || extApi.browserAction;
}
