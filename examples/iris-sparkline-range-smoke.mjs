import assert from "node:assert/strict";
import { compileJsonSpec } from "../src/plugins/iris/compiler.js";
import { renderAstRoot } from "../src/plugins/iris/renderer.js";

function points(values) {
  const html = renderAstRoot(compileJsonSpec(JSON.stringify({type:"chart",chartType:"sparkline",data:values})));
  const points = [...html.matchAll(/class="iris-spark-dot" cx="([^"]+)" cy="([^"]+)"/g)].map(m=>[Number(m[1]),Number(m[2])]);
  assert.equal(points.length,values.length);
  assert(points.every(([x,y])=>Number.isFinite(x)&&Number.isFinite(y)&&x>=16&&x<=344&&y>=16&&y<=74), "coordinates invalid");
  assert(!/points="[^"]*(?:NaN|Infinity)/.test(html), "invalid SVG geometry");
  return points.map(p=>p[1]);
}
const cases=[
 ["extreme mixed",[-1e308,0,1e308],[74,45,16]],
 ["tiny changes",[1e-308,2e-308,3e-308],[74,45,16]],
 ["small changes",[0.00000001,0.00000002],[74,16]],
 ["descending",[8,4,0],[16,45,74]],
 ["constant",[4,4,4],[45,45,45]],
 ["single",[0],[45]],
 ["adjacent doubles",[1,1+Number.EPSILON],[74,16]],
 ["subnormal",[0,Number.MIN_VALUE],[74,16]]
];
let failed=0;
for (const [name,values,expected] of cases) {
 try { assert.deepEqual(points(values),expected); console.log("PASS",name); }
 catch (error) { failed++; console.log("FAIL",name,error.message); }
}
assert.equal(failed,0);
