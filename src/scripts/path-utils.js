// Shared cross-platform path normalization helpers.

export function normalizePath(raw) {
  return String(raw || "")
    .trim()
    .replaceAll("\\", "/")
    .replace(/^\/\/\?\/UNC\//i, "//")
    .replace(/^\/\/\?\//, "")
    .replace(/\/+$/, "");
}

export function normalizePathKey(raw) {
  const s = normalizePath(raw);
  return /^(?:[a-z]:\/|\/\/)/i.test(s) ? s.toLowerCase() : s;
}

export function basenameOf(raw, fallback = "") {
  const clean = normalizePath(raw);
  if (!clean) return fallback;
  const last = clean.split("/").filter(Boolean).pop();
  return last || fallback;
}
