type PinParts = {
  scheme: string;
  host: string;
  port: number;
  path: string;
};

/** Mirrors `paths::same_pin`: http and https match, `www` does not count, and a page under the pin matches. */
export function samePin(pin: string, url: string) {
  const left = pinParts(pin);
  const right = pinParts(url);
  if (!left || !right) {
    return false;
  }
  return schemesMatch(left.scheme, right.scheme) && left.host === right.host && portsMatch(left, right) && pathsAlign(left.path, right.path);
}

/** True when `url` is a saved pin or a page under one. */
export function matchesPinned(url: string, pins: readonly string[]) {
  return pins.some((pin) => samePin(pin, url));
}

function pinParts(raw: string): PinParts | null {
  const trimmed = raw.trim();
  if (!trimmed) {
    return null;
  }
  if (trimmed.slice(0, 5).toLowerCase() === "ce://") {
    const page = (trimmed.slice(5).split(/[?#]/)[0] ?? "").replace(/^\/+|\/+$/g, "").toLowerCase();
    return { scheme: "ce", host: page, port: 0, path: "" };
  }
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  const hostname = url.hostname.toLowerCase();
  const host = hostname.startsWith("www.") ? hostname.slice(4) : hostname;
  const scheme = url.protocol.replace(/:$/, "").toLowerCase();
  let path = url.pathname;
  while (path.endsWith("/")) {
    path = path.slice(0, -1);
  }
  if (path === "/") {
    path = "";
  }
  const port = url.port ? Number(url.port) : knownPort(scheme);
  return { scheme, host, port, path };
}

function knownPort(scheme: string) {
  if (scheme === "http" || scheme === "ws") {
    return 80;
  }
  if (scheme === "https" || scheme === "wss") {
    return 443;
  }
  if (scheme === "ftp") {
    return 21;
  }
  return 0;
}

function schemesMatch(left: string, right: string) {
  return left === right || ((left === "http" || left === "https") && (right === "http" || right === "https"));
}

function defaultPort(parts: PinParts) {
  return (parts.scheme === "http" && parts.port === 80) || (parts.scheme === "https" && parts.port === 443);
}

function portsMatch(left: PinParts, right: PinParts) {
  return (
    left.port === right.port ||
    (left.scheme !== right.scheme && schemesMatch(left.scheme, right.scheme) && defaultPort(left) && defaultPort(right))
  );
}

function pathsAlign(left: string, right: string) {
  if (left === right) {
    return true;
  }
  const [shorter, longer] = left.length <= right.length ? [left, right] : [right, left];
  return longer.startsWith(shorter) && (shorter.length === 0 || longer.slice(shorter.length).startsWith("/"));
}
