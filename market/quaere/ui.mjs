export function el(tag,text,classes) {
  const node=document.createElement(tag);
  if(text!=null)node.textContent=text;
  if(classes)node.className=classes;
  return node;
}
export function button(text,action,primary=false) {
  const node=el("button",text,"btn btn-sm"+(primary?" btn-primary":""));
  node.type="button";
  node.onclick=action;
  return node;
}
export function input(label,value="",multiline=false) {
  const wrap=el("label",label,"quaere-field"), control=el(multiline?"textarea":"input",null,"input");
  if(multiline)control.rows=3;
  control.value=value??"";wrap.append(control);
  return {wrap,control};
}
export function select(label,items,selected=""){
  const wrap=el("label",label,"quaere-field"),control=el("select",null,"input");
  for(const [value,name] of items){const o=el("option",name);o.value=value;control.append(o);}
  if(items.some(([value])=>value===selected))control.value=selected;
  wrap.append(control);return{wrap,control};
}
export function page(root,title) {
  root.replaceChildren();const body=el("section",null,"quaere-pane");
  const head=el("header",null,"quaere-head"),h=el("h3",title),status=el("small","","quaere-status");
  const content=el("div",null,"quaere-content");head.append(h,status);body.append(head,content);root.append(body);
  return {head,content,status};
}
export function report(status,action){return async (...args)=>{status.textContent="";try{await action(...args);}catch(e){status.textContent=String(e?.message||e);}};}
export function textTime(v){if(!v)return "";const d=new Date(v);return Number.isNaN(d.getTime())?String(v):d.toLocaleString();}
export function jsonObject(text,label){const value=JSON.parse(text||"{}");if(!value||typeof value!=="object"||Array.isArray(value))throw Error(label+"必须为 JSON 对象");return value;}
export function table(rows,columns){
  const t=el("table",null,"quaere-table"),head=el("thead"),hr=el("tr");head.append(hr);t.append(head);
  for(const k of columns)hr.append(el("th",k));
  const body=el("tbody");
  t.append(body);const wrap=el("div",null,"quaere-table-wrap"), nav=el("div",null,"quaere-actions"), pageSize=100, label=el("span");let page=0;
  const prev=button("上一页",()=>{page--;draw();}),next=button("下一页",()=>{page++;draw();});
  function draw(){body.replaceChildren();const start=page*pageSize;for(const row of rows.slice(start,start+pageSize)){const tr=el("tr");for(const k of columns){const val=row[k];tr.append(el("td",val==null?"—":typeof val==="object"?JSON.stringify(val):String(val)));}body.append(tr);}
    label.textContent=rows.length?`${start+1}–${Math.min(start+pageSize,rows.length)} / ${rows.length}`:"0";prev.disabled=page===0;next.disabled=start+pageSize>=rows.length;
  }
  nav.append(prev,label,next);wrap.append(t);if(rows.length>pageSize)wrap.append(nav);draw();return wrap;
}
