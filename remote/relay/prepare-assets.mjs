import { mkdir, copyFile, readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const here=path.dirname(fileURLToPath(import.meta.url));
const dest=path.join(here,".generated");
await mkdir(dest,{recursive:true});
for(const file of ["index.html","style.css","app.js","relay-transport.js","manifest.webmanifest"]){
 await copyFile(path.resolve(here,"..",file),path.join(dest,file));
}
const index=path.join(dest,"index.html");
await writeFile(index,(await readFile(index,"utf8")).replace("<title>","<meta name=\"astrism-relay\" content=\"1\"><title>"));
await copyFile(path.resolve(here,"../../src-tauri/icons/icon.png"),path.join(dest,"icon.png"));
