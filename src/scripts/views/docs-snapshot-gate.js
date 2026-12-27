export function createDocsSnapshotGate({readDocs,writeDoc,onAccepted=()=>{}}) {
if(typeof readDocs!=='function'||typeof writeDoc!=='function')throw new TypeError('readDocs and writeDoc are required');
let epoch=0,readSerial=0,latestRead=0,pendingWrites=0,tail=Promise.resolve(),current=null;
function accept(snapshot,source){if(!snapshot||typeof snapshot!=='object'||Array.isArray(snapshot))throw new TypeError('Invalid document snapshot');current=snapshot;onAccepted(snapshot,source);return snapshot;}
async function read(){const ticket=++readSerial;latestRead=ticket;const atEpoch=epoch;if(pendingWrites>0)return {accepted:false,snapshot:current};const snapshot=await readDocs();if(epoch!==atEpoch||pendingWrites>0||ticket!==latestRead)return {accepted:false,snapshot:current};return {accepted:true,snapshot:accept(snapshot,'read')};}
function write(docName,content){pendingWrites++;epoch++;const work=tail.then(async()=>{try{const snapshot=await writeDoc(docName,content);return {accepted:true,snapshot:accept(snapshot,'write')};}finally{pendingWrites--;epoch++;}});tail=work.catch(()=>{});return work;}
function fromStateSnapshot(){return {accepted:false,snapshot:current};}
return Object.freeze({read,write,fromStateSnapshot,get snapshot(){return current;},get pendingWrites(){return pendingWrites;}});
}
