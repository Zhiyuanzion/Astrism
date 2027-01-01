// Real Worker + production JS client + production Rust transport, with a fixture API.
import assert from "node:assert/strict";
import {RelayClient} from "../relay-transport.js";
globalThis.location=new URL(process.env.ASTRISM_RELAY_ORIGIN);
const events=[];
const client=new RelayClient(process.env.ASTRISM_RELAY_PAIR,e=>events.push(e));
try{
 const snapshot=await client.rpc("/api/snapshot");
 assert.equal(snapshot.sessions[0].id,"fixture");
 const body={prompt:"a private prompt",number:42};
 assert.deepEqual(await client.rpc("/api/echo",body),body);
 await assert.rejects(client.rpc("/not-a-companion-route"),/Unknown companion API/);
 for(let i=0;i<30&&!events.length;i++)await new Promise(r=>setTimeout(r,100));
 assert(events.some(e=>e.event==="fixture"&&e.payload==="encrypted event"));
 const other=new RelayClient(process.env.ASTRISM_RELAY_PAIR,()=>{});
 try{assert.deepEqual(await other.rpc("/api/echo",{other:"device"}),{other:"device"});}
 finally{other.close();}
 console.log("PASS: Worker, WebCrypto, Rust AES-GCM, RPC, events, second peer");
}finally{client.close();}
