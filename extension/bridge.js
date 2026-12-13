// Talks to the BDownloader app over its local endpoint (127.0.0.1 only).
// The endpoint is described in crates/bd-core/src/bridge.rs.

export const DEFAULT_PORT = 9667;

/** Stored settings, with defaults. */
export async function settings() {
  const stored = await chrome.storage.local.get(["port", "token", "sendCookies"]);
  return {
    port: Number(stored.port) || DEFAULT_PORT,
    token: stored.token || "",
    sendCookies: stored.sendCookies === true,
  };
}

/** Calls the app. Throws when it is not running or refuses the call. */
export async function call(path, { method = "GET", body } = {}) {
  const { port, token } = await settings();
  const headers = {};
  if (token) headers.Authorization = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(`http://127.0.0.1:${port}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    cache: "no-store",
    credentials: "omit",
  });
  const data = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(data.error || `HTTP ${response.status}`);
    error.code = data.error || String(response.status);
    throw error;
  }
  return data;
}

/** "ok", "unpaired" or "offline", with the waiting pages when ok. */
export async function status() {
  try {
    const hello = await call("/v1/hello");
    if (!hello.paired) return { state: "unpaired", version: hello.version };
    const { waiting } = await call("/v1/status");
    return { state: "ok", version: hello.version, waiting: waiting || [] };
  } catch {
    return { state: "offline" };
  }
}

export async function pair(code) {
  const { token } = await call("/v1/pair", { method: "POST", body: { code } });
  await chrome.storage.local.set({ token });
}

export async function forget() {
  await chrome.storage.local.remove("token");
}

/** Whether the user let the extension read cookies of every site. */
export function cookieAccess() {
  return chrome.permissions.contains({ origins: ["<all_urls>"] });
}
