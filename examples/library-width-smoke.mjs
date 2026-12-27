import assert from "node:assert/strict";
import {createLibrary} from "../src/scripts/views/chat-library.js";
const memory=()=>{let value=null;return {getItem(){return value},setItem(key,next){value=next}}};
let failed=0;
for(const width of [180,192,224,480,600,720]){
 const storage=memory(),lib=createLibrary(storage);lib.prefs.width=width;lib.save();const restored=createLibrary(storage);
 try{assert.equal(restored.prefs.width,width);console.log('PASS width',width)}catch(e){failed++;console.log('FAIL width',width,'restored',restored.prefs.width)}
}
assert.equal(createLibrary(memory()).prefs.width,0);
assert.equal(failed,0);
