// Remote package discovery; metadata is not an installed or executable plugin.
export function parseMarketCatalog(source, catalogUrl) {
  const data = JSON.parse(source);
  if (data.apiVersion !== 2 || !Array.isArray(data.packages)) throw Error("插件目录格式无效");
  const entries = new Map();
  for (const manifest of data.packages) {
    if (!manifest || typeof manifest.id !== "string" || !manifest.id || typeof manifest.name !== "string" || !manifest.name || typeof manifest.package !== "string") continue;
    let url;
    try { url = new URL(manifest.package, catalogUrl); } catch { continue; }
    if (!["http:","https:"].includes(url.protocol)) continue;
    entries.set(manifest.id,{
      id:manifest.id,
      manifest:{id:manifest.id,apiVersion:2,name:manifest.name,version:String(manifest.version||""),description:String(manifest.description||""),author:String(manifest.author||""),category:String(manifest.category||"其他"),icon:String(manifest.icon||"blocks")},
      def:{catalogPackage:url.href},
      downloadable:true,installed:false,enabled:false,phase:"disabled",busy:false
    });
  }
  return [...entries.values()];
}

export async function fetchMarketCatalog(fetchPackage) {
  const source=await fetch(new URL("../../assets/plugin-market-source.json",import.meta.url));
  if (!source.ok) throw Error("插件目录地址不可用");
  const {url}=await source.json();
  return parseMarketCatalog(await fetchPackage(url),url);
}
