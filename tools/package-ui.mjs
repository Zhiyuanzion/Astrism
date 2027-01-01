// Build one independently distributable V2 UI. Node built-ins only.
import { readdir, readFile, lstat } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const packages = resolve(dirname(fileURLToPath(import.meta.url)), "../packages");
const idPattern = /^[a-z][a-z0-9-]{1,47}$/;
const isText = /\.(js|mjs|cjs|css|html|json|svg|txt|py|sh|ps1)$/i;
const isAsset = /\.(webp|png|jpe?g|gif|woff2|ttf)$/i;

export async function buildUI(id) {
  if (!idPattern.test(id)) throw Error("Invalid plugin id: " + id);
  const root = join(packages, id);
  const { uiIncludes = [], ...manifest } = JSON.parse(await readFile(join(root, "package.json"), "utf8"));
  if (manifest.id !== id || manifest.apiVersion !== 2) throw Error("Invalid package: " + id);
  const files = Object.create(null), assets = Object.create(null);
  async function add(path, name) {
    const stat = await lstat(path);
    if (stat.isDirectory()) {
      for (const child of (await readdir(path)).sort()) {
        if (child.startsWith(".")) continue;
        if (!/^[\w.-]+$/.test(child)) throw Error("Invalid plugin filename: " + child);
        await add(join(path, child), name ? name + "/" + child : child);
      }
      return;
    }
    if (!stat.isFile() || !(isText.test(name) || isAsset.test(name))) throw Error("Unsupported UI file: " + path);
    if (name in files || name in assets) throw Error("Duplicate package file: " + name);
    if (isText.test(name)) files[name] = await readFile(path, "utf8");
    else assets[name] = await readFile(path, "base64");
  }
  if ((await readdir(root)).includes("ui")) await add(join(root, "ui"), "");
  // Pin a copy of shared UI helpers in each release. A package must not read
  // any other installed package's files to run or upgrade independently.
  for (const include of uiIncludes) {
    const [provider, ...parts] = include.split("/");
    if (!idPattern.test(provider) || !parts.length || !parts.every(x => /^[\w-][\w.-]*$/.test(x)))
      throw Error("Invalid UI include: " + include);
    await add(join(packages, provider, "ui", ...parts), parts.join("/"));
  }
  for (const field of ["entry", "style", "logo"]) {
    const name = manifest[field];
    if (name && !(name in files || name in assets)) throw Error(id + " missing " + field + ": " + name);
  }
  if (Object.keys(files).length) manifest.files = files;
  if (Object.keys(assets).length) manifest.assets = assets;
  return manifest;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.stdout.write(JSON.stringify(await buildUI(process.argv[2])) + "\n");
}
