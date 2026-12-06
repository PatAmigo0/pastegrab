"""yt-dlp networking plugin that relays HTTP(S) requests through pastegrab's browser bridge."""

import base64
import http.client
import json
import os
import urllib.parse

from yt_dlp.networking.common import (
    Features,
    Request,
    Response,
    register_preference,
    register_rh,
)
from yt_dlp.networking.exceptions import (
    HTTPError,
    TransportError,
    UnsupportedRequest,
)
from yt_dlp.networking.impersonate import ImpersonateRequestHandler, ImpersonateTarget


def _bridge_config():
    url = os.environ.get("PASTEGRAB_BRIDGE_URL", "").strip()
    token = os.environ.get("PASTEGRAB_BRIDGE_TOKEN", "").strip()
    peer = os.environ.get("PASTEGRAB_BRIDGE_PEER", "").strip()
    if not url or not token:
        return None
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme != "http" or parsed.hostname != "127.0.0.1" or not parsed.port:
        return None
    return parsed.port, token, peer


class _BridgeResponse(Response):
    """Wraps an http.client.HTTPResponse from localhost so closing releases the socket."""

    def __init__(self, conn, raw_resp, url, headers_list, status):
        self._conn = conn
        super().__init__(fp=raw_resp, url=url, headers={}, status=status)
        for pair in headers_list:
            if isinstance(pair, (list, tuple)) and len(pair) == 2:
                self.headers.add_header(str(pair[0]), str(pair[1]))

    def close(self):
        try:
            super().close()
        finally:
            try:
                self._conn.close()
            except Exception:
                pass


@register_rh
class PastegrabBrowserRH(ImpersonateRequestHandler):
    RH_NAME = "pastegrab_browser"
    _SUPPORTED_URL_SCHEMES = ("http", "https")
    _SUPPORTED_PROXY_SCHEMES = ("http", "https", "socks4", "socks4a", "socks5", "socks5h")
    _SUPPORTED_FEATURES = (Features.NO_PROXY, Features.ALL_PROXY)
    _SUPPORTED_IMPERSONATE_TARGET_MAP = {
        ImpersonateTarget("chrome", "109", "windows", "8.1"): True,
        ImpersonateTarget("edge", "109", "windows", "8.1"): True,
        ImpersonateTarget("firefox", "115", "windows", "8.1"): True,
        ImpersonateTarget("safari", "17", "macos", "14"): True,
    }

    def _check_extensions(self, extensions):
        super()._check_extensions(extensions)
        extensions.pop("cookiejar", None)
        extensions.pop("timeout", None)
        extensions.pop("legacy_ssl", None)
        extensions.pop("keep_header_casing", None)
        extensions.pop("impersonate", None)

    def _validate(self, request: Request):
        if _bridge_config() is None:
            raise UnsupportedRequest("pastegrab browser bridge is inactive")
        super()._validate(request)

    def _send(self, request: Request):
        cfg = _bridge_config()
        if cfg is None:
            raise UnsupportedRequest("pastegrab browser bridge is inactive")
        port, token, peer = cfg

        req_headers = self._get_impersonate_headers(request)
        data = request.data
        if data is None:
            body = b""
        elif isinstance(data, (bytes, bytearray)):
            body = bytes(data)
        elif hasattr(data, "read"):
            body = data.read()
        else:
            body = b"".join(data)

        meta = {
            "url": request.url,
            "method": request.method or ("POST" if body else "GET"),
            "headers": {str(k): str(v) for k, v in req_headers.items()},
        }
        meta_b64 = base64.b64encode(json.dumps(meta).encode("utf-8")).decode("ascii")
        timeout = self._calculate_timeout(request)
        if not timeout or timeout < 30:
            timeout = 60

        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
        try:
            wire_headers = {
                "X-Pastegrab-Token": token,
                "X-Pastegrab-Meta": meta_b64,
                "Content-Type": "application/octet-stream",
                "Content-Length": str(len(body)),
            }
            if peer:
                wire_headers["X-Pastegrab-Peer"] = peer
            conn.request("POST", "/fetch", body=body, headers=wire_headers)
            raw = conn.getresponse()
        except Exception as err:
            conn.close()
            raise TransportError(f"pastegrab-bridge-transport: {err}", cause=err) from err

        err_kind = raw.getheader("X-Pastegrab-Bridge-Error")
        if raw.status != 200 or err_kind:
            detail = raw.read(4096).decode("utf-8", "replace").strip()
            conn.close()
            if err_kind == "unavailable" or raw.status == 503:
                raise TransportError(
                    f"pastegrab-bridge-unavailable: {detail or 'no browser extension connected'}"
                )
            raise TransportError(
                f"pastegrab-bridge-error: {detail or f'HTTP {raw.status}'}"
            )

        resp_meta_b64 = raw.getheader("X-Pastegrab-Response") or ""
        try:
            resp_meta = json.loads(base64.b64decode(resp_meta_b64).decode("utf-8"))
        except Exception as err:
            conn.close()
            raise TransportError("pastegrab-bridge-error: malformed response metadata", cause=err) from err

        status = int(resp_meta.get("status", 200))
        final_url = str(resp_meta.get("url") or request.url)
        headers_list = resp_meta.get("headers") or []
        wrapped = _BridgeResponse(conn, raw, final_url, headers_list, status)
        if status >= 400:
            raise HTTPError(wrapped)
        return wrapped


@register_preference(PastegrabBrowserRH)
def pastegrab_browser_preference(_rh, _request):
    return 100_000 if _bridge_config() is not None else -10_000
