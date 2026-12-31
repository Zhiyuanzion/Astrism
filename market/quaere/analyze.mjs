import {el,button,input,select,page,report,table} from "./ui.mjs";
import {parseTable,numeric,numericFields,metricTable} from "./data.mjs";

const NS="http://www.w3.org/2000/svg";
function svg(tag,attrs,text){const n=document.createElementNS(NS,tag);for(const [k,v] of Object.entries(attrs))n.setAttribute(k,v);if(text!=null)n.textContent=text;return n;}
function bounds(values){let min=Infinity,max=-Infinity;for(const x of values){min=Math.min(min,x);max=Math.max(max,x);}if(min===max){min-=1;max+=1;}return[min,max];}
function chart(rows,x,y,kind){
  const points=rows.map((r,i)=>[x==="@row"?i+1:numeric(r[x]),numeric(r[y])]).filter(([a,b])=>a!==null&&b!==null);
  if(!points.length)return el("p","没有可绘制的数值。");
  let items=points;
  if(kind==="histogram"){
    const [lo,hi]=bounds(points.map(p=>p[1])),n=Math.ceil(Math.sqrt(points.length)),bin=(hi-lo)/n;
    items=Array.from({length:n},(_,i)=>[lo+(i+.5)*bin,0]);
    for(const [,v] of points)items[Math.min(n-1,Math.max(0,Math.floor((v-lo)/bin)))][1]++;
  }
  const [xMin,xMax]=bounds(items.map(p=>p[0])), ys=items.map(p=>p[1]);
  if(kind==="bar"||kind==="histogram")ys.push(0);
  const [yMin,yMax]=bounds(ys), W=500,H=270,L=64,R=18,T=20,B=48,
    xs=v=>L+(v-xMin)/(xMax-xMin)*(W-L-R),ysc=v=>H-B-(v-yMin)/(yMax-yMin)*(H-T-B);
  const canvas=svg("svg",{viewBox:"0 0 500 270",role:"img","aria-label":y+" · "+kind,class:"quaere-chart"});
  for(let i=0;i<=4;i++){
    const yv=yMin+(yMax-yMin)*i/4,xv=xMin+(xMax-xMin)*i/4, yy=ysc(yv),xx=xs(xv);
    canvas.append(svg("line",{x1:L,y1:yy,x2:W-R,y2:yy,stroke:"currentColor","stroke-opacity":.16}),svg("text",{x:L-8,y:yy+4,"text-anchor":"end",fill:"currentColor","font-size":10},Number(yv.toPrecision(4))),svg("text",{x:xx,y:H-B+17,"text-anchor":"middle",fill:"currentColor","font-size":10},Number(xv.toPrecision(4))));
  }
  canvas.append(svg("path",{d:`M${L} ${T}V${H-B}H${W-R}`,stroke:"currentColor",fill:"none","stroke-opacity":.6}));
  if(kind==="line")canvas.append(svg("polyline",{points:items.map(([a,b])=>xs(a)+","+ysc(b)).join(" "),fill:"none",stroke:"#5597da","stroke-width":2}));
  const step=Math.min(28,(W-L-R)/Math.max(items.length,1)*.7);
  for(const [a,b] of items){
    const node=kind==="bar"||kind==="histogram" ? svg("rect",{x:xs(a)-step/2,y:Math.min(ysc(b),ysc(0)),width:step,height:Math.max(1,Math.abs(ysc(b)-ysc(0))),rx:2,fill:"#5597da"}) : svg("circle",{cx:xs(a),cy:ysc(b),r:kind==="scatter"?3:2,fill:"#5597da"});
    node.append(svg("title",{},`${a} · ${b}`));canvas.append(node);
  }
  canvas.append(svg("text",{x:(W+L)/2,y:H-7,fill:"currentColor","font-size":12,"text-anchor":"middle"},kind==="histogram"?y:x==="@row"?"行":x),svg("text",{x:L,y:12,fill:"currentColor","font-size":12},kind==="histogram"?"频数":y));
  return canvas;
}
export function mountAnalyze(root,project){
  const {head,content,status}=page(root,"IRIS Analyze");let rows=[],disposed=false;
  const path=input("数据文件（CSV / TSV / JSON / JSONL）"),toolbar=el("div",null,"quaere-actions"),viz=el("div");
  const paint=()=>{
    viz.replaceChildren();const cols=numericFields(rows);
    if(!rows.length){viz.append(el("p","没有数据。"));return;}
    const x=select("X",[["@row","行号"],...cols.map(k=>[k,k])]),y=select("Y",cols.map(k=>[k,k])),
      kind=select("图表",[["line","折线"],["bar","柱状"],["scatter","散点"],["histogram","直方图"],["table","数据表"]]);
    const controls=el("div",null,"quaere-actions"),plot=el("div");
    const draw=()=>{plot.replaceChildren();if(kind.control.value!=="table"&&y.control.value)plot.append(chart(rows,x.control.value,y.control.value,kind.control.value));plot.append(table(rows,[...new Set(rows.flatMap(Object.keys))]));};
    for(const f of [x,y,kind]){controls.append(f.wrap);f.control.onchange=draw;}viz.append(controls,plot);draw();
  };
  const load=report(status,async()=>{
    const filename=path.control.value.trim();
    rows=parseTable(await project.readText(filename),filename);if(!disposed)paint();
  });
  toolbar.append(button("打开数据",load,true),button("实验对比",report(status,async()=>{rows=metricTable(await project.read("runs")??[]);if(!disposed)paint();})));
  content.append(path.wrap,toolbar,viz);return{dispose(){disposed=true;}};
}
