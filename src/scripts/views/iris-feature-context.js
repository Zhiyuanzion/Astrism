// An unsent attachment, never an instruction to send a message. Room drafts
// cannot acquire another room's attachment; unrelated sends get none.
const pending = new Map();
let navigate;
export function registerFeatureNavigation(fn){navigate=fn;}
export function featureNavigate(action, detail, target){if(!navigate)throw Error("项目工作台尚未就绪");return navigate(action,detail,target);}
export const refOf = d => ({id:d.id,view_id:d.scope.view_id,head:d.scope.head,catalog_revision:d.revision,evidence_revision:d.evidence_revision});
export function stageFeature(key,d){pending.set(key,{cwd:d.scope.cwd,title:d.title,branch:d.scope.branch,reference:refOf(d)});}
export const pendingFeature = key => pending.get(key);
export function clearFeature(key,expected){if(!expected||pending.get(key)===expected)pending.delete(key);}
export function mountFeatureChip(key,input){
  const old=input.parentElement.querySelector(".iris-feature-chip");old?.remove();
  const f=pendingFeature(key);if(!f)return;
  const chip=document.createElement("button");chip.type="button";chip.className="iris-feature-chip";
  chip.textContent="Iris · "+f.title+(f.branch?" · "+f.branch:"")+" ×";chip.title=f.cwd+" · 点击移除，只附于下一条消息";
  chip.onclick=()=>{clearFeature(key,f);chip.remove();};input.before(chip);
}
