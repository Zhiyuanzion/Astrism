import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runBrowserFixture } from "./browser-fixture.mjs";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><style>.library-reader-text{height:60px;overflow:auto}.library-reader-text article{height:150px}</style><div id="root"></div><pre id="result">RUNNING</pre><script type="module">
const eq=(a,b,m)=>{if(a!==b)throw Error(m+": "+JSON.stringify(a)+" expected="+JSON.stringify(b))};
try{
 const {installLibrarySearch}=await import('/src/scripts/views/library-search.js');
 const {api}=await import('/src/scripts/api.js');
 const root=document.querySelector('#root'), row={sid:'a',key:'a',session:{title:'Synthetic history',agent:'fixture'},sources:[{id:'synthetic',before:null}]};
 const modal=(c,id)=>{const d=document.createElement('dialog');d.id=id;d.innerHTML='<section></section>';c.append(d);return d};
 const control=installLibrarySearch({container:root,modal,getSessions:()=>[row],select(){},find:{}});
 const q=s=>document.querySelector(s), wait=()=>new Promise(r=>setTimeout(r,0));
 let calls=0;api.herdrMessagePages=async()=>{calls++;if(calls===1)throw Error('simulated transient error');if(calls===2)return [{id:'synthetic',before:10,messages:[{role:'user',text:'newer',timestamp:'2026-01-01T00:00:00Z'}]}];return [{id:'synthetic',before:null,messages:[{role:'assistant',text:'older',timestamp:'2025-12-31T00:00:00Z'}]}]};
 control.reader(row);await wait();
 const more=q('#library-reader [data-before]'), status=q('#library-reader .reader-status'),initialRetry=more.textContent;
 eq(more.disabled,false,'retry enabled');eq(status.textContent,'simulated transient error','actual error shown');more.click();await wait();
 eq(q('#library-reader article p').textContent,'newer','retry shows page');
 eq(q("#library-reader .library-reader-text").scrollTop,q("#library-reader .library-reader-text").scrollHeight-q("#library-reader .library-reader-text").clientHeight,"successful initial retry scrolls to end");eq(more.hidden,false,'older page exists');eq(more.textContent.includes('重试'),false,'successful retry restores load-more label');
 more.click();await wait();eq([...q('#library-reader .library-reader-text').querySelectorAll('article p')].map(p=>p.textContent).join(','),'older,newer','page order preserved');eq(more.hidden,true,'no remaining page');
 document.querySelector('#result').textContent='PASS transient reader failure, retry label recovery, older pagination order';
}catch(e){document.querySelector('#result').textContent='FAIL '+e.stack}
</script>`;
await runBrowserFixture(root, page);
