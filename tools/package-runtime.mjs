// Build independent plugin distributions from package-owned manifests, UI and backends.
// The native application never needs to compile a plugin crate to install a package.
import { mkdir, readdir, readFile, writeFile, copyFile, access } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { resolve, dirname, join, basename } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildUI } from './package-ui.mjs';

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
function opt(key, fallback) { const i=args.indexOf(key); return i<0?fallback:args[i+1]; }
const out = resolve(opt('--out', join(repo,'dist')));
const release = opt('--release-assets', '');
const releaseDir = release ? resolve(release) : null;
const remote = opt('--base-url', '');
if (Boolean(releaseDir)!==Boolean(remote) || (remote && !remote.startsWith('https://'))) throw Error('Release assets require --release-assets and HTTPS --base-url');
const base = remote.replace(/\/$/,'');
const platform = `${({win32:'windows',darwin:'macos',linux:'linux'})[process.platform]||process.platform}-${({x64:'x86_64',arm64:'aarch64',ia32:'x86'})[process.arch]||process.arch}`;
const exe = process.platform==='win32'?'.exe':'';
const target = resolve(opt('--target-dir', join(repo,'src-tauri','target')));
const profile = args.includes('--debug')?'debug':'release';
const build = !args.includes('--no-build');
const selected = opt('--only','').split(',').filter(Boolean);
if (releaseDir && selected.length) throw Error('Partial packages cannot create a release catalog');
const directory = join(repo,'packages');
const list = [];
for(const id of (await readdir(directory)).sort()){
  if(selected.length&&!selected.includes(id)) continue;
  const dir=join(directory,id);
  let meta;
  try { meta=JSON.parse(await readFile(join(dir,'package.json'),'utf8')); } catch(e) { if(e.code==='ENOENT')continue; throw e; }
  let backend={};
  try {backend=JSON.parse(await readFile(join(dir,'backend.json'),'utf8'));} catch(e){if(e.code!=='ENOENT')throw e;}
  const {build:spec,...runtime}=backend;
  const ui=await buildUI(id);
  if(meta.id!==id)throw Error(`Invalid package ${id}`);
  const manifest={...ui,...runtime};
  if(ui.backend&&runtime.backend)manifest.backend={...ui.backend,...runtime.backend};
  if(spec && (!manifest.backend?.program || !spec.manifest || !spec.bin))throw Error(`${id}: incomplete native backend build definition`);
  if(!spec && manifest.backend&&!manifest.backend.runtime&&!manifest.backend.artifacts && !manifest.files?.[manifest.backend.program] && !manifest.assets?.[manifest.backend.program])throw Error(`${id}: executable backend is missing build metadata`);
  if(manifest.permissions?.includes('native')&&!manifest.agent&&!manifest.backend)throw Error(`${id}: native feature has no independent runtime backend`);
  list.push({id,manifest,spec});
}
if(!list.length || (selected.length&&list.length!==selected.length))throw Error('Requested plugin package(s) missing');
const groups=new Map();
for(const {spec} of list)if(spec){let set=groups.get(spec.manifest);if(!set)groups.set(spec.manifest,set=new Set());set.add(spec.bin);}
if(build)for(const [manifest,bins] of groups){
  const argv=['build','--locked','--manifest-path',resolve(repo,manifest),'--target-dir',target];
  if(profile==='release')argv.push('--release');
  for(const bin of bins)argv.push('--bin',bin);
  const result=spawnSync('cargo',argv,{cwd:repo,stdio:'inherit'});
  if(result.error||result.status!==0)throw Error(`Build ${manifest} failed: ${result.error?.message||result.status}`);
}
await mkdir(join(out,'plugins','packages'),{recursive:true});
await mkdir(join(out,'plugins','bin'),{recursive:true});
if(releaseDir){await mkdir(releaseDir,{recursive:true});await mkdir(join(out,'installer','plugins','packages'),{recursive:true});await mkdir(join(out,'installer','plugins','bin'),{recursive:true});}
const entries=[], remoteEntries=[], installerEntries=[];
const serialize=v=>JSON.stringify(v,null,2)+'\n';
for(const {id,manifest,spec} of list){
  const local=structuredClone(manifest), published=structuredClone(manifest);
  if(spec){
    const builtin=join(target,profile,spec.bin+exe);
    await access(builtin);
    const filename=`plugin-${id}-${platform}${exe}`;
    const hash=createHash('sha256').update(await readFile(builtin)).digest('hex');
    await copyFile(builtin,join(out,'plugins','bin',filename));
    local.backend.artifacts={...(local.backend.artifacts||{}),[platform]:{url:`astrism-dist:plugins/bin/${filename}`,sha256:hash}};
    if(releaseDir){await copyFile(builtin,join(releaseDir,filename));published.backend.artifacts={...(published.backend.artifacts||{}),[platform]:{url:`${base}/${filename}`,sha256:hash}};}
  }
  const packageName=`plugin-${id}-${platform}.json`;
  await writeFile(join(out,'plugins','packages',`${id}.json`),serialize(local));
  // Catalog metadata is lightweight. Full executable manifests are fetched only when installed.
  const {name,version,description,category,icon,accent,author,defaultDisabled,firstInstall,logo,presentation}=manifest;
  const item={id,apiVersion:2,name,version,description,category,icon,accent,author,defaultDisabled,firstInstall,presentation};
  // Core packages can install on first use; optional provider adapters are never preinstalled.
  entries.push({...item,packageUrl:`astrism-dist:plugins/packages/${id}.json`});
  if(releaseDir){
    await writeFile(join(releaseDir,packageName),serialize(published));
    const remoteItem={...item,packageUrl:`${base}/${packageName}`};
    remoteEntries.push(remoteItem);
    if(firstInstall===true){
      // Core/default packages are independent files so a fresh offline install
      // works. External Agent adapters remain remote offers, never bundled.
      const dest=join(out,'installer','plugins');
      await writeFile(join(dest,'packages',`${id}.json`),serialize(local));
      if(spec){const file=basename(local.backend.artifacts[platform].url);await copyFile(join(out,'plugins','bin',file),join(dest,'bin',file));}
      installerEntries.push({...item,packageUrl:`astrism-dist:plugins/packages/${id}.json`});
    }else installerEntries.push(remoteItem);
  }
  console.log(`Packaged ${id} ${version}${spec?' '+platform:''}`);
}
await writeFile(join(out,'plugins','catalog.json'),serialize({apiVersion:2,packages:entries}));
if(releaseDir){await writeFile(join(releaseDir,`plugin-catalog-${platform}.json`),serialize({apiVersion:2,packages:remoteEntries}));await writeFile(join(out,'installer','plugins','catalog.json'),serialize({apiVersion:2,packages:installerEntries}));}
console.log(`Built ${entries.length} plugin package(s); ${groups.size} native crate(s)`);
