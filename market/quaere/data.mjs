// Per-project files are owned by this plugin. Serialize mutations so terminal
// lifecycle events cannot overwrite a concurrent edit or another experiment.
const queues = new Map();
export function modify(project,key,initial,change) {
  const qkey = JSON.stringify([project.path,key]);
  const previous = queues.get(qkey) || Promise.resolve();
  const next = previous.catch(()=>{}).then(async()=>{
    const value = await project.read(key) ?? structuredClone(initial);
    await project.write(key,change(value));
  });
  queues.set(qkey,next);
  next.finally(()=>{if(queues.get(qkey)===next)queues.delete(qkey);}).catch(()=>{});
  return next;
}

export async function recordRun(project,event) {
  if (!event.id || !["run","debug"].includes(event.kind)) return;
  const recorded = {};
  for(const k of ["id","kind","command","cwd","startedAt","endedAt","exitCode","state","output","revision"])
    if(event[k]!==undefined) recorded[k]=event[k];
  await modify(project,"runs",[],runs=>{
    const current = runs.find(r=>r.id===event.id);
    if (current) Object.assign(current,recorded);
    else runs.push({...recorded,title:event.command||event.kind,group:"",parameters:{},metrics:{},sources:[],note:""});
    return runs;
  });
}

export function csvRows(text) {
  const delimiter = text.split(/\r?\n/,1)[0].includes("\t") ? "\t" : ",";
  const rows=[], row=[]; let field="", quoted=false;
  for(let i=0;i<text.length;i++){
    const c=text[i];
    if(quoted){
      if(c==='"'&&text[i+1]==='"'){field+='"';i++;}
      else if(c==='"')quoted=false;
      else field+=c;
    }else if(c==='"'&&field==="")quoted=true;
    else if(c===delimiter){row.push(field);field="";}
    else if(c==="\r"||c==="\n"){
      if(c==="\r"&&text[i+1]==="\n")i++;
      row.push(field);rows.push(row.splice(0));field="";
    }else field+=c;
  }
  if(quoted)throw Error("CSV 引号未闭合");
  if(field||row.length){row.push(field);rows.push(row);}
  const fields=(rows.shift()||[]).map(v=>v.trim().replace(/^\uFEFF/,""));
  if(!fields.length || fields.some(v=>!v) || new Set(fields).size!==fields.length)throw Error("CSV 需要唯一的列名");
  return rows.filter(r=>r.some(v=>v!=="")).map(r=>{
    if(r.length!==fields.length)throw Error("CSV 行列数不一致");
    return Object.fromEntries(fields.map((k,i)=>[k,r[i]]));
  });
}
export function parseTable(text,path) {
  if(/\.(csv|tsv)$/i.test(path))return csvRows(text);
  const raw=/\.jsonl$/i.test(path)?text.split(/\r?\n/).filter(v=>v.trim()).map(v=>JSON.parse(v)):JSON.parse(text);
  const rows=Array.isArray(raw)?raw:Array.isArray(raw?.rows)?raw.rows:
    raw && typeof raw==="object" && Object.values(raw).length && Object.values(raw).every(Array.isArray)
      ? Array.from({length:Math.max(...Object.values(raw).map(v=>v.length))},(_,i)=>Object.fromEntries(Object.entries(raw).map(([k,v])=>[k,v[i]])))
      : [raw];
  if(!rows.every(r=>r&&typeof r==="object"&&!Array.isArray(r)))throw Error("需要对象数组、列数组或指标对象");
  return rows;
}
export const numeric = v => (typeof v==="number" || typeof v==="string"&&v.trim()) && Number.isFinite(Number(v)) ? Number(v) : null;
export function numericFields(rows) {
  return [...new Set(rows.flatMap(Object.keys))].filter(k=>rows.some(row=>numeric(row[k])!==null));
}
export function metricTable(runs) {
  return runs.map(r=>({run:r.title||r.id, ...r.metrics}));
}
