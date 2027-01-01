// Browser-only fixture: no cleartext or fingerprints are persisted.
let count = 0;
export function preview(command) {
  if (command === "remember") count++;
  if (command === "clear") count = 0;
  let overridden = false;
  try {
    overridden = JSON.parse(localStorage.getItem("hub.plugins.preview.v1") || "{}").magpie?.enabled === true;
  } catch {}
  return { memory: count, overridden };
}
