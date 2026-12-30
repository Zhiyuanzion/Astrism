// Right and bottom panes both grow towards the pointer's negative axis.
export function bindPaneGrip(grip,pane,owner,property,min,max,horizontal=false) {
  const measure = () => horizontal ? pane.offsetHeight : pane.offsetWidth;
  const point = event => horizontal ? event.clientY : event.clientX;
  const edges = horizontal ? ["ArrowUp","ArrowDown"] : ["ArrowLeft","ArrowRight"];
  let start, size, queued, frame;
  function resize(value,done) {
    const upper = Math.max(min,Math.round(max()));
    const px = value==null ? null : Math.max(min,Math.min(upper,Math.round(value)));
    if (px===null) owner.style.removeProperty(property);
    else owner.style.setProperty(property,px+"px");
    grip.setAttribute("aria-valuemin",String(min));
    grip.setAttribute("aria-valuemax",String(upper));
    grip.setAttribute("aria-valuenow",String(px??measure()));
    grip.dispatchEvent(new CustomEvent("astrism:project-resize",{bubbles:true,detail:{property,value:px,done}}));
  }
  grip.onpointerdown = event => {
    if (event.button!==0) return;
    grip.setPointerCapture(event.pointerId);
    start=point(event);
    queued=size=measure();
    grip.classList.add("is-dragging");
    owner.classList.add("is-sizing");
  };
  grip.onpointermove = event => {
    if (!grip.hasPointerCapture(event.pointerId)) return;
    queued=size+start-point(event);
    if (!frame) frame=requestAnimationFrame(()=>{frame=0;resize(queued,false);});
  };
  grip.onlostpointercapture = () => {
    if (frame) {cancelAnimationFrame(frame);frame=0;}
    grip.classList.remove("is-dragging");
    owner.classList.remove("is-sizing");
    resize(queued,true);
  };
  grip.ondblclick = () => resize(null,true);
  grip.onkeydown = e => {
    if (edges.includes(e.key)) resize(measure() + (e.key===edges[0] ? 1 : -1)*(e.shiftKey?40:10),true);
    else if (e.key==="Home") resize(min,true);
    else if (e.key==="End") resize(max(),true);
    else return;
    e.preventDefault();
  };
}
