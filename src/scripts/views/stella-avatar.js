// Draw only the eyelids in Stella's original 676 × 676 coordinate space.
// The other portraits have their own APNG frames and different face geometry.
export function stellaBlinkFrame(img) {
  const surface = document.createElement("canvas");
  surface.width = surface.height = 676;
  const ctx = surface.getContext("2d");
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, 676, 676);
  const skin = ctx.createLinearGradient(0, 399, 0, 476);
  skin.addColorStop(0, "#ffebf5");
  skin.addColorStop(.62, "#fff1fa");
  skin.addColorStop(1, "#fff0f8");
  for (const right of [false,true]) {
    ctx.save();
    if (right) ctx.setTransform(-1, 0, 0, 1, 694, 0);
    ctx.fillStyle = skin;
    ctx.fill(new Path2D("M218 419 Q264 382 307 415 L311 435 L301 473 Q261 480 239 465 L222 444 Z"));
    ctx.fillStyle = "#422444";
    ctx.fill(new Path2D("M218 431 Q239 443 258 445 Q281 450 304 437 Q267 466 229 442 L220 444 L225 439 L212 434 L224 436 Z"));
    ctx.strokeStyle = "#c088ac";
    ctx.lineWidth = 1.5;
    ctx.stroke(new Path2D("M241 433 Q264 440 287 433"));
    ctx.restore();
  }
  return surface;
}

// A temporary copy crosses the sidebar and scroll containers without clipping.
let flight;
export function flyStellaAvatar(from, target) {
  if (flight) {
    from = flight.clone.getBoundingClientRect();
    flight.finish();
  }
  if (!target || !from?.width || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const to = target.getBoundingClientRect();
  if (!to.width) return;
  const dx = from.left + from.width / 2 - to.left - to.width / 2;
  const dy = from.top + from.height / 2 - to.top - to.height / 2;
  const clone = target.cloneNode();
  clone.removeAttribute("id");
  clone.setAttribute("aria-hidden", "true");
  clone.className = "chief-title-avatar stella-in-flight";
  Object.assign(clone.style, {
    left: to.left + "px", top: to.top + "px", width: to.width + "px", height: to.height + "px",
  });
  document.body.append(clone);
  const duration = 560;
  const hide = target.animate([{opacity:0}, {opacity:0}], {duration, fill:"both"});
  const scale = from.width / to.width;
  const move = clone.animate([
    {transform: `translate(${dx}px,${dy}px) scale(${scale})`, easing: "ease-in"},
    {transform: `translate(${dx*.55}px,${dy*.55-23}px) scale(${(scale+1)*.54})`, offset:.36, easing: "cubic-bezier(.24,.7,.25,1)"},
    {transform: "translate(0,0) scale(1.065)", offset:.82, easing:"ease-out"},
    {transform: "translate(0,0) scale(1)"},
  ], {duration, fill:"both"});
  function finish() {
    move.onfinish = null;
    move.cancel();
    hide.cancel();
    clone.remove();
    flight = null;
  }
  flight = {clone, finish};
  move.onfinish = finish;
}
