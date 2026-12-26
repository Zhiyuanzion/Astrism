import assert from "node:assert/strict";
import { compileJsonSpec } from "../src/plugins/iris/compiler.js";
import { renderAstRoot } from "../src/plugins/iris/renderer.js";

function geometry(data) {
  const html = renderAstRoot(compileJsonSpec(JSON.stringify({ type: "chart", chartType: "bar", data })));
  const axis = Number(html.match(/class="iris-chart-axis"[^>]+y1="([^"]+)"/)[1]);
  const bars = [...html.matchAll(/class="iris-bar" x="[^"]+" y="([^"]+)" width="[^"]+" height="([^"]+)"/g)]
    .map(m => ({ y: Number(m[1]), h: Number(m[2]) }));
  assert.equal(bars.length, data.length);
  assert(Number.isFinite(axis));
  assert(bars.every(b => Number.isFinite(b.y) && Number.isFinite(b.h) && b.h >= 0));
  return { axis, bars };
}

const same = (a, b) => Math.abs(a - b) < 0.11;
const cases = [
  ["mixed signs", [-5, 10, -10, 0], (a, b) => same(b[0].y,a) && same(b[1].y+b[1].h,a) && same(b[2].y,a) && b[2].h>b[0].h && b[3].h===0],
  ["negative only", [-2,-8], (a,b) => b.every(x=>same(x.y,a)) && b[1].h>b[0].h],
  ["positive only", [2,8], (a,b) => b.every(x=>same(x.y+x.h,a)) && b[1].h>b[0].h],
  ["all zero", [0,0], (a,b)=>b.every(x=>same(x.y,a)&&x.h===0)],
  ["extreme finite", [-1e308,1e308], (a,b)=>same(b[0].y,a)&&same(b[1].y+b[1].h,a)&&b.every(x=>x.h>0)&&same(b[0].h,b[1].h)],
  ["tiny positive", [1e-308,2e-308], (a,b)=>b[1].h>b[0].h],
  ["single negative", [-4], (a,b)=>same(b[0].y,a)&&b[0].h>0],
  ["single positive", [4], (a,b)=>same(b[0].y+b[0].h,a)&&b[0].h>0],
  ["single zero", [0], (a,b)=>same(b[0].y,a)&&b[0].h===0],
];
let failed=0;
for(const [name,data,check] of cases) {
  try {
    const {axis,bars}=geometry(data);
    assert(check(axis,bars),name);
    console.log("PASS",name);
  } catch(err) {
    failed++;
    console.error("FAIL",name,err.message);
  }
}
assert.equal(failed,0,`${failed} chart geometry regressions`);
console.log("Signed chart geometry: PASS");
